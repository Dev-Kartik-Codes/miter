use crate::ast::*;
use crate::lexer::Span;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub code: &'static str,
    pub phase: &'static str,
    pub message: String,
    pub span: Span,
    pub fix_hint: Option<String>,
}

impl Diagnostic {
    pub fn err(code: &'static str, phase: &'static str, message: impl Into<String>, span: Span) -> Self {
        Self {
            code,
            phase,
            message: message.into(),
            span,
            fix_hint: None,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.fix_hint = Some(hint.into());
        self
    }

    pub fn to_json(&self) -> String {
        let hint = match &self.fix_hint {
            Some(h) => format!("\"{}\"", escape_json(h)),
            None => "null".into(),
        };
        format!(
            "{{\"code\":\"{}\",\"phase\":\"{}\",\"line\":{},\"col\":{},\"message\":\"{}\",\"fix_hint\":{}}}",
            self.code,
            self.phase,
            self.span.line,
            self.span.col,
            escape_json(&self.message),
            hint
        )
    }
}

pub fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out
}

pub fn check_types(prog: &Program) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    let const_names: HashSet<&str> = prog.consts.iter().map(|c| c.name.as_str()).collect();
    let mut fn_sigs: HashMap<&str, (&[Param], &TypeExpr, VerifyTier)> = HashMap::new();
    for f in &prog.funcs {
        fn_sigs.insert(f.name.as_str(), (&f.params, &f.ret, f.tier));
    }
    let mut structs: HashMap<&str, HashMap<&str, &TypeExpr>> = HashMap::new();
    for s in &prog.structs {
        let mut fm = HashMap::new();
        for fld in &s.fields {
            fm.insert(fld.name.as_str(), &fld.ty);
        }
        structs.insert(s.name.as_str(), fm);
    }

    for f in &prog.funcs {
        let mut env: HashMap<String, TypeExpr> = HashMap::new();
        for p in &f.params {
            env.insert(p.name.clone(), p.ty.clone());
        }
        for c in &prog.consts {
            env.insert(c.name.clone(), c.ty.clone());
        }

        // Check contracts are boolean expressions
        for req in &f.requires {
            let t = infer_expr(req, f.tier, &f.ret, &mut env, &fn_sigs, &structs, &const_names, &mut diags);
            if let Some(ty) = t {
                if ty != TypeExpr::Bool {
                    diags.push(Diagnostic::err(
                        "E_CONTRACT_NOT_BOOL",
                        "types",
                        format!("requires clause must evaluate to bool, found {}", ty.display()),
                        req.span(),
                    ));
                }
            }
        }

        let mut ens_env = env.clone();
        ens_env.insert("result".into(), f.ret.clone());
        for ens in &f.ensures {
            let t = infer_expr(ens, f.tier, &f.ret, &mut ens_env, &fn_sigs, &structs, &const_names, &mut diags);
            if let Some(ty) = t {
                if ty != TypeExpr::Bool {
                    diags.push(Diagnostic::err(
                        "E_CONTRACT_NOT_BOOL",
                        "types",
                        format!("ensures clause must evaluate to bool, found {}", ty.display()),
                        ens.span(),
                    ));
                }
            }
        }

        let body_ty = check_block(&f.body, f.tier, &f.ret, &mut env, &fn_sigs, &structs, &const_names, &mut diags);
        if f.ret != TypeExpr::Unit {
            if let Some(bt) = body_ty {
                if !types_compatible(&f.ret, &bt) {
                    diags.push(Diagnostic::err(
                        "E_TYPE_MISMATCH",
                        "types",
                        format!("function '{}' declares return type {}, body yields {}", f.name, f.ret.display(), bt.display()),
                        f.span,
                    ));
                }
            }
        }
    }

    diags
}

fn types_compatible(expected: &TypeExpr, actual: &TypeExpr) -> bool {
    if expected == actual {
        return true;
    }
    matches!(
        (expected, actual),
        (TypeExpr::Slice(a), TypeExpr::Vec(b)) | (TypeExpr::Vec(a), TypeExpr::Slice(b)) if a == b
    )
}

#[allow(clippy::too_many_arguments)]
fn check_block(
    blk: &Block,
    caller_tier: VerifyTier,
    fn_ret: &TypeExpr,
    env: &mut HashMap<String, TypeExpr>,
    fn_sigs: &HashMap<&str, (&[Param], &TypeExpr, VerifyTier)>,
    structs: &HashMap<&str, HashMap<&str, &TypeExpr>>,
    const_names: &HashSet<&str>,
    diags: &mut Vec<Diagnostic>,
) -> Option<TypeExpr> {
    let mut local_env = env.clone();
    let mut diverges = false;
    for stmt in &blk.stmts {
        match stmt {
            Stmt::Let { name, ty, value, span, .. } => {
                let vt = infer_expr(value, caller_tier, fn_ret, &mut local_env, fn_sigs, structs, const_names, diags);
                if let (Some(ann), Some(ref inferred)) = (ty, &vt) {
                    if !types_compatible(ann, inferred) {
                        diags.push(Diagnostic::err(
                            "E_TYPE_MISMATCH",
                            "types",
                            format!("binding '{}' annotated as {}, got {}", name, ann.display(), inferred.display()),
                            *span,
                        ));
                    }
                    local_env.insert(name.clone(), ann.clone());
                } else if let Some(t) = ty.clone().or(vt) {
                    local_env.insert(name.clone(), t);
                }
            }
            Stmt::Assign { target, value, span } => {
                let vt = infer_expr(value, caller_tier, fn_ret, &mut local_env, fn_sigs, structs, const_names, diags);
                match target {
                    AssignTarget::Var(v) => {
                        match local_env.get(v) {
                            None => {
                                diags.push(Diagnostic::err(
                                    "E_UNDEFINED_VAR",
                                    "types",
                                    format!("assignment to undefined variable '{}'", v),
                                    *span,
                                ));
                            }
                            Some(expected) => {
                                if let Some(actual) = &vt {
                                    if !types_compatible(expected, actual) {
                                        diags.push(Diagnostic::err(
                                            "E_ASSIGN_TYPE_MISMATCH",
                                            "types",
                                            format!(
                                                "cannot assign {} to variable '{}' of type {}",
                                                actual.display(),
                                                v,
                                                expected.display()
                                            ),
                                            *span,
                                        ));
                                    }
                                }
                            }
                        }
                    }
                    AssignTarget::Index(arr, idx) => {
                        let _ = infer_expr(idx, caller_tier, fn_ret, &mut local_env, fn_sigs, structs, const_names, diags);
                        if !local_env.contains_key(arr) {
                            diags.push(Diagnostic::err(
                                "E_UNDEFINED_VAR",
                                "types",
                                format!("indexed assignment to undefined variable '{}'", arr),
                                *span,
                            ));
                        }
                    }
                    AssignTarget::Field(obj, _) => {
                        if !local_env.contains_key(obj) {
                            diags.push(Diagnostic::err(
                                "E_UNDEFINED_VAR",
                                "types",
                                format!("field assignment on undefined variable '{}'", obj),
                                *span,
                            ));
                        }
                    }
                }
            }
            Stmt::Return { value, span } => {
                if let Some(v) = value {
                    if let Some(rt) = infer_expr(v, caller_tier, fn_ret, &mut local_env, fn_sigs, structs, const_names, diags) {
                        if !types_compatible(fn_ret, &rt) {
                            diags.push(Diagnostic::err(
                                "E_TYPE_MISMATCH",
                                "types",
                                format!("return expression has type {}, expected {}", rt.display(), fn_ret.display()),
                                *span,
                            ));
                        }
                    }
                } else if *fn_ret != TypeExpr::Unit {
                    diags.push(Diagnostic::err(
                        "E_TYPE_MISMATCH",
                        "types",
                        format!("bare return in function returning {}", fn_ret.display()),
                        *span,
                    ));
                }
                diverges = true;
            }
            Stmt::Fail { .. } => {
                diverges = true;
            }
            Stmt::Provide { body, .. } => {
                let _ = check_block(body, caller_tier, fn_ret, &mut local_env, fn_sigs, structs, const_names, diags);
            }
            Stmt::Expr { expr, .. } => {
                let _ = infer_expr(expr, caller_tier, fn_ret, &mut local_env, fn_sigs, structs, const_names, diags);
            }
        }
    }
    if let Some(tail) = &blk.tail {
        infer_expr(tail, caller_tier, fn_ret, &mut local_env, fn_sigs, structs, const_names, diags)
    } else if diverges {
        None
    } else {
        Some(TypeExpr::Unit)
    }
}

fn check_pattern(
    pat: &Pattern,
    const_names: &HashSet<&str>,
    span: Span,
    diags: &mut Vec<Diagnostic>,
) {
    match pat {
        Pattern::Variant { binding: Some(b), .. } | Pattern::Ident(b) => {
            if const_names.contains(b.as_str()) {
                diags.push(
                    Diagnostic::err(
                        "E_PATTERN_SHADOWS_CONST",
                        "types",
                        format!(
                            "pattern binding '{}' silently shadows constant '{}' (closes Rattle 'Some LIMIT' trap)",
                            b, b
                        ),
                        span,
                    )
                    .with_hint(format!("Use a guard `if x == {}` or rename the binding to lowercase.", b)),
                );
            } else if b.chars().next().map(|c| c.is_ascii_uppercase()).unwrap_or(false) && b != "_" {
                diags.push(
                    Diagnostic::err(
                        "E_UPPERCASE_PATTERN_BINDING",
                        "types",
                        format!(
                            "uppercase identifier '{}' in pattern cannot act as a silent catch-all binding",
                            b
                        ),
                        span,
                    )
                    .with_hint(format!("Match against constant with a guard `if x == {}`, or use lowercase binding.", b)),
                );
            }
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn infer_expr(
    expr: &Expr,
    caller_tier: VerifyTier,
    fn_ret: &TypeExpr,
    env: &mut HashMap<String, TypeExpr>,
    fn_sigs: &HashMap<&str, (&[Param], &TypeExpr, VerifyTier)>,
    structs: &HashMap<&str, HashMap<&str, &TypeExpr>>,
    const_names: &HashSet<&str>,
    diags: &mut Vec<Diagnostic>,
) -> Option<TypeExpr> {
    match expr {
        Expr::Int(_, _) => Some(TypeExpr::I64),
        Expr::Bool(_, _) => Some(TypeExpr::Bool),
        Expr::Str(_, _) => Some(TypeExpr::Str),
        Expr::Var(name, span) => {
            if let Some(ty) = env.get(name) {
                Some(ty.clone())
            } else {
                // Fail-closed: reject undefined identifiers!
                diags.push(Diagnostic::err(
                    "E_UNDEFINED_VAR",
                    "types",
                    format!("undefined identifier '{}'", name),
                    *span,
                ));
                None
            }
        }
        Expr::Move(inner, _) | Expr::View(inner, _) => {
            infer_expr(inner, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags)
        }
        Expr::ArrayLit(elems, _) => {
            let et = elems
                .first()
                .and_then(|e| infer_expr(e, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags))
                .unwrap_or(TypeExpr::I64);
            for e in elems.iter().skip(1) {
                let _ = infer_expr(e, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags);
            }
            Some(TypeExpr::Vec(Box::new(et)))
        }
        Expr::Field { obj, field, .. } => {
            if let Some(TypeExpr::Named(sn)) = infer_expr(obj, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags) {
                structs.get(sn.as_str()).and_then(|m| m.get(field.as_str()).map(|t| (*t).clone()))
            } else {
                None
            }
        }
        Expr::Index { obj, idx, .. } => {
            let _ = infer_expr(idx, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags);
            match infer_expr(obj, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags) {
                Some(TypeExpr::Vec(t)) | Some(TypeExpr::Slice(t)) => Some(*t),
                _ => None,
            }
        }
        Expr::Len { obj, .. } => {
            let _ = infer_expr(obj, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags);
            Some(TypeExpr::I64)
        }
        Expr::Call { callee, args, span } => {
            for a in args {
                let _ = infer_expr(&a.expr, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags);
            }
            match callee.as_str() {
                "split" | "std.text.split" => return Some(TypeExpr::Vec(Box::new(TypeExpr::Str))),
                "println" | "Fs.write" | "std.sys.Fs.write" => return Some(TypeExpr::Unit),
                "Fs.read_u64" | "std.sys.Fs.read_u64" => return Some(TypeExpr::I64),
                "brand_push" | "brand_id" | "brand_get" => return Some(TypeExpr::I64),
                _ => {}
            }
            if let Some((params, ret, callee_tier)) = fn_sigs.get(callee.as_str()) {
                if args.len() != params.len() {
                    diags.push(Diagnostic::err(
                        "E_ARITY_MISMATCH",
                        "types",
                        format!("call to '{}' expected {} args, got {}", callee, params.len(), args.len()),
                        *span,
                    ));
                }
                // Enforce monotonic verification tier rule from SPEC.md!
                if *callee_tier < caller_tier {
                    diags.push(
                        Diagnostic::err(
                            "E_TIER_VIOLATION",
                            "types",
                            format!(
                                "tier '{}' function cannot call lower-tier '{}' function '{}' without an explicit trust_boundary",
                                caller_tier.as_str(),
                                callee_tier.as_str(),
                                callee
                            ),
                            *span,
                        )
                        .with_hint(format!("Raise '{}' to @tier({}) or isolate behind a trust boundary.", callee, caller_tier.as_str())),
                    );
                }
                Some((*ret).clone())
            } else {
                // Fail-closed: reject unknown functions!
                diags.push(Diagnostic::err(
                    "E_UNKNOWN_FN",
                    "types",
                    format!("call to unknown function '{}'", callee),
                    *span,
                ));
                None
            }
        }
        Expr::MethodCall { receiver, method, args, span } => {
            // Special-case qualified service calls like `Fs.write(...)` so `Fs` isn't flagged undefined
            let is_service = matches!(receiver.as_ref(), Expr::Var(rv, _) if rv == "Fs" || rv == "std.sys.Fs");
            let rt = if is_service {
                None
            } else {
                infer_expr(receiver, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags)
            };
            for a in args {
                let _ = infer_expr(&a.expr, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags);
            }
            match method.as_str() {
                "push" | "clear" | "write" => Some(TypeExpr::Unit),
                "concat" | "clone" => rt,
                "len" => Some(TypeExpr::I64),
                _ => {
                    if !is_service {
                        diags.push(Diagnostic::err(
                            "E_UNKNOWN_METHOD",
                            "types",
                            format!("unknown method '{}'", method),
                            *span,
                        ));
                    }
                    Some(TypeExpr::Unit)
                }
            }
        }
        Expr::Bin { op, left, right, span } => {
            let lt = infer_expr(left, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags);
            let rt = infer_expr(right, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags);
            match op {
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => Some(TypeExpr::Bool),
                BinOp::And | BinOp::Or => Some(TypeExpr::Bool),
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod
                | BinOp::Shl | BinOp::Shr | BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => {
                    if let (Some(a), Some(b)) = (&lt, &rt) {
                        let a_base = match a { TypeExpr::Secret(x) => x.as_ref(), x => x };
                        let b_base = match b { TypeExpr::Secret(x) => x.as_ref(), x => x };
                        if a_base != b_base {
                            diags.push(Diagnostic::err(
                                "E_NO_IMPLICIT_COERCION",
                                "types",
                                format!("mixed operand types {} and {} (no implicit coercion in Miter)", a.display(), b.display()),
                                *span,
                            ));
                        }
                        if a.is_secret() || b.is_secret() {
                            return Some(TypeExpr::Secret(Box::new(a_base.clone())));
                        }
                    }
                    lt.or(rt)
                }
            }
        }
        Expr::Un { op, expr: inner, .. } => {
            let t = infer_expr(inner, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags);
            match op {
                UnOp::Not => Some(TypeExpr::Bool),
                UnOp::Neg => t,
            }
        }
        Expr::If { cond, then_blk, else_blk, span } => {
            if let Some(ct) = infer_expr(cond, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags) {
                if ct != TypeExpr::Bool {
                    diags.push(Diagnostic::err(
                        "E_COND_NOT_BOOL",
                        "types",
                        format!("if condition must be bool, found {}", ct.display()),
                        *span,
                    ));
                }
            }
            let tt = check_block(then_blk, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags);
            if let Some(eb) = else_blk {
                let _ = check_block(eb, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags);
            }
            tt
        }
        Expr::While { cond, body, span, .. } => {
            if let Some(ct) = infer_expr(cond, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags) {
                if ct != TypeExpr::Bool {
                    diags.push(Diagnostic::err(
                        "E_COND_NOT_BOOL",
                        "types",
                        format!("while condition must be bool, found {}", ct.display()),
                        *span,
                    ));
                }
            }
            let _ = check_block(body, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags);
            Some(TypeExpr::Unit)
        }
        Expr::Match { scrutinee, arms, .. } => {
            let _ = infer_expr(scrutinee, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags);
            let mut out = None;
            for arm in arms {
                check_pattern(&arm.pattern, const_names, arm.span, diags);
                let mut aenv = env.clone();
                if let Pattern::Variant { binding: Some(b), .. } = &arm.pattern {
                    aenv.insert(b.clone(), TypeExpr::I64);
                }
                let at = infer_expr(&arm.body, caller_tier, fn_ret, &mut aenv, fn_sigs, structs, const_names, diags);
                if out.is_none() {
                    out = at;
                }
            }
            out
        }
        Expr::Try { body, catch_body, .. } => {
            let bt = check_block(body, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags);
            if let Some(cb) = catch_body {
                let _ = check_block(cb, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags);
            }
            bt
        }
        Expr::Block(b, _) => check_block(b, caller_tier, fn_ret, env, fn_sigs, structs, const_names, diags),
    }
}
