mod ast;
mod cache;
mod codegen;
mod effects;
mod egraph;
mod lexer;
mod modules;
mod ownership;
mod parser;
mod prover;
mod security;
mod semantic_hash;
mod spec_audit;
mod types;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Instant;

fn usage() {
    eprintln!("miterc 0.4.0 — Miter compiler, verifier, property tester & proof-certificate emitter");
    eprintln!("Usage:");
    eprintln!("  miterc check      <file.mtr> [--format json] [--cache-dir DIR]");
    eprintln!("  miterc prove      <file.mtr> [--format json] [--cache-dir DIR]");
    eprintln!("  miterc audit      <file.mtr> [--cache-dir DIR]");
    eprintln!("  miterc opt        <file.mtr>   (proof-producing e-graph equality saturation)");
    eprintln!("  miterc cert       <file.mtr> -o <out.mcert>   (emit certificate for miter-kernel)");
    eprintln!("  miterc spec-audit <file.mtr>   (mutation adequacy test for ensures contracts)");
    eprintln!("  miterc semhash    <file.mtr>   (alpha-equivalent De Bruijn semantic AST hash)");
    eprintln!("  miterc test       <file.mtr> [--iters N] [--seed S] [--replay fn:a,b]");
    eprintln!("  miterc build      <file.mtr> -o <out> [--force-checked]");
    eprintln!("  miterc run        <file.mtr> [--force-checked]");
}

fn parse_replay(spec: &str) -> Option<(String, Vec<i64>)> {
    let (name, rest) = spec.split_once(':')?;
    let vals: Result<Vec<i64>, _> = rest.split(',').filter(|s| !s.is_empty()).map(|s| s.trim().parse::<i64>()).collect();
    Some((name.to_string(), vals.ok()?))
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 {
        usage();
        return ExitCode::from(2);
    }
    let cmd = args[1].as_str();
    let file = args[2].as_str();
    let json_mode = args.iter().any(|a| a == "--format")
        && args.windows(2).any(|w| w[0] == "--format" && w[1] == "json");
    let force_checked = args.iter().any(|a| a == "--force-checked");
    let cache_dir = args
        .windows(2)
        .find(|w| w[0] == "--cache-dir")
        .map(|w| PathBuf::from(&w[1]))
        .unwrap_or_else(|| PathBuf::from(".miter-cache"));
    let out_bin = args
        .windows(2)
        .find(|w| w[0] == "-o")
        .map(|w| PathBuf::from(&w[1]));
    let iters: u64 = args
        .windows(2)
        .find(|w| w[0] == "--iters")
        .and_then(|w| w[1].parse().ok())
        .unwrap_or(200);
    let seed: u64 = args
        .windows(2)
        .find(|w| w[0] == "--seed")
        .and_then(|w| w[1].parse().ok())
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    let replay = args
        .windows(2)
        .find(|w| w[0] == "--replay")
        .and_then(|w| parse_replay(&w[1]));

    let t0 = Instant::now();
    let (prog, combined_src) = match modules::load_program(file) {
        Ok(x) => x,
        Err(e) => {
            report_single(json_mode, e.code, e.phase, &e.message, e.line, e.col);
            return ExitCode::from(1);
        }
    };

    let target = "native-host-c23-v0.4";
    let key = cache::compute_query_key(&combined_src, cmd, target);

    if (cmd == "check" || cmd == "prove") && !json_mode {
        if let Some(hit) = cache::lookup(&cache_dir, &key) {
            let elapsed_us = t0.elapsed().as_micros();
            if hit.starts_with("OK:") {
                println!(
                    "[cache HIT {}] {} ({} µs) — {}",
                    &key[..12],
                    file,
                    elapsed_us,
                    hit.trim_start_matches("OK:")
                );
                return ExitCode::SUCCESS;
            }
        }
    }

    if cmd == "opt" {
        let (cert, _) = prover::prove_program(&prog);
        print!("{}", egraph::optimize_report(&prog, &cert));
        return ExitCode::SUCCESS;
    }
    if cmd == "semhash" {
        for f in &prog.funcs {
            println!("{} => {}", f.name, semantic_hash::semantic_fn_hash(f));
        }
        return ExitCode::SUCCESS;
    }
    if cmd == "spec-audit" {
        let reports = spec_audit::audit_specs(&prog);
        for r in reports {
            println!(
                "fn {}: spec adequacy {:.1}% ({}/{} mutants killed)",
                r.fn_name,
                r.score_pct(),
                r.mutants_killed,
                r.mutants_tested
            );
            for sv in &r.survivors {
                println!("  SURVIVED (contract gap!): {}", sv);
            }
        }
        return ExitCode::SUCCESS;
    }

    let mut diags = Vec::new();
    diags.extend(types::check_types(&prog));
    diags.extend(effects::check_effects(&prog));
    diags.extend(ownership::check_ownership(&prog));
    diags.extend(security::check_security_and_brands(&prog));
    let (cert, prove_diags) = prover::prove_program(&prog);
    diags.extend(prove_diags);

    let elapsed_us = t0.elapsed().as_micros();

    if !diags.is_empty() {
        if json_mode {
            let items: Vec<String> = diags.iter().map(|d| d.to_json()).collect();
            println!(
                "{{\"status\":\"error\",\"file\":\"{}\",\"query_key\":\"{}\",\"elapsed_us\":{},\"diagnostics\":[{}]}}",
                types::escape_json(file),
                key,
                elapsed_us,
                items.join(",")
            );
        } else {
            for d in &diags {
                eprintln!(
                    "error[{}] ({}) {}:{}: {}",
                    d.code, d.phase, file, d.span, d.message
                );
                if let Some(h) = &d.fix_hint {
                    eprintln!("  hint: {}", h);
                }
            }
        }
        return ExitCode::from(1);
    }

    let summary = format!(
        "{} fn(s), bounds elided {}/{}, ensures proved {}, div proved {}, no_wrap sites {}",
        prog.funcs.len(),
        cert.elided_bounds_checks.len(),
        cert.total_index_sites,
        cert.proved_ensures,
        cert.proved_div_sites.len(),
        cert.no_wrap_sites.len()
    );

    match cmd {
        "check" | "prove" => {
            cache::store(&cache_dir, &key, &format!("OK:{}", summary));
            if json_mode {
                println!(
                    "{{\"status\":\"ok\",\"file\":\"{}\",\"query_key\":\"{}\",\"elapsed_us\":{},\"elided_bounds\":{},\"total_index_sites\":{},\"proved_ensures\":{},\"proved_div_sites\":{},\"no_wrap_sites\":{},\"witnesses\":{}}}",
                    types::escape_json(file),
                    key,
                    elapsed_us,
                    cert.elided_bounds_checks.len(),
                    cert.total_index_sites,
                    cert.proved_ensures,
                    cert.proved_div_sites.len(),
                    cert.no_wrap_sites.len(),
                    cert.witnesses.len()
                );
            } else {
                println!("[ok {}] {} ({} µs) — {}", &key[..12], file, elapsed_us, summary);
            }
            ExitCode::SUCCESS
        }
        "audit" => {
            print!("{}", codegen::emit_manifest_json(file, &key, &prog, &cert));
            ExitCode::SUCCESS
        }
        "cert" => {
            let mut mcert = String::from("MITER-CERT-V1\n");
            mcert.push_str(&format!("SOURCE {}\n", file));
            mcert.push_str(&format!("QUERY_KEY {}\n", key));
            for f in &prog.funcs {
                let nw = if cert.no_wrap_fns.contains(&f.name) { 1 } else { 0 };
                mcert.push_str(&format!("FN_CERT {} {} {}\n", f.name, f.tier.as_str(), nw));
            }
            for w in &cert.witnesses {
                mcert.push_str(w);
                mcert.push('\n');
            }
            for f in &prog.funcs {
                if let Some(tail) = &f.body.tail {
                    let mut eg = egraph::EGraph::new();
                    if let Some(_root) = eg.add_expr(tail) {
                        let nw = cert.no_wrap_fns.contains(&f.name);
                        let nn = cert.non_neg_lhs_sites.contains(&(tail.span().line, tail.span().col));
                        eg.saturate(nw, nn, 6);
                        for step in &eg.proof_log {
                            mcert.push_str(&format!("EGRAPH_RULE {} {} {}\n", if nw { 1 } else { 0 }, if nn { 1 } else { 0 }, step.rule));
                        }
                    }
                }
            }
            mcert.push_str("END-MITER-CERT-V1\n");
            if let Some(out) = out_bin {
                if let Err(e) = fs::write(&out, &mcert) {
                    eprintln!("error: failed to write cert '{}': {}", out.display(), e);
                    return ExitCode::from(1);
                }
                println!("[cert {}] {} -> {} ({} witness lines)", &key[..12], file, out.display(), cert.witnesses.len());
            } else {
                print!("{}", mcert);
            }
            ExitCode::SUCCESS
        }
        "test" => {
            let r_ref = replay.as_ref().map(|(n, v)| (n.as_str(), v.clone()));
            let c_src = codegen::emit_test_harness_c(&prog, &cert, iters, seed, r_ref);
            let c_path = Path::new("/tmp").join(format!("miter_test_{}.c", &key[..16]));
            let out = Path::new("/tmp").join(format!("miter_test_{}", &key[..16]));
            if let Err(e) = fs::write(&c_path, &c_src) {
                eprintln!("error: failed to write test harness: {}", e);
                return ExitCode::from(1);
            }
            let st = Command::new("gcc")
                .args(["-O2", "-std=gnu11", "-ffp-contract=off", "-o"])
                .arg(&out)
                .arg(&c_path)
                .arg("-lm")
                .status();
            match st {
                Ok(s) if s.success() => {
                    let run_st = Command::new(&out).status();
                    match run_st {
                        Ok(rs) => ExitCode::from(rs.code().unwrap_or(1) as u8),
                        Err(e) => {
                            eprintln!("error: failed running test binary: {}", e);
                            ExitCode::from(1)
                        }
                    }
                }
                _ => {
                    eprintln!("error: gcc failed compiling test harness {}", c_path.display());
                    ExitCode::from(1)
                }
            }
        }
        "build" | "run" => {
            let c_src = codegen::emit_c(&prog, &cert, force_checked);
            let out = out_bin.unwrap_or_else(|| PathBuf::from("/tmp/miter_out"));
            let c_path = Path::new("/tmp").join(format!("miter_{}.c", &key[..16]));
            if let Err(e) = fs::write(&c_path, &c_src) {
                eprintln!("error: failed to write C output: {}", e);
                return ExitCode::from(1);
            }
            let status = Command::new("gcc")
                .args(["-O3", "-std=gnu11", "-ffp-contract=off", "-o"])
                .arg(&out)
                .arg(&c_path)
                .arg("-lm")
                .status();
            match status {
                Ok(st) if st.success() => {
                    if cmd == "build" {
                        println!(
                            "[built {}] {} -> {} ({} µs) — {}",
                            &key[..12],
                            file,
                            out.display(),
                            elapsed_us,
                            summary
                        );
                        ExitCode::SUCCESS
                    } else {
                        let run_st = Command::new(&out).status();
                        match run_st {
                            Ok(rs) => ExitCode::from(rs.code().unwrap_or(1) as u8),
                            Err(e) => {
                                eprintln!("error: failed to execute {}: {}", out.display(), e);
                                ExitCode::from(1)
                            }
                        }
                    }
                }
                _ => {
                    eprintln!("error: gcc failed compiling {}", c_path.display());
                    ExitCode::from(1)
                }
            }
        }
        _ => {
            usage();
            ExitCode::from(2)
        }
    }
}

fn report_single(json: bool, code: &str, phase: &str, msg: &str, line: usize, col: usize) {
    if json {
        println!(
            "{{\"status\":\"error\",\"diagnostics\":[{{\"code\":\"{}\",\"phase\":\"{}\",\"line\":{},\"col\":{},\"message\":\"{}\"}}]}}",
            code,
            phase,
            line,
            col,
            types::escape_json(msg)
        );
    } else {
        eprintln!("error[{}] ({}) {}:{}: {}", code, phase, line, col, msg);
    }
}
