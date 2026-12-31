use crate::ast::*;
use crate::types::Diagnostic;
use std::collections::{HashMap, HashSet};

/// Frontier Security & Memory-Region Verification:
/// 1. `#[constant_time]` non-interference taint check: forbids secret-dependent branches,
///    secret-dependent array indexing (cache-timing side channels!), and variable-time div/mod!
/// 2. `#[no_alloc]` check: forbids heap allocations / array literals on hot paths or embedded kernels.
/// 3. `BrandedVec` / `GhostCell` region provenance check: rejects indexing region `b` with an
///    index token minted from region `a` (`E_BRAND_MISMATCH`) — enabling zero-bounds-check graphs!
pub fn check_security_and_brands(prog: &Program) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    for f in &prog.funcs {
        let is_ct = f.is_constant_time;
        let is_no_alloc = f.is_no_alloc;
        let mut secrets: HashSet<String> = HashSet::new();
        let mut brands: HashMap<String, String> = HashMap::new(); // idx_var -> region_var

        if is_ct {
            for p in &f.params {
                if p.name.contains("secret") || p.name.contains("key") || p.name.contains("nonce") {
                    secrets.insert(p.name.clone());
                }
            }
        }
        check_blk(&f.body, &f.name, is_ct, is_no_alloc, &mut secrets, &mut brands, &mut diags);
    }
    diags
}

fn expr_uses_secret(e: &Expr, secrets: &HashSet<String>) -> Option<String> {
    match e {
        Expr::Var(n, _) if secrets.contains(n) => Some(n.clone()),
        Expr::Bin { left, right, .. } => expr_uses_secret(left, secrets).or_else(|| expr_uses_secret(right, secrets)),
        Expr::Un { expr, .. } | Expr::Move(expr, _) | Expr::View(expr, _) => expr_uses_secret(expr, secrets),
        Expr::Index { obj, idx, .. } => expr_uses_secret(obj, secrets).or_else(|| expr_uses_secret(idx, secrets)),
        _ => None,
    }
}

fn check_blk(
    blk: &Block,
    fn_name: &str,
    is_ct: bool,
    is_no_alloc: bool,
    secrets: &mut HashSet<String>,
    brands: &mut HashMap<String, String>,
    diags: &mut Vec<Diagnostic>,
) {
    for s in &blk.stmts {
        match s {
            Stmt::Let { name, value, span, .. } => {
                if is_no_alloc && matches!(value, Expr::ArrayLit(_, _)) {
                    diags.push(Diagnostic::err(
                        "E_ALLOC_IN_NO_ALLOC",
                        "security",
                        format!("function '{}' is #[no_alloc] and cannot allocate array/Vec literal '{}'", fn_name, name),
                        *span,
                    ));
                }
                if is_ct && expr_uses_secret(value, secrets).is_some() {
                    secrets.insert(name.clone());
                }
                // Detect BrandedVec mint: `let id = brand_push(mut g, ...)`
                if let Expr::Call { callee, args, .. } = value {
                    if callee == "brand_push" || callee == "brand_id" {
                        if let Some(first) = args.first() {
                            if let Expr::Var(rv, _) = &first.expr {
                                brands.insert(name.clone(), rv.clone());
                            }
                        }
                    }
                }
                check_expr(value, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            }
            Stmt::Assign { value, .. } => {
                check_expr(value, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            }
            Stmt::Return { value: Some(v), .. } => {
                check_expr(v, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            }
            Stmt::Expr { expr, .. } => {
                check_expr(expr, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            }
            Stmt::Provide { body, .. } => {
                check_blk(body, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            }
            _ => {}
        }
    }
    if let Some(t) = &blk.tail {
        check_expr(t, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
    }
}

fn check_expr(
    e: &Expr,
    fn_name: &str,
    is_ct: bool,
    is_no_alloc: bool,
    secrets: &mut HashSet<String>,
    brands: &mut HashMap<String, String>,
    diags: &mut Vec<Diagnostic>,
) {
    match e {
        Expr::If { cond, then_blk, else_blk, span } => {
            if is_ct {
                if let Some(sec) = expr_uses_secret(cond, secrets) {
                    diags.push(
                        Diagnostic::err(
                            "E_CT_SECRET_BRANCH",
                            "security",
                            format!(
                                "constant_time function '{}' branches on secret '{}' (timing side-channel leak!)",
                                fn_name, sec
                            ),
                            *span,
                        )
                        .with_hint("Use branchless constant-time select / bitmask arithmetic instead of `if`."),
                    );
                }
            }
            check_blk(then_blk, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            if let Some(eb) = else_blk {
                check_blk(eb, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            }
        }
        Expr::Index { obj, idx, span } => {
            if is_ct {
                if let Some(sec) = expr_uses_secret(idx, secrets) {
                    diags.push(Diagnostic::err(
                        "E_CT_SECRET_INDEX",
                        "security",
                        format!(
                            "constant_time function '{}' indexes memory using secret '{}' (cache-timing leak!)",
                            fn_name, sec
                        ),
                        *span,
                    ));
                }
            }
            if let (Expr::Var(arr, _), Expr::Var(iv, _)) = (obj.as_ref(), idx.as_ref()) {
                if let Some(origin_region) = brands.get(iv) {
                    if origin_region != arr {
                        diags.push(
                            Diagnostic::err(
                                "E_BRAND_MISMATCH",
                                "security",
                                format!(
                                    "branded index '{}' belongs to region '{}', cannot index '{}' (closes GhostCell cross-arena bug!)",
                                    iv, origin_region, arr
                                ),
                                *span,
                            )
                            .with_hint(format!("Use '{}' with an index minted from '{}'.", arr, arr)),
                        );
                    }
                }
            }
        }
        Expr::Call { callee, args, span } if callee == "brand_get" => {
            if args.len() == 2 {
                if let (Expr::Var(arr, _), Expr::Var(iv, _)) = (&args[0].expr, &args[1].expr) {
                    if let Some(origin_region) = brands.get(iv) {
                        if origin_region != arr {
                            diags.push(
                                Diagnostic::err(
                                    "E_BRAND_MISMATCH",
                                    "security",
                                    format!(
                                        "branded index '{}' belongs to region '{}', cannot access region '{}'",
                                        iv, origin_region, arr
                                    ),
                                    *span,
                                ),
                            );
                        }
                    }
                }
            }
        }
        Expr::Bin { op: BinOp::Div | BinOp::Mod, left, right, span } if is_ct => {
            if let Some(sec) = expr_uses_secret(left, secrets).or_else(|| expr_uses_secret(right, secrets)) {
                diags.push(Diagnostic::err(
                    "E_CT_SECRET_DIV",
                    "security",
                    format!(
                        "constant_time function '{}' performs variable-time division on secret '{}'",
                        fn_name, sec
                    ),
                    *span,
                ));
            }
        }
        Expr::Bin { left, right, .. } => {
            check_expr(left, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            check_expr(right, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
        }
        Expr::While { cond, body, .. } => {
            check_expr(cond, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            check_blk(body, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
        }
        _ => {}
    }
}
