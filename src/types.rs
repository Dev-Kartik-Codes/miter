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
    for ex in &prog.externs {
        // Extern C FFI is always treated as untrusted `safe` tier!
        fn_sigs.insert(ex.name.as_str(), (&ex.params, &ex.ret, VerifyTier::Safe));
    }
    let mut structs: HashMap<&str, HashMap<&str, &TypeExpr>> = HashMap::new();
    for s in &prog.structs {
        let mut fm = HashMap::new();
        for fld in &s.fields {
            fm.insert(fld.name.as_str(), &fld.ty);
        }
        structs.insert(s.name.as_str(), fm);
    }
    let mut enums: HashMap<&str, &[(String, Option<TypeExpr>)]> = HashMap::new();
    for e in &prog.enums {
        enums.insert(e.name.as_str(), &e.variants);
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
            let t = infer_expr(req, f.tier, &f.ret, &mut env, &fn_sigs, &structs, &enums, &const_names, &mut diags);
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
            let t = infer_expr(ens, f.tier, &f.ret, &mut ens_env, &fn_sigs, &structs, &enums, &const_names, &mut diags);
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

        let body_ty = check_block(&f.body, f.tier, &f.ret, &mut env, &fn_sigs, &structs, &enums, &const_names, &mut diags);
        if f.ret != TypeExpr::Unit && !f.is_test && !f.is_property {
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
    enums: &HashMap<&str, &[(String, Option<TypeExpr>)]>,
    const_names: &HashSet<&str>,
    diags: &mut Vec<Diagnostic>,
) -> Option<TypeExpr> {
    let mut local_env = env.clone();
    let mut diverges = false;
    for stmt in &blk.stmts {
        match stmt {
            Stmt::Let { name, ty, value, span, .. } => {
                let vt = infer_expr(value, caller_tier, fn_ret, &mut local_env, fn_sigs, structs, enums, const_names, diags);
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
                let vt = infer_expr(value, caller_tier, fn_ret, &mut local_env, fn_sigs, structs, enums, const_names, diags);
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
                        let _ = infer_expr(idx, caller_tier, fn_ret, &mut local_env, fn_sigs, structs, enums, const_names, diags);
                        if !local_env.contains_key(arr) {
                            diags.push(Diagnostic::err(
                                "E_UNDEFINED_VAR",
                                "types",
                                format!("indexed assignment to undefined variable '{}'", arr),
                                *span,
                            ));
                        }
                    }
                    AssignTarget::Field(obj, field) => {
                        match local_env.get(obj).cloned() {
                            None => {
                                diags.push(Diagnostic::err(
                                    "E_UNDEFINED_VAR",
                                    "types",
                                    format!("field assignment on undefined variable '{}'", obj),
                                    *span,
                                ));
                            }
                            Some(TypeExpr::Named(sn)) => {
                                if let Some(fm) = structs.get(sn.as_str()) {
                                    match fm.get(field.as_str()) {
                                        None => diags.push(Diagnostic::err(
                                            "E_UNKNOWN_FIELD",
                                            "types",
                                            format!("struct '{}' has no field '{}'", sn, field),
                                            *span,
                                        )),
                                        Some(ft) => {
                                            if let Some(actual) = &vt {
                                                if !types_compatible(ft, actual) {
                                                    diags.push(Diagnostic::err(
                                                        "E_ASSIGN_TYPE_MISMATCH",
                                                        "types",
                                                        format!("cannot assign {} to field '{}.{}' of type {}", actual.display(), sn, field, ft.display()),
                                                        *span,
                                                    ));
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            Stmt::Return { value, span } => {
                if let Some(v) = value {
                    if let Some(rt) = infer_expr(v, caller_tier, fn_ret, &mut local_env, fn_sigs, structs, enums, const_names, diags) {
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
                let _ = check_block(body, caller_tier, fn_ret, &mut local_env, fn_sigs, structs, enums, const_names, diags);
            }
            Stmt::Expr { expr, .. } => {
                let _ = infer_expr(expr, caller_tier, fn_ret, &mut local_env, fn_sigs, structs, enums, const_names, diags);
            }
        }
    }
    if let Some(tail) = &blk.tail {
        infer_expr(tail, caller_tier, fn_ret, &mut local_env, fn_sigs, structs, enums, const_names, diags)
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
    enums: &HashMap<&str, &[(String, Option<TypeExpr>)]>,
    const_names: &HashSet<&str>,
    diags: &mut Vec<Diagnostic>,
) -> Option<TypeExpr> {
    match expr {
        Expr::Int(_, _) => Some(TypeExpr::I64),
        Expr::Float(_, _) => Some(TypeExpr::F64),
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
            infer_expr(inner, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags)
        }
        Expr::ArrayLit(elems, _) => {
            let et = elems
                .first()
                .and_then(|e| infer_expr(e, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags))
                .unwrap_or(TypeExpr::I64);
            for e in elems.iter().skip(1) {
                let _ = infer_expr(e, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags);
            }
            Some(TypeExpr::Vec(Box::new(et)))
        }
        Expr::StructLit { name, fields, span } => {
            let Some(fm) = structs.get(name.as_str()) else {
                diags.push(Diagnostic::err(
                    "E_UNKNOWN_STRUCT",
                    "types",
                    format!("unknown struct '{}'", name),
                    *span,
                ));
                return None;
            };
            let mut seen = HashSet::new();
            for (fname, fexpr) in fields {
                let ft = infer_expr(fexpr, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags);
                if !seen.insert(fname.as_str()) {
                    diags.push(Diagnostic::err(
                        "E_DUPLICATE_FIELD",
                        "types",
                        format!("duplicate field '{}' in struct literal '{}'", fname, name),
                        *span,
                    ));
                }
                match fm.get(fname.as_str()) {
                    None => diags.push(Diagnostic::err(
                        "E_UNKNOWN_FIELD",
                        "types",
                        format!("struct '{}' has no field '{}'", name, fname),
                        *span,
                    )),
                    Some(expected) => {
                        if let Some(actual) = ft {
                            if !types_compatible(expected, &actual) {
                                diags.push(Diagnostic::err(
                                    "E_TYPE_MISMATCH",
                                    "types",
                                    format!("field '{}.{}' expects {}, got {}", name, fname, expected.display(), actual.display()),
                                    fexpr.span(),
                                ));
                            }
                        }
                    }
                }
            }
            for req in fm.keys() {
                if !seen.contains(req) {
                    diags.push(Diagnostic::err(
                        "E_MISSING_FIELD",
                        "types",
                        format!("missing field '{}' in struct literal '{}'", req, name),
                        *span,
                    ));
                }
            }
            Some(TypeExpr::Named(name.clone()))
        }
        Expr::EnumVariant { enum_name, variant, payload, span } => {
            let pty = payload
                .as_ref()
                .and_then(|p| infer_expr(p, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags));
            let Some(ename) = enum_name else {
                diags.push(Diagnostic::err(
                    "E_AMBIGUOUS_VARIANT",
                    "types",
                    format!("qualify enum variant as EnumName::{}", variant),
                    *span,
                ));
                return None;
            };
            let Some(vars) = enums.get(ename.as_str()) else {
                diags.push(Diagnostic::err(
                    "E_UNKNOWN_ENUM",
                    "types",
                    format!("unknown enum '{}'", ename),
                    *span,
                ));
                return None;
            };
            match vars.iter().find(|(vn, _)| vn == variant) {
                None => {
                    diags.push(Diagnostic::err(
                        "E_UNKNOWN_VARIANT",
                        "types",
                        format!("enum '{}' has no variant '{}'", ename, variant),
                        *span,
                    ));
                    None
                }
                Some((_, expected_p)) => {
                    match (expected_p, &pty) {
                        (Some(exp), Some(act)) if !types_compatible(exp, act) => {
                            diags.push(Diagnostic::err(
                                "E_TYPE_MISMATCH",
                                "types",
                                format!("variant '{}::{}' expects payload {}, got {}", ename, variant, exp.display(), act.display()),
                                *span,
                            ));
                        }
                        (Some(_), None) if payload.is_none() => {
                            diags.push(Diagnostic::err(
                                "E_ARITY_MISMATCH",
                                "types",
                                format!("variant '{}::{}' requires a payload", ename, variant),
                                *span,
                            ));
                        }
                        (None, _) if payload.is_some() => {
                            diags.push(Diagnostic::err(
                                "E_ARITY_MISMATCH",
                                "types",
                                format!("unit variant '{}::{}' does not accept a payload", ename, variant),
                                *span,
                            ));
                        }
                        _ => {}
                    }
                    Some(TypeExpr::Named(ename.clone()))
                }
            }
        }
        Expr::Field { obj, field, span } => {
            if let Some(TypeExpr::Named(sn)) = infer_expr(obj, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags) {
                if let Some(fm) = structs.get(sn.as_str()) {
                    if let Some(t) = fm.get(field.as_str()) {
                        return Some((*t).clone());
                    }
                    diags.push(Diagnostic::err(
                        "E_UNKNOWN_FIELD",
                        "types",
                        format!("struct '{}' has no field '{}'", sn, field),
                        *span,
                    ));
                }
                None
            } else {
                None
            }
        }
        Expr::Index { obj, idx, .. } => {
            let _ = infer_expr(idx, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags);
            match infer_expr(obj, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags) {
                Some(TypeExpr::Vec(t)) | Some(TypeExpr::Slice(t)) => Some(*t),
                _ => None,
            }
        }
        Expr::SliceRange { obj, start, end, span } => {
            let st = infer_expr(start, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags);
            let et = infer_expr(end, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags);
            if let Some(t) = st {
                if t != TypeExpr::I64 {
                    diags.push(Diagnostic::err("E_TYPE_MISMATCH", "types", format!("slice start must be i64, got {}", t.display()), *span));
                }
            }
            if let Some(t) = et {
                if t != TypeExpr::I64 {
                    diags.push(Diagnostic::err("E_TYPE_MISMATCH", "types", format!("slice end must be i64, got {}", t.display()), *span));
                }
            }
            match infer_expr(obj, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags) {
                Some(TypeExpr::Vec(t)) | Some(TypeExpr::Slice(t)) => Some(TypeExpr::Slice(t)),
                _ => {
                    diags.push(Diagnostic::err("E_TYPE_MISMATCH", "types", "cannot slice non-slice/non-Vec value", *span));
                    None
                }
            }
        }
        Expr::Len { obj, .. } => {
            let _ = infer_expr(obj, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags);
            Some(TypeExpr::I64)
        }
        Expr::Call { callee, args, span } => {
            let mut arg_tys = Vec::new();
            for a in args {
                arg_tys.push(infer_expr(&a.expr, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags));
            }
            match callee.as_str() {
                "split" | "std.text.split" => return Some(TypeExpr::Vec(Box::new(TypeExpr::Str))),
                "println" | "Fs.write" | "std.sys.Fs.write" | "assert" => {
                    if callee == "assert" {
                        if let Some(Some(t)) = arg_tys.first() {
                            if *t != TypeExpr::Bool {
                                diags.push(Diagnostic::err("E_TYPE_MISMATCH", "types", format!("assert() expects bool, got {}", t.display()), *span));
                            }
                        }
                    }
                    return Some(TypeExpr::Unit);
                }
                "Fs.read_u64" | "std.sys.Fs.read_u64" => return Some(TypeExpr::I64),
                "brand_push" | "brand_id" | "brand_get" => return Some(TypeExpr::I64),
                "sqrt" | "fabs" | "sin" | "cos" | "floor" => return Some(TypeExpr::F64),
                "vec_new" => return Some(TypeExpr::Vec(Box::new(TypeExpr::I64))),
                "vec_new_f64" => return Some(TypeExpr::Vec(Box::new(TypeExpr::F64))),
                "vec_push" | "vec_push_f64" | "vec_free" | "vec_free_f64" => return Some(TypeExpr::Unit),
                "vec_pop" => return Some(TypeExpr::I64),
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
                } else {
                    for (idx, (p, at)) in params.iter().zip(arg_tys.iter()).enumerate() {
                        if let Some(actual) = at {
                            if !types_compatible(&p.ty, actual) {
                                diags.push(Diagnostic::err(
                                    "E_ARG_TYPE_MISMATCH",
                                    "types",
                                    format!("argument {} of '{}' expects {}, got {}", idx + 1, callee, p.ty.display(), actual.display()),
                                    args[idx].expr.span(),
                                ));
                            }
                        }
                    }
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
                infer_expr(receiver, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags)
            };
            for a in args {
                let _ = infer_expr(&a.expr, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags);
            }
            match method.as_str() {
                "push" | "clear" | "write" | "free" => Some(TypeExpr::Unit),
                "pop" => match rt {
                    Some(TypeExpr::Vec(inner)) => Some(*inner),
                    _ => Some(TypeExpr::I64),
                },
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
            let lt = infer_expr(left, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags);
            let rt = infer_expr(right, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags);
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
            let t = infer_expr(inner, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags);
            match op {
                UnOp::Not => Some(TypeExpr::Bool),
                UnOp::Neg => t,
            }
        }
        Expr::If { cond, then_blk, else_blk, span } => {
            if let Some(ct) = infer_expr(cond, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags) {
                if ct != TypeExpr::Bool {
                    diags.push(Diagnostic::err(
                        "E_COND_NOT_BOOL",
                        "types",
                        format!("if condition must be bool, found {}", ct.display()),
                        *span,
                    ));
                }
            }
            let tt = check_block(then_blk, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags);
            if let Some(eb) = else_blk {
                let _ = check_block(eb, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags);
            }
            tt
        }
        Expr::While { cond, body, span, .. } => {
            if let Some(ct) = infer_expr(cond, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags) {
                if ct != TypeExpr::Bool {
                    diags.push(Diagnostic::err(
                        "E_COND_NOT_BOOL",
                        "types",
                        format!("while condition must be bool, found {}", ct.display()),
                        *span,
                    ));
                }
            }
            let _ = check_block(body, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags);
            Some(TypeExpr::Unit)
        }
        Expr::ForRange { var, start, end, body, span } => {
            let st = infer_expr(start, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags);
            let et = infer_expr(end, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags);
            if let Some(t) = st {
                if t != TypeExpr::I64 {
                    diags.push(Diagnostic::err("E_TYPE_MISMATCH", "types", format!("for range start must be i64, got {}", t.display()), *span));
                }
            }
            if let Some(t) = et {
                if t != TypeExpr::I64 {
                    diags.push(Diagnostic::err("E_TYPE_MISMATCH", "types", format!("for range end must be i64, got {}", t.display()), *span));
                }
            }
            let mut lenv = env.clone();
            lenv.insert(var.clone(), TypeExpr::I64);
            let _ = check_block(body, caller_tier, fn_ret, &mut lenv, fn_sigs, structs, enums, const_names, diags);
            Some(TypeExpr::Unit)
        }
        Expr::Match { scrutinee, arms, span } => {
            let st = infer_expr(scrutinee, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags);
            let mut has_wildcard = false;
            let mut covered_variants: HashSet<String> = HashSet::new();
            let mut covered_bools: HashSet<bool> = HashSet::new();
            let mut out = None;

            for arm in arms {
                check_pattern(&arm.pattern, const_names, arm.span, diags);
                let mut aenv = env.clone();
                match &arm.pattern {
                    Pattern::Wildcard => has_wildcard = true,
                    Pattern::Ident(id) => {
                        if !const_names.contains(id.as_str()) {
                            has_wildcard = true;
                            if let Some(ref sty) = st {
                                aenv.insert(id.clone(), sty.clone());
                            }
                        }
                    }
                    Pattern::BoolLit(b) => {
                        covered_bools.insert(*b);
                    }
                    Pattern::Variant { enum_name, name, binding } => {
                        covered_variants.insert(name.clone());
                        if let Some(b) = binding {
                            let target_enum = enum_name.as_deref().or_else(|| match &st {
                                Some(TypeExpr::Named(en)) => Some(en.as_str()),
                                _ => None,
                            });
                            let pty = target_enum
                                .and_then(|en| enums.get(en))
                                .and_then(|vs| vs.iter().find(|(vn, _)| vn == name))
                                .and_then(|(_, pt)| pt.clone())
                                .unwrap_or(TypeExpr::I64);
                            aenv.insert(b.clone(), pty);
                        }
                    }
                    Pattern::IntLit(_) => {}
                }
                let at = infer_expr(&arm.body, caller_tier, fn_ret, &mut aenv, fn_sigs, structs, enums, const_names, diags);
                if out.is_none() {
                    out = at;
                }
            }

            // Real exhaustiveness check on Enum & bool matches!
            if !has_wildcard {
                match &st {
                    Some(TypeExpr::Named(en)) => {
                        if let Some(vars) = enums.get(en.as_str()) {
                            let missing: Vec<&str> = vars
                                .iter()
                                .filter(|(vn, _)| !covered_variants.contains(vn))
                                .map(|(vn, _)| vn.as_str())
                                .collect();
                            if !missing.is_empty() {
                                diags.push(Diagnostic::err(
                                    "E_NON_EXHAUSTIVE_MATCH",
                                    "types",
                                    format!("non-exhaustive match on enum '{}'; missing variant(s): {}", en, missing.join(", ")),
                                    *span,
                                ));
                            }
                        }
                    }
                    Some(TypeExpr::Bool) => {
                        if !covered_bools.contains(&true) || !covered_bools.contains(&false) {
                            diags.push(Diagnostic::err(
                                "E_NON_EXHAUSTIVE_MATCH",
                                "types",
                                "non-exhaustive match on bool; cover both true and false or add '_'",
                                *span,
                            ));
                        }
                    }
                    _ => {}
                }
            }
            out
        }
        Expr::Try { body, catch_body, .. } => {
            let bt = check_block(body, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags);
            if let Some(cb) = catch_body {
                let _ = check_block(cb, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags);
            }
            bt
        }
        Expr::Block(b, _) => check_block(b, caller_tier, fn_ret, env, fn_sigs, structs, enums, const_names, diags),
    }
}
