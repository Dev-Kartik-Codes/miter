use crate::ast::*;
use crate::types::Diagnostic;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone)]
pub struct FnEffects {
    pub needs: HashSet<String>,
    pub fails: HashSet<String>,
}

pub fn check_effects(prog: &Program) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    let mut sigs: HashMap<String, FnEffects> = HashMap::new();

    for f in &prog.funcs {
        sigs.insert(
            f.name.clone(),
            FnEffects {
                needs: f.needs.iter().cloned().collect(),
                fails: f.fails.iter().cloned().collect(),
            },
        );
    }

    // Built-in ambient services
    sigs.insert(
        "println".into(),
        FnEffects {
            needs: ["Stdio".into()].into_iter().collect(),
            fails: HashSet::new(),
        },
    );
    sigs.insert(
        "Fs.read_u64".into(),
        FnEffects {
            needs: ["Fs".into()].into_iter().collect(),
            fails: ["IoError".into()].into_iter().collect(),
        },
    );
    sigs.insert(
        "Fs.write".into(),
        FnEffects {
            needs: ["Fs".into()].into_iter().collect(),
            fails: ["IoError".into()].into_iter().collect(),
        },
    );
    sigs.insert(
        "std.sys.Fs.write".into(),
        FnEffects {
            needs: ["std.sys.Fs".into()].into_iter().collect(),
            fails: ["IoError".into()].into_iter().collect(),
        },
    );
    for ex in &prog.externs {
        sigs.insert(
            ex.name.clone(),
            FnEffects {
                needs: ["UnsafeFFI".into()].into_iter().collect(),
                fails: HashSet::new(),
            },
        );
    }

    for f in &prog.funcs {
        let declared_needs: HashSet<String> = f.needs.iter().cloned().collect();
        let declared_fails: HashSet<String> = f.fails.iter().cloned().collect();

        if f.is_pure && !declared_needs.is_empty() {
            diags.push(Diagnostic::err(
                "E_PURE_WITH_NEEDS",
                "effects",
                format!(
                    "function '{}' is marked pure/total but declares needs {:?}",
                    f.name, f.needs
                ),
                f.span,
            ));
        }
        if f.is_total && !declared_fails.is_empty() {
            diags.push(Diagnostic::err(
                "E_TOTAL_WITH_FAILS",
                "effects",
                format!(
                    "function '{}' is marked total but can fail with {:?}",
                    f.name, f.fails
                ),
                f.span,
            ));
        }

        // Sealed functions must not carry ambient IO unless explicitly opted out
        if f.tier == VerifyTier::Sealed && !declared_needs.is_empty() {
            diags.push(Diagnostic::err(
                "E_SEALED_UNCONFINED_IO",
                "effects",
                format!(
                    "sealed function '{}' cannot hold ambient IO needs {:?}; isolate IO behind an audited boundary",
                    f.name, f.needs
                ),
                f.span,
            ));
        }

        let mut active_provides: HashSet<String> = HashSet::new();
        check_block_fx(
            &f.body,
            &f.name,
            f.is_pure,
            f.is_total,
            &declared_needs,
            &declared_fails,
            &mut active_provides,
            &sigs,
            &mut diags,
        );
    }

    diags
}

fn service_satisfied(req: &str, declared: &HashSet<String>, provided: &HashSet<String>) -> bool {
    if declared.contains(req) || provided.contains(req) {
        return true;
    }
    // MemFs satisfies Fs in tests/sandboxes (attenuated capability substitution)
    if (req == "Fs" || req == "std.sys.Fs") && (provided.contains("MemFs") || provided.contains("std.sys.MemFs")) {
        return true;
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn check_block_fx(
    blk: &Block,
    fn_name: &str,
    is_pure: bool,
    is_total: bool,
    declared_needs: &HashSet<String>,
    declared_fails: &HashSet<String>,
    provided: &mut HashSet<String>,
    sigs: &HashMap<String, FnEffects>,
    diags: &mut Vec<Diagnostic>,
) {
    for stmt in &blk.stmts {
        match stmt {
            Stmt::Let { value, .. } | Stmt::Assign { value, .. } => {
                check_expr_fx(value, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            }
            Stmt::Return { value: Some(v), .. } => {
                check_expr_fx(v, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            }
            Stmt::Return { value: None, .. } => {}
            Stmt::Fail { err_name, span } => {
                if is_total {
                    diags.push(Diagnostic::err(
                        "E_TOTAL_FAIL",
                        "effects",
                        format!("total function '{}' cannot raise failure '{}'", fn_name, err_name),
                        *span,
                    ));
                } else if !declared_fails.contains(err_name) {
                    diags.push(
                        Diagnostic::err(
                            "E_UNDECLARED_FAILURE",
                            "effects",
                            format!("function '{}' raises '{}' without declaring `fails {{ {} }}`", fn_name, err_name, err_name),
                            *span,
                        )
                        .with_hint(format!("Add `fails {{ {} }}` to '{}' or handle it in a try/catch block.", err_name, fn_name)),
                    );
                }
            }
            Stmt::Provide { services, body, .. } => {
                let mut inner_prov = provided.clone();
                for s in services {
                    inner_prov.insert(s.clone());
                }
                check_block_fx(body, fn_name, is_pure, is_total, declared_needs, declared_fails, &mut inner_prov, sigs, diags);
            }
            Stmt::Expr { expr, .. } => {
                check_expr_fx(expr, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            }
        }
    }
    if let Some(tail) = &blk.tail {
        check_expr_fx(tail, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
    }
}

#[allow(clippy::too_many_arguments)]
fn check_expr_fx(
    expr: &Expr,
    fn_name: &str,
    is_pure: bool,
    is_total: bool,
    declared_needs: &HashSet<String>,
    declared_fails: &HashSet<String>,
    provided: &mut HashSet<String>,
    sigs: &HashMap<String, FnEffects>,
    diags: &mut Vec<Diagnostic>,
) {
    match expr {
        Expr::Call { callee, args, span } => {
            for a in args {
                check_expr_fx(&a.expr, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            }
            if let Some(fx) = sigs.get(callee) {
                for n in &fx.needs {
                    if is_pure {
                        diags.push(Diagnostic::err(
                            "E_EFFECT_IN_PURE",
                            "effects",
                            format!("pure/total function '{}' cannot call effectful '{}' requiring capability '{}'", fn_name, callee, n),
                            *span,
                        ));
                    } else if !service_satisfied(n, declared_needs, provided) {
                        diags.push(
                            Diagnostic::err(
                                "E_MISSING_CAPABILITY",
                                "effects",
                                format!("call to '{}' in '{}' requires unprovided capability '{}'", callee, fn_name, n),
                                *span,
                            )
                            .with_hint(format!("Add `needs {{ {} }}` to '{}' or wrap with `provide {{ {} }}`.", n, fn_name, n)),
                        );
                    }
                }
                for fl in &fx.fails {
                    if is_total {
                        diags.push(Diagnostic::err(
                            "E_TOTAL_CALLS_FALLIBLE",
                            "effects",
                            format!("total function '{}' cannot call fallible '{}' (fails {{ {} }})", fn_name, callee, fl),
                            *span,
                        ));
                    } else if !declared_fails.contains(fl) {
                        diags.push(Diagnostic::err(
                            "E_UNHANDLED_FAILURE",
                            "effects",
                            format!("call to '{}' in '{}' may fail with '{}' which is not declared or caught", callee, fn_name, fl),
                            *span,
                        ));
                    }
                }
            }
        }
        Expr::MethodCall { receiver, method, args, span } => {
            check_expr_fx(receiver, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            for a in args {
                check_expr_fx(&a.expr, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            }
            if let Expr::Var(rv, _) = receiver.as_ref() {
                let qname = format!("{}.{}", rv, method);
                if let Some(fx) = sigs.get(&qname) {
                    for n in &fx.needs {
                        if is_pure {
                            diags.push(Diagnostic::err(
                                "E_EFFECT_IN_PURE",
                                "effects",
                                format!("pure/total function '{}' cannot call effectful '{}' requiring capability '{}'", fn_name, qname, n),
                                *span,
                            ));
                        } else if !service_satisfied(n, declared_needs, provided) {
                            diags.push(
                                Diagnostic::err(
                                    "E_MISSING_CAPABILITY",
                                    "effects",
                                    format!("call to '{}' in '{}' requires unprovided capability '{}'", qname, fn_name, n),
                                    *span,
                                )
                                .with_hint(format!("Add `needs {{ {} }}` to '{}' or wrap with `provide {{ {} }}`.", n, fn_name, n)),
                            );
                        }
                    }
                    for fl in &fx.fails {
                        if is_total {
                            diags.push(Diagnostic::err(
                                "E_TOTAL_CALLS_FALLIBLE",
                                "effects",
                                format!("total function '{}' cannot call fallible '{}' (fails {{ {} }})", fn_name, qname, fl),
                                *span,
                            ));
                        } else if !declared_fails.contains(fl) {
                            diags.push(Diagnostic::err(
                                "E_UNHANDLED_FAILURE",
                                "effects",
                                format!("call to '{}' in '{}' may fail with '{}' which is not declared or caught", qname, fn_name, fl),
                                *span,
                            ));
                        }
                    }
                }
            }
        }
        Expr::Move(e, _) | Expr::View(e, _) | Expr::Len { obj: e, .. } | Expr::Field { obj: e, .. } | Expr::Un { expr: e, .. } => {
            check_expr_fx(e, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
        }
        Expr::ArrayLit(es, _) => {
            for e in es {
                check_expr_fx(e, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            }
        }
        Expr::Index { obj, idx, .. } => {
            check_expr_fx(obj, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            check_expr_fx(idx, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
        }
        Expr::Bin { left, right, .. } => {
            check_expr_fx(left, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            check_expr_fx(right, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
        }
        Expr::If { cond, then_blk, else_blk, .. } => {
            check_expr_fx(cond, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            check_block_fx(then_blk, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            if let Some(eb) = else_blk {
                check_block_fx(eb, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            }
        }
        Expr::While { cond, body, .. } => {
            check_expr_fx(cond, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            check_block_fx(body, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
        }
        Expr::ForRange { start, end, body, .. } => {
            check_expr_fx(start, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            check_expr_fx(end, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            check_block_fx(body, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
        }
        Expr::SliceRange { obj, start, end, .. } => {
            check_expr_fx(obj, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            check_expr_fx(start, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            check_expr_fx(end, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
        }
        Expr::StructLit { fields, .. } => {
            for (_, fe) in fields {
                check_expr_fx(fe, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            }
        }
        Expr::EnumVariant { payload, .. } => {
            if let Some(p) = payload {
                check_expr_fx(p, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            }
        }
        Expr::Match { scrutinee, arms, .. } => {
            check_expr_fx(scrutinee, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            for arm in arms {
                check_expr_fx(&arm.body, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            }
        }
        Expr::Try { body, catch_body, .. } => {
            // Try catches all failures inside body if catch_body is present
            let empty = HashSet::new();
            let eff_fails = if catch_body.is_some() {
                // Allow any failure inside try { ... } catch { ... }
                let mut wide = declared_fails.clone();
                for fx in sigs.values() {
                    for fl in &fx.fails {
                        wide.insert(fl.clone());
                    }
                }
                wide
            } else {
                empty
            };
            let fail_ref = if catch_body.is_some() { &eff_fails } else { declared_fails };
            check_block_fx(body, fn_name, is_pure, false, declared_needs, fail_ref, provided, sigs, diags);
            if let Some(cb) = catch_body {
                check_block_fx(cb, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
            }
        }
        Expr::Block(b, _) => {
            check_block_fx(b, fn_name, is_pure, is_total, declared_needs, declared_fails, provided, sigs, diags);
        }
        Expr::Int(_, _) | Expr::Float(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) | Expr::Var(_, _) => {}
    }
}
