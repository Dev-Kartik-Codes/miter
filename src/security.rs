use crate::ast::*;
use crate::types::Diagnostic;
use std::collections::{HashMap, HashSet};

/// Hardened Security & Branded-Region Verification:
/// 1. Real type-based `Secret<T>` taint tracking (NO variable-name substring guessing!).
///    In `@constant_time` functions, rejects:
///      - secret-dependent `if` branches (`E_CT_SECRET_BRANCH`)
///      - secret-dependent `while` loop conditions (`E_CT_SECRET_LOOP`)
///      - secret-dependent array indices (`E_CT_SECRET_INDEX`)
///      - secret-dependent `div`/`mod` (`E_CT_SECRET_DIV`)
///    Also rejects untyped `Secret<T>` leaks even if a developer renames `secret_key` -> `pw`.
/// 2. `@no_alloc` enforcement (`E_ALLOC_IN_NO_ALLOC`).
/// 3. `BrandedVec` / `GhostCell` provenance propagation across `let` copies & assignments (`E_BRAND_MISMATCH`).
pub fn check_security_and_brands(prog: &Program) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    for f in &prog.funcs {
        let is_ct = f.is_constant_time;
        let is_no_alloc = f.is_no_alloc;
        let mut secrets: HashSet<String> = HashSet::new();
        let mut brands: HashMap<String, String> = HashMap::new();

        for p in &f.params {
            if p.ty.is_secret() {
                secrets.insert(p.name.clone());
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
        Expr::Call { args, .. } => {
            for a in args {
                if let Some(s) = expr_uses_secret(&a.expr, secrets) {
                    return Some(s);
                }
            }
            None
        }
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
            Stmt::Let { name, ty, value, span, .. } => {
                if is_no_alloc && matches!(value, Expr::ArrayLit(_, _)) {
                    diags.push(Diagnostic::err(
                        "E_ALLOC_IN_NO_ALLOC",
                        "security",
                        format!("function '{}' is @no_alloc and cannot allocate array/Vec literal '{}'", fn_name, name),
                        *span,
                    ));
                }
                if ty.as_ref().map(|t| t.is_secret()).unwrap_or(false)
                    || expr_uses_secret(value, secrets).is_some()
                {
                    secrets.insert(name.clone());
                }
                // BrandedVec mint OR provenance copy propagation (`let id_copy = id1`)!
                if let Expr::Call { callee, args, .. } = value {
                    if callee == "brand_push" || callee == "brand_id" {
                        if let Some(first) = args.first() {
                            if let Expr::Var(rv, _) = &first.expr {
                                brands.insert(name.clone(), rv.clone());
                            }
                        }
                    }
                } else if let Expr::Var(src, _) = value {
                    if let Some(origin) = brands.get(src).cloned() {
                        brands.insert(name.clone(), origin);
                    }
                }
                check_expr(value, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            }
            Stmt::Assign { target, value, .. } => {
                if let AssignTarget::Var(v) = target {
                    if expr_uses_secret(value, secrets).is_some() {
                        secrets.insert(v.clone());
                    }
                    if let Expr::Var(src, _) = value {
                        if let Some(origin) = brands.get(src).cloned() {
                            brands.insert(v.clone(), origin);
                        } else {
                            brands.remove(v);
                        }
                    } else {
                        brands.remove(v);
                    }
                }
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
                            format!("constant_time function '{}' branches on Secret value '{}'", fn_name, sec),
                            *span,
                        )
                        .with_hint("Use branchless constant-time select/masking instead of `if`."),
                    );
                }
            }
            check_expr(cond, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            check_blk(then_blk, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            if let Some(eb) = else_blk {
                check_blk(eb, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            }
        }
        Expr::While { cond, body, span, .. } => {
            // P0 fix (`exp8`): reject secret-dependent loop conditions!
            if is_ct {
                if let Some(sec) = expr_uses_secret(cond, secrets) {
                    diags.push(Diagnostic::err(
                        "E_CT_SECRET_LOOP",
                        "security",
                        format!("constant_time function '{}' loops on Secret condition involving '{}' (timing leak!)", fn_name, sec),
                        *span,
                    ));
                }
            }
            check_expr(cond, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            check_blk(body, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
        }
        Expr::ForRange { start, end, body, span, .. } => {
            if is_ct {
                if let Some(sec) = expr_uses_secret(start, secrets).or_else(|| expr_uses_secret(end, secrets)) {
                    diags.push(Diagnostic::err(
                        "E_CT_SECRET_LOOP",
                        "security",
                        format!("constant_time function '{}' uses Secret bound '{}' in for-range loop", fn_name, sec),
                        *span,
                    ));
                }
            }
            check_expr(start, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            check_expr(end, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            check_blk(body, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
        }
        Expr::Index { obj, idx, span } => {
            if is_ct {
                if let Some(sec) = expr_uses_secret(idx, secrets) {
                    diags.push(Diagnostic::err(
                        "E_CT_SECRET_INDEX",
                        "security",
                        format!("constant_time function '{}' indexes memory using Secret value '{}'", fn_name, sec),
                        *span,
                    ));
                }
            }
            if let (Expr::Var(arr, _), Expr::Var(iv, _)) = (obj.as_ref(), idx.as_ref()) {
                if let Some(origin_region) = brands.get(iv) {
                    if origin_region != arr {
                        diags.push(Diagnostic::err(
                            "E_BRAND_MISMATCH",
                            "security",
                            format!("branded index '{}' belongs to region '{}', cannot index '{}'", iv, origin_region, arr),
                            *span,
                        ));
                    }
                }
            }
            check_expr(obj, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            check_expr(idx, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
        }
        Expr::SliceRange { obj, start, end, span } => {
            if is_ct {
                if let Some(sec) = expr_uses_secret(start, secrets).or_else(|| expr_uses_secret(end, secrets)) {
                    diags.push(Diagnostic::err(
                        "E_CT_SECRET_INDEX",
                        "security",
                        format!("constant_time function '{}' slices memory using Secret bound '{}'", fn_name, sec),
                        *span,
                    ));
                }
            }
            check_expr(obj, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            check_expr(start, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            check_expr(end, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
        }
        Expr::StructLit { fields, .. } => {
            for (_, fe) in fields {
                check_expr(fe, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            }
        }
        Expr::EnumVariant { payload, .. } => {
            if let Some(p) = payload {
                check_expr(p, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            }
        }
        Expr::Match { scrutinee, arms, span } => {
            if is_ct {
                if let Some(sec) = expr_uses_secret(scrutinee, secrets) {
                    diags.push(Diagnostic::err(
                        "E_CT_SECRET_BRANCH",
                        "security",
                        format!("constant_time function '{}' matches on Secret value '{}'", fn_name, sec),
                        *span,
                    ));
                }
            }
            check_expr(scrutinee, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            for a in arms {
                check_expr(&a.body, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            }
        }
        Expr::Call { callee, args, span } => {
            if is_no_alloc && (callee == "vec_new" || callee == "vec_new_f64" || callee == "vec_push" || callee == "vec_push_f64") {
                diags.push(Diagnostic::err(
                    "E_ALLOC_IN_NO_ALLOC",
                    "security",
                    format!("function '{}' is @no_alloc and cannot call heap-allocating '{}'", fn_name, callee),
                    *span,
                ));
            }
            if callee == "brand_get" && args.len() == 2 {
                if let (Expr::Var(arr, _), Expr::Var(iv, _)) = (&args[0].expr, &args[1].expr) {
                    if let Some(origin_region) = brands.get(iv) {
                        if origin_region != arr {
                            diags.push(Diagnostic::err(
                                "E_BRAND_MISMATCH",
                                "security",
                                format!("branded index '{}' belongs to region '{}', cannot access region '{}'", iv, origin_region, arr),
                                *span,
                            ));
                        }
                    }
                }
            }
            for a in args {
                check_expr(&a.expr, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            }
        }
        Expr::MethodCall { receiver, method, args, span } => {
            if is_no_alloc && method == "push" {
                diags.push(Diagnostic::err(
                    "E_ALLOC_IN_NO_ALLOC",
                    "security",
                    format!("function '{}' is @no_alloc and cannot call heap-growing '.push()'", fn_name),
                    *span,
                ));
            }
            check_expr(receiver, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            for a in args {
                check_expr(&a.expr, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            }
        }
        Expr::Bin { op: BinOp::Div | BinOp::Mod, left, right, span } => {
            if is_ct {
                if let Some(sec) = expr_uses_secret(left, secrets).or_else(|| expr_uses_secret(right, secrets)) {
                    diags.push(Diagnostic::err(
                        "E_CT_SECRET_DIV",
                        "security",
                        format!("constant_time function '{}' performs variable-time division on Secret '{}'", fn_name, sec),
                        *span,
                    ));
                }
            }
            check_expr(left, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            check_expr(right, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
        }
        Expr::Bin { left, right, .. } => {
            check_expr(left, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            check_expr(right, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
        }
        Expr::Block(b, _) => check_blk(b, fn_name, is_ct, is_no_alloc, secrets, brands, diags),
        Expr::Try { body, catch_body, .. } => {
            check_blk(body, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            if let Some(cb) = catch_body {
                check_blk(cb, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            }
        }
        Expr::ArrayLit(elems, _) => {
            for el in elems {
                check_expr(el, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
            }
        }
        Expr::Un { expr: e, .. } | Expr::Move(e, _) | Expr::View(e, _) | Expr::Len { obj: e, .. } | Expr::Field { obj: e, .. } => {
            check_expr(e, fn_name, is_ct, is_no_alloc, secrets, brands, diags);
        }
        _ => {}
    }
}
