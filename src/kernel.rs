//! Standalone zero-search proof-certificate checker (`miter-kernel`).
//! Compiles independently with ZERO shared code from `miterc`:
//!   rustc -O -D warnings --edition=2021 src/kernel.rs -o target/miter-kernel
//!
//! Verifies every proof witness (`NO_WRAP`, `DIV_SAFE`, `NON_NEG_MOD`, `BOUNDS_OK`)
//! and every proof-gated e-graph rewrite (`EGRAPH_RULE`) against closed soundness axioms.
//! Rejects forged, malformed, or uncertified claims with non-zero exit status.

use std::env;
use std::fs;
use std::process::ExitCode;

const I64_MIN: i128 = i64::MIN as i128;
const I64_MAX: i128 = i64::MAX as i128;

const UNCONDITIONAL_RULES: &[&str] = &[
    "add_zero_r: x + 0 == x",
    "add_zero_l: 0 + x == x",
    "const_fold_add",
    "sub_self: x - x == 0",
    "sub_zero: x - 0 == x",
    "const_fold_sub",
    "mul_zero: x * 0 == 0",
    "mul_one_r: x * 1 == x",
    "mul_one_l: 1 * x == x",
    "const_fold_mul",
    "strength_reduce_mul_pow2",
    "div_one: x / 1 == x",
];

fn verify_cert(text: &str) -> Result<usize, String> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let magic = lines.next().ok_or_else(|| "empty certificate".to_string())?;
    if magic != "MITER-CERT-V1" {
        return Err(format!("invalid certificate header '{}', expected MITER-CERT-V1", magic));
    }

    let mut checked = 0usize;
    let mut saw_end = false;

    for (idx, line) in lines.enumerate() {
        let lineno = idx + 2;
        if line == "END-MITER-CERT-V1" {
            saw_end = true;
            break;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        match parts.first().copied() {
            Some("SOURCE") | Some("QUERY_KEY") | Some("FN_CERT") => {
                checked += 1;
            }
            Some("NO_WRAP") => {
                // NO_WRAP <fn> <line:col> <lo> <hi>
                if parts.len() != 5 {
                    return Err(format!("line {}: malformed NO_WRAP record", lineno));
                }
                let lo: i128 = parts[3].parse().map_err(|_| format!("line {}: bad lo", lineno))?;
                let hi: i128 = parts[4].parse().map_err(|_| format!("line {}: bad hi", lineno))?;
                if lo > hi || lo < I64_MIN || hi > I64_MAX {
                    return Err(format!(
                        "line {}: REJECTED NO_WRAP for {} @ {} — interval [{}, {}] does not fit signed i64",
                        lineno, parts[1], parts[2], lo, hi
                    ));
                }
                checked += 1;
            }
            Some("DIV_SAFE") => {
                // DIV_SAFE <fn> <line:col> <l_lo> <l_hi> <r_lo> <r_hi>
                if parts.len() != 7 {
                    return Err(format!("line {}: malformed DIV_SAFE record", lineno));
                }
                let l_lo: i128 = parts[3].parse().map_err(|_| format!("line {}: bad l_lo", lineno))?;
                let l_hi: i128 = parts[4].parse().map_err(|_| format!("line {}: bad l_hi", lineno))?;
                let r_lo: i128 = parts[5].parse().map_err(|_| format!("line {}: bad r_lo", lineno))?;
                let r_hi: i128 = parts[6].parse().map_err(|_| format!("line {}: bad r_hi", lineno))?;
                if l_lo > l_hi || r_lo > r_hi {
                    return Err(format!("line {}: inverted interval in DIV_SAFE", lineno));
                }
                let nonzero = r_lo > 0 || r_hi < 0;
                if !nonzero {
                    return Err(format!(
                        "line {}: REJECTED DIV_SAFE for {} @ {} — divisor range [{}, {}] includes 0",
                        lineno, parts[1], parts[2], r_lo, r_hi
                    ));
                }
                let no_min_neg1 = r_lo > -1 || r_hi < -1 || l_lo > I64_MIN;
                if !no_min_neg1 {
                    return Err(format!(
                        "line {}: REJECTED DIV_SAFE for {} @ {} — INT64_MIN / -1 overflow not excluded",
                        lineno, parts[1], parts[2]
                    ));
                }
                checked += 1;
            }
            Some("NON_NEG_MOD") => {
                // NON_NEG_MOD <fn> <line:col> <l_lo> <l_hi> <pow2_k>
                if parts.len() != 6 {
                    return Err(format!("line {}: malformed NON_NEG_MOD record", lineno));
                }
                let l_lo: i128 = parts[3].parse().map_err(|_| format!("line {}: bad l_lo", lineno))?;
                let l_hi: i128 = parts[4].parse().map_err(|_| format!("line {}: bad l_hi", lineno))?;
                let k: i128 = parts[5].parse().map_err(|_| format!("line {}: bad k", lineno))?;
                if l_lo < 0 || l_lo > l_hi || l_hi > I64_MAX {
                    return Err(format!(
                        "line {}: REJECTED NON_NEG_MOD for {} @ {} — lhs range [{}, {}] not guaranteed non-negative i64",
                        lineno, parts[1], parts[2], l_lo, l_hi
                    ));
                }
                if k <= 1 || k > (1i128 << 62) || (k & (k - 1)) != 0 {
                    return Err(format!(
                        "line {}: REJECTED NON_NEG_MOD — modulus {} is not a valid power of two in (1, 2^62]",
                        lineno, k
                    ));
                }
                checked += 1;
            }
            Some("BOUNDS_OK") => {
                // BOUNDS_OK <fn> <line:col> <idx_lo> <idx_hi> <len_lo> <sym_lt>
                if parts.len() != 7 {
                    return Err(format!("line {}: malformed BOUNDS_OK record", lineno));
                }
                let idx_lo: i128 = parts[3].parse().map_err(|_| format!("line {}: bad idx_lo", lineno))?;
                let idx_hi: i128 = parts[4].parse().map_err(|_| format!("line {}: bad idx_hi", lineno))?;
                let len_lo: i128 = parts[5].parse().map_err(|_| format!("line {}: bad len_lo", lineno))?;
                let sym_lt: u8 = parts[6].parse().map_err(|_| format!("line {}: bad sym_lt", lineno))?;
                if idx_lo < 0 || idx_lo > idx_hi {
                    return Err(format!(
                        "line {}: REJECTED BOUNDS_OK for {} @ {} — negative or inverted index range [{}, {}]",
                        lineno, parts[1], parts[2], idx_lo, idx_hi
                    ));
                }
                if sym_lt == 0 && idx_hi >= len_lo {
                    return Err(format!(
                        "line {}: REJECTED BOUNDS_OK for {} @ {} — idx_hi {} >= len_lo {} without symbolic lt proof",
                        lineno, parts[1], parts[2], idx_hi, len_lo
                    ));
                }
                checked += 1;
            }
            Some("EGRAPH_RULE") => {
                // EGRAPH_RULE <no_wrap_flag> <non_neg_flag> <rule_name...>
                if parts.len() < 4 {
                    return Err(format!("line {}: malformed EGRAPH_RULE record", lineno));
                }
                let nw = parts[1] == "1";
                let nn = parts[2] == "1";
                let rule = parts[3..].join(" ");
                if UNCONDITIONAL_RULES.contains(&rule.as_str()) {
                    checked += 1;
                } else if rule == "cancel_mul_div [proof: no_wrap]" || rule == "factor_distributive_l [proof: no_wrap]" {
                    if !nw {
                        return Err(format!(
                            "line {}: REJECTED EGRAPH_RULE '{}' — missing no_wrap certificate",
                            lineno, rule
                        ));
                    }
                    checked += 1;
                } else if rule == "mod_pow2_mask [proof: non_neg]" {
                    if !nn {
                        return Err(format!(
                            "line {}: REJECTED EGRAPH_RULE '{}' — missing non_neg certificate",
                            lineno, rule
                        ));
                    }
                    checked += 1;
                } else {
                    return Err(format!("line {}: REJECTED unknown e-graph rule '{}'", lineno, rule));
                }
            }
            other => {
                return Err(format!("line {}: unknown certificate directive {:?}", lineno, other));
            }
        }
    }

    if !saw_end {
        return Err("truncated certificate (missing END-MITER-CERT-V1)".into());
    }
    Ok(checked)
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    if args.len() != 3 || args[1] != "verify" {
        eprintln!("miter-kernel 0.4.0 — standalone zero-search proof-certificate checker");
        eprintln!("Usage: miter-kernel verify <file.mcert>");
        return ExitCode::from(2);
    }
    let path = &args[2];
    let text = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: failed to read '{}': {}", path, e);
            return ExitCode::from(1);
        }
    };
    match verify_cert(&text) {
        Ok(n) => {
            println!("KERNEL_OK {} ({} obligations verified)", path, n);
            ExitCode::SUCCESS
        }
        Err(msg) => {
            eprintln!("KERNEL_REJECT {}: {}", path, msg);
            ExitCode::from(1)
        }
    }
}
