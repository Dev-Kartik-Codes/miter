use crate::ast::*;
use crate::lexer::Span;
use crate::types::Diagnostic;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone)]
pub struct OwnershipSummary {
    pub sink_args: HashSet<usize>,
    pub param_modes: Vec<ParamMode>,
}

#[derive(Debug, Clone)]
struct BindingState {
    mode: ParamMode,
    is_copy: bool,
    is_local: bool,
    moved: bool,
    origins: HashSet<String>,
    stored_into_sink: bool,
}

pub fn check_ownership(prog: &Program) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    let mut summaries: HashMap<String, OwnershipSummary> = HashMap::new();

    for f in &prog.funcs {
        let sink_args = infer_sink_params(f);
        let param_modes = f.params.iter().map(|p| p.mode).collect();
        summaries.insert(f.name.clone(), OwnershipSummary { sink_args, param_modes });
    }

    for f in &prog.funcs {
        let mut state: HashMap<String, BindingState> = HashMap::new();
        for p in &f.params {
            state.insert(
                p.name.clone(),
                BindingState {
                    mode: p.mode,
                    is_copy: p.ty.is_copy(),
                    is_local: false,
                    moved: false,
                    origins: HashSet::new(),
                    stored_into_sink: false,
                },
            );
        }
        let mut active_loans: HashMap<String, Vec<String>> = HashMap::new();
        check_block_own(&f.body, &f.name, &summaries, &mut state, &mut active_loans, false, &mut HashSet::new(), &mut diags);
    }

    diags
}

fn infer_sink_params(f: &FnDecl) -> HashSet<usize> {
    let mut sinks = HashSet::new();
    let mut_params: HashSet<&str> = f
        .params
        .iter()
        .filter(|p| p.mode == ParamMode::Mut)
        .map(|p| p.name.as_str())
        .collect();
    let param_index: HashMap<&str, usize> = f
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| (p.name.as_str(), i))
        .collect();

    fn walk(
        blk: &Block,
        mut_params: &HashSet<&str>,
        param_index: &HashMap<&str, usize>,
        sinks: &mut HashSet<usize>,
    ) {
        for s in &blk.stmts {
            match s {
                Stmt::Expr { expr, .. } | Stmt::Let { value: expr, .. } | Stmt::Assign { value: expr, .. } => {
                    walk_expr(expr, mut_params, param_index, sinks);
                }
                Stmt::Provide { body, .. } => walk(body, mut_params, param_index, sinks),
                _ => {}
            }
        }
        if let Some(t) = &blk.tail {
            walk_expr(t, mut_params, param_index, sinks);
        }
    }

    fn walk_expr(
        e: &Expr,
        mut_params: &HashSet<&str>,
        param_index: &HashMap<&str, usize>,
        sinks: &mut HashSet<usize>,
    ) {
        match e {
            Expr::MethodCall { receiver, method, args, .. }
                if method == "push" || method == "insert" =>
            {
                if let Expr::Var(rv, _) = receiver.as_ref() {
                    if mut_params.contains(rv.as_str()) {
                        for a in args {
                            let inner = match &a.expr {
                                Expr::Move(m, _) => m.as_ref(),
                                other => other,
                            };
                            if let Expr::Var(vn, _) = inner {
                                if let Some(&idx) = param_index.get(vn.as_str()) {
                                    sinks.insert(idx);
                                }
                            }
                        }
                    }
                }
            }
            Expr::If { then_blk, else_blk, .. } => {
                walk(then_blk, mut_params, param_index, sinks);
                if let Some(eb) = else_blk {
                    walk(eb, mut_params, param_index, sinks);
                }
            }
            Expr::While { body, .. } | Expr::Block(body, _) => {
                walk(body, mut_params, param_index, sinks);
            }
            _ => {}
        }
    }

    walk(&f.body, &mut_params, &param_index, &mut sinks);
    sinks
}

#[allow(clippy::too_many_arguments)]
fn check_block_own(
    blk: &Block,
    fn_name: &str,
    summaries: &HashMap<String, OwnershipSummary>,
    state: &mut HashMap<String, BindingState>,
    active_loans: &mut HashMap<String, Vec<String>>,
    in_loop: bool,
    outer_bindings: &mut HashSet<String>,
    diags: &mut Vec<Diagnostic>,
) {
    for (idx, stmt) in blk.stmts.iter().enumerate() {
        let used_later = collect_used_vars_after(&blk.stmts[idx + 1..], blk.tail.as_deref());
        for holders in active_loans.values_mut() {
            holders.retain(|h| used_later.contains(h));
        }
        active_loans.retain(|_, v| !v.is_empty());

        match stmt {
            Stmt::Let { name, value, span, .. } => {
                let mut origins = check_expr_own(value, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
                let is_copy = is_obviously_copy(value, state);

                // P0 fix (`exp11`): `let b = a` on a non-Copy owned value MOVES `a` to `b`!
                if let Expr::Var(src_name, _) = value {
                    if let Some(src_st) = state.get_mut(src_name) {
                        if !src_st.is_copy {
                            if src_st.mode == ParamMode::Read || src_st.mode == ParamMode::View {
                                // Borrowing alias inherits origin
                                origins.insert(src_name.clone());
                            } else if !src_st.moved {
                                if in_loop && outer_bindings.contains(src_name) {
                                    diags.push(Diagnostic::err(
                                        "E_DOUBLE_MOVE_IN_LOOP",
                                        "ownership",
                                        format!("cannot move outer variable '{}' inside loop", src_name),
                                        *span,
                                    ));
                                }
                                src_st.moved = true;
                            }
                        }
                    }
                }

                if !origins.is_empty() {
                    for orig in &origins {
                        active_loans.entry(orig.clone()).or_default().push(name.clone());
                    }
                }
                state.insert(
                    name.clone(),
                    BindingState {
                        mode: ParamMode::Move,
                        is_copy,
                        is_local: true,
                        moved: false,
                        origins,
                        stored_into_sink: false,
                    },
                );
            }
            Stmt::Assign { target, value, span } => {
                let _ = check_expr_own(value, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
                match target {
                    AssignTarget::Var(v) => {
                        if let Some(holders) = active_loans.get(v) {
                            diags.push(
                                Diagnostic::err(
                                    "E_LIVE_VIEW_REASSIGN",
                                    "ownership",
                                    format!(
                                        "cannot reassign '{}' while view holder(s) {:?} still borrow from it (closes Blood split_then_reassign hole)",
                                        v, holders
                                    ),
                                    *span,
                                )
                                .with_hint(format!("Clone the slice/parts with `.to_owned()` before reassigning '{}'.", v)),
                            );
                        }
                        if let Some(st) = state.get_mut(v) {
                            if st.mode == ParamMode::Read || st.mode == ParamMode::View {
                                diags.push(Diagnostic::err(
                                    "E_MUTATE_READ_PARAM",
                                    "ownership",
                                    format!("cannot reassign immutable/view binding '{}'", v),
                                    *span,
                                ));
                            } else {
                                st.moved = false;
                                st.stored_into_sink = false;
                            }
                        }
                    }
                    AssignTarget::Field(v, _) => {
                        if let Some(st) = state.get(v) {
                            if st.moved {
                                diags.push(Diagnostic::err(
                                    "E_USE_AFTER_MOVE",
                                    "ownership",
                                    format!("cannot write field of moved value '{}'", v),
                                    *span,
                                ));
                            }
                            if st.mode == ParamMode::Read || st.mode == ParamMode::View {
                                diags.push(Diagnostic::err(
                                    "E_MUTATE_READ_PARAM",
                                    "ownership",
                                    format!("cannot mutate field on read-only parameter '{}'", v),
                                    *span,
                                ));
                            }
                        }
                    }
                    AssignTarget::Index(v, idx_e) => {
                        let _ = check_expr_own(idx_e, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
                        if let Some(holders) = active_loans.get(v) {
                            diags.push(Diagnostic::err(
                                "E_LIVE_VIEW_MUTATE",
                                "ownership",
                                format!("cannot write element of '{}' while view(s) {:?} are live", v, holders),
                                *span,
                            ));
                        }
                    }
                }
            }
            Stmt::Return { value: Some(v), span } => {
                let origins = check_expr_own(v, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
                check_view_escape(&origins, state, *span, diags);
            }
            Stmt::Return { value: None, .. } | Stmt::Fail { .. } => {}
            Stmt::Provide { body, .. } => {
                check_block_own(body, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
            }
            Stmt::Expr { expr, .. } => {
                let _ = check_expr_own(expr, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
            }
        }
    }
    if let Some(tail) = &blk.tail {
        let origins = check_expr_own(tail, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
        // Tail expression is returned from function when at top level (if not inside loop/inner)
        if !in_loop {
            check_view_escape(&origins, state, tail.span(), diags);
        }
    }
}

/// P0 fix (`exp5`): forbid returning a view that borrows from a local variable!
fn check_view_escape(
    origins: &HashSet<String>,
    state: &HashMap<String, BindingState>,
    span: Span,
    diags: &mut Vec<Diagnostic>,
) {
    for orig in origins {
        if let Some(st) = state.get(orig) {
            if st.is_local {
                diags.push(
                    Diagnostic::err(
                        "E_VIEW_ESCAPE",
                        "ownership",
                        format!("cannot return view borrowing from local variable '{}' (dangling pointer!)", orig),
                        span,
                    )
                    .with_hint(format!("Return an owned value instead (move {} or .clone()).", orig)),
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_expr_own(
    expr: &Expr,
    fn_name: &str,
    summaries: &HashMap<String, OwnershipSummary>,
    state: &mut HashMap<String, BindingState>,
    active_loans: &mut HashMap<String, Vec<String>>,
    in_loop: bool,
    outer_bindings: &mut HashSet<String>,
    diags: &mut Vec<Diagnostic>,
) -> HashSet<String> {
    match expr {
        Expr::Var(name, span) => {
            if let Some(st) = state.get(name) {
                if st.moved {
                    diags.push(Diagnostic::err(
                        "E_USE_AFTER_MOVE",
                        "ownership",
                        format!("use of '{}' after ownership moved/stored into a sink", name),
                        *span,
                    ));
                }
                if !st.origins.is_empty() {
                    return st.origins.clone();
                }
            }
            HashSet::new()
        }
        Expr::Move(inner, span) => {
            if let Expr::Var(name, _) = inner.as_ref() {
                if let Some(st) = state.get_mut(name) {
                    if st.mode == ParamMode::Read || st.mode == ParamMode::View {
                        diags.push(Diagnostic::err(
                            "E_MOVE_FROM_BORROW",
                            "ownership",
                            format!("cannot move ownership out of borrowed parameter '{}'", name),
                            *span,
                        ));
                    } else if st.moved {
                        diags.push(Diagnostic::err(
                            "E_USE_AFTER_MOVE",
                            "ownership",
                            format!("value '{}' has already been moved", name),
                            *span,
                        ));
                    } else if !st.is_copy {
                        if in_loop && outer_bindings.contains(name) {
                            diags.push(Diagnostic::err(
                                "E_DOUBLE_MOVE_IN_LOOP",
                                "ownership",
                                format!("cannot move outer variable '{}' inside a loop (would double-move!)", name),
                                *span,
                            ));
                        }
                        st.moved = true;
                    }
                }
            }
            HashSet::new()
        }
        Expr::View(inner, _) => {
            let mut origins = HashSet::new();
            if let Expr::Var(name, _) = inner.as_ref() {
                origins.insert(name.clone());
            }
            origins
        }
        Expr::Index { obj, idx, .. } => {
            let _ = check_expr_own(idx, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
            let mut origins = check_expr_own(obj, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
            if let Expr::Var(name, _) = obj.as_ref() {
                origins.insert(name.clone());
            }
            origins
        }
        Expr::MethodCall { receiver, method, args, span } => {
            if let Expr::Var(rv, _) = receiver.as_ref() {
                let mutates = method == "push" || method == "clear" || method == "insert";
                if mutates {
                    if let Some(st) = state.get(rv) {
                        if st.moved {
                            diags.push(Diagnostic::err(
                                "E_USE_AFTER_MOVE",
                                "ownership",
                                format!("cannot call mutating '{}' on '{}' after ownership was moved", method, rv),
                                *span,
                            ));
                        }
                        if st.mode == ParamMode::Read || st.mode == ParamMode::View {
                            diags.push(Diagnostic::err(
                                "E_MUTATE_READ_PARAM",
                                "ownership",
                                format!("cannot call mutating method '{}' on borrowed binding '{}'", method, rv),
                                *span,
                            ));
                        }
                    }
                    if let Some(holders) = active_loans.get(rv) {
                        diags.push(Diagnostic::err(
                            "E_LIVE_VIEW_MUTATE",
                            "ownership",
                            format!("cannot mutate '{}' via '{}' while view(s) {:?} are live", rv, method, holders),
                            *span,
                        ));
                    }
                }
            }
            if method == "push" || method == "insert" {
                for a in args {
                    consume_into_sink(&a.expr, method, fn_name, state, in_loop, outer_bindings, diags, *span);
                }
            } else {
                for a in args {
                    let _ = check_expr_own(&a.expr, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
                }
            }
            HashSet::new()
        }
        Expr::Call { callee, args, span } => {
            // P0 fix (`exp4`): forbid passing the same variable twice when any arg is `mut`!
            let param_modes = summaries.get(callee).map(|s| &s.param_modes);
            let mut seen_all: HashSet<String> = HashSet::new();
            let mut seen_mut: HashSet<String> = HashSet::new();
            for (idx, a) in args.iter().enumerate() {
                let inner = match &a.expr {
                    Expr::Move(m, _) | Expr::View(m, _) => m.as_ref(),
                    other => other,
                };
                let is_mut = a.mode == Some(ParamMode::Mut)
                    || param_modes.and_then(|pm| pm.get(idx)).copied() == Some(ParamMode::Mut);
                if let Expr::Var(v, _) = inner {
                    if is_mut {
                        if seen_all.contains(v) {
                            diags.push(Diagnostic::err(
                                "E_CALL_ALIAS_MUT",
                                "ownership",
                                format!("aliased mutable argument '{}' passed more than once to '{}'", v, callee),
                                *span,
                            ));
                        }
                        seen_mut.insert(v.clone());
                    } else if seen_mut.contains(v) {
                        diags.push(Diagnostic::err(
                            "E_CALL_ALIAS_MUT",
                            "ownership",
                            format!("argument '{}' aliased with `mut` argument in call to '{}'", v, callee),
                            *span,
                        ));
                    }
                    seen_all.insert(v.clone());
                }
            }

            if callee == "split" || callee == "std.text.split" {
                let mut origins = HashSet::new();
                if let Some(first) = args.first() {
                    if let Expr::Var(base, _) = &first.expr {
                        origins.insert(base.clone());
                    }
                    let _ = check_expr_own(&first.expr, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
                }
                return origins;
            }

            let sink_set = summaries.get(callee).map(|s| &s.sink_args);
            for (idx, a) in args.iter().enumerate() {
                if sink_set.map(|s| s.contains(&idx)).unwrap_or(false) {
                    consume_into_sink(&a.expr, callee, fn_name, state, in_loop, outer_bindings, diags, *span);
                } else {
                    let _ = check_expr_own(&a.expr, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
                }
            }
            HashSet::new()
        }
        Expr::Bin { left, right, .. } => {
            let _ = check_expr_own(left, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
            let _ = check_expr_own(right, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
            HashSet::new()
        }
        Expr::Un { expr: e, .. } | Expr::Len { obj: e, .. } | Expr::Field { obj: e, .. } => {
            check_expr_own(e, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags)
        }
        Expr::ArrayLit(elems, _) => {
            for e in elems {
                let _ = check_expr_own(e, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
            }
            HashSet::new()
        }
        Expr::If { cond, then_blk, else_blk, .. } => {
            let _ = check_expr_own(cond, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
            let mut s1 = state.clone();
            let mut l1 = active_loans.clone();
            check_block_own(then_blk, fn_name, summaries, &mut s1, &mut l1, in_loop, outer_bindings, diags);
            let mut s2 = state.clone();
            let mut l2 = active_loans.clone();
            if let Some(eb) = else_blk {
                check_block_own(eb, fn_name, summaries, &mut s2, &mut l2, in_loop, outer_bindings, diags);
            }
            for (k, v) in state.iter_mut() {
                if s1.get(k).map(|x| x.moved).unwrap_or(false)
                    || s2.get(k).map(|x| x.moved).unwrap_or(false)
                {
                    v.moved = true;
                }
            }
            HashSet::new()
        }
        Expr::While { cond, body, .. } => {
            let _ = check_expr_own(cond, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
            // P0 fix (`exp6`): snapshot outer bindings before entering loop body!
            let mut loop_outers = outer_bindings.clone();
            for k in state.keys() {
                loop_outers.insert(k.clone());
            }
            check_block_own(body, fn_name, summaries, state, active_loans, true, &mut loop_outers, diags);
            HashSet::new()
        }
        Expr::ForRange { var, start, end, body, .. } => {
            let _ = check_expr_own(start, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
            let _ = check_expr_own(end, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
            let mut loop_outers = outer_bindings.clone();
            for k in state.keys() {
                loop_outers.insert(k.clone());
            }
            state.insert(var.clone(), BindingState {
                mode: ParamMode::Read,
                is_copy: true,
                is_local: true,
                moved: false,
                origins: HashSet::new(),
                stored_into_sink: false,
            });
            check_block_own(body, fn_name, summaries, state, active_loans, true, &mut loop_outers, diags);
            state.remove(var);
            HashSet::new()
        }
        Expr::StructLit { fields, .. } => {
            for (_, fe) in fields {
                let _ = check_expr_own(fe, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
            }
            HashSet::new()
        }
        Expr::EnumVariant { payload, .. } => {
            if let Some(p) = payload {
                let _ = check_expr_own(p, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
            }
            HashSet::new()
        }
        Expr::SliceRange { obj, start, end, .. } => {
            let _ = check_expr_own(start, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
            let _ = check_expr_own(end, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
            let mut origins = check_expr_own(obj, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
            if let Expr::Var(name, _) = obj.as_ref() {
                origins.insert(name.clone());
            }
            origins
        }
        Expr::Match { scrutinee, arms, .. } => {
            let _ = check_expr_own(scrutinee, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
            for arm in arms {
                let mut s = state.clone();
                let mut l = active_loans.clone();
                let _ = check_expr_own(&arm.body, fn_name, summaries, &mut s, &mut l, in_loop, outer_bindings, diags);
            }
            HashSet::new()
        }
        Expr::Try { body, catch_body, .. } => {
            check_block_own(body, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
            if let Some(cb) = catch_body {
                check_block_own(cb, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
            }
            HashSet::new()
        }
        Expr::Block(b, _) => {
            check_block_own(b, fn_name, summaries, state, active_loans, in_loop, outer_bindings, diags);
            HashSet::new()
        }
        Expr::Int(_, _) | Expr::Float(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => HashSet::new(),
    }
}

#[allow(clippy::too_many_arguments)]
fn consume_into_sink(
    arg: &Expr,
    sink_name: &str,
    fn_name: &str,
    state: &mut HashMap<String, BindingState>,
    in_loop: bool,
    outer_bindings: &HashSet<String>,
    diags: &mut Vec<Diagnostic>,
    span: Span,
) {
    let target = match arg {
        Expr::Move(inner, _) => inner.as_ref(),
        other => other,
    };
    if let Expr::Var(vn, _) = target {
        if let Some(st) = state.get_mut(vn) {
            if st.is_copy {
                return;
            }
            if st.mode == ParamMode::Read || st.mode == ParamMode::View || st.mode == ParamMode::Mut {
                diags.push(
                    Diagnostic::err(
                        "E_STORE_BORROWED_IN_SINK",
                        "ownership",
                        format!(
                            "cannot store borrowed parameter '{}' into sink '{}' in '{}'",
                            vn, sink_name, fn_name
                        ),
                        span,
                    )
                    .with_hint(format!("Change parameter '{}' to `move {}` or pass `{}.clone()`.", vn, vn, vn)),
                );
            } else if st.moved {
                diags.push(Diagnostic::err(
                    "E_USE_AFTER_MOVE",
                    "ownership",
                    format!("cannot store '{}' into '{}' — already moved/stored", vn, sink_name),
                    span,
                ));
            } else {
                if in_loop && outer_bindings.contains(vn) {
                    diags.push(Diagnostic::err(
                        "E_DOUBLE_MOVE_IN_LOOP",
                        "ownership",
                        format!("cannot move outer non-Copy variable '{}' into sink '{}' inside a loop", vn, sink_name),
                        span,
                    ));
                }
                st.moved = true;
                st.stored_into_sink = true;
            }
        }
    }
}

fn is_obviously_copy(expr: &Expr, state: &HashMap<String, BindingState>) -> bool {
    match expr {
        Expr::Int(_, _) | Expr::Float(_, _) | Expr::Bool(_, _) | Expr::Len { .. } | Expr::Bin { .. } | Expr::Un { .. } => true,
        Expr::Var(n, _) => state.get(n).map(|s| s.is_copy).unwrap_or(false),
        Expr::Index { .. } => false,
        _ => false,
    }
}

fn collect_used_vars_after(stmts: &[Stmt], tail: Option<&Expr>) -> HashSet<String> {
    let mut used = HashSet::new();
    for s in stmts {
        match s {
            Stmt::Let { value, .. } | Stmt::Assign { value, .. } => collect_expr_vars(value, &mut used),
            Stmt::Return { value: Some(v), .. } => collect_expr_vars(v, &mut used),
            Stmt::Provide { body, .. } => {
                used.extend(collect_used_vars_after(&body.stmts, body.tail.as_deref()));
            }
            Stmt::Expr { expr, .. } => collect_expr_vars(expr, &mut used),
            _ => {}
        }
        if let Stmt::Assign { target: AssignTarget::Index(v, idx), .. } = s {
            used.insert(v.clone());
            collect_expr_vars(idx, &mut used);
        }
    }
    if let Some(t) = tail {
        collect_expr_vars(t, &mut used);
    }
    used
}

fn collect_expr_vars(e: &Expr, out: &mut HashSet<String>) {
    match e {
        Expr::Var(v, _) => { out.insert(v.clone()); }
        Expr::Move(x, _) | Expr::View(x, _) | Expr::Un { expr: x, .. } | Expr::Len { obj: x, .. } | Expr::Field { obj: x, .. } => {
            collect_expr_vars(x, out);
        }
        Expr::Index { obj, idx, .. } => {
            collect_expr_vars(obj, out);
            collect_expr_vars(idx, out);
        }
        Expr::SliceRange { obj, start, end, .. } => {
            collect_expr_vars(obj, out);
            collect_expr_vars(start, out);
            collect_expr_vars(end, out);
        }
        Expr::StructLit { fields, .. } => {
            for (_, fe) in fields { collect_expr_vars(fe, out); }
        }
        Expr::EnumVariant { payload, .. } => {
            if let Some(p) = payload { collect_expr_vars(p, out); }
        }
        Expr::Bin { left, right, .. } => {
            collect_expr_vars(left, out);
            collect_expr_vars(right, out);
        }
        Expr::ArrayLit(es, _) => {
            for x in es { collect_expr_vars(x, out); }
        }
        Expr::Call { args, .. } => {
            for a in args { collect_expr_vars(&a.expr, out); }
        }
        Expr::MethodCall { receiver, args, .. } => {
            collect_expr_vars(receiver, out);
            for a in args { collect_expr_vars(&a.expr, out); }
        }
        Expr::If { cond, then_blk, else_blk, .. } => {
            collect_expr_vars(cond, out);
            out.extend(collect_used_vars_after(&then_blk.stmts, then_blk.tail.as_deref()));
            if let Some(eb) = else_blk {
                out.extend(collect_used_vars_after(&eb.stmts, eb.tail.as_deref()));
            }
        }
        Expr::While { cond, body, .. } => {
            collect_expr_vars(cond, out);
            out.extend(collect_used_vars_after(&body.stmts, body.tail.as_deref()));
        }
        Expr::ForRange { start, end, body, .. } => {
            collect_expr_vars(start, out);
            collect_expr_vars(end, out);
            out.extend(collect_used_vars_after(&body.stmts, body.tail.as_deref()));
        }
        Expr::Match { scrutinee, arms, .. } => {
            collect_expr_vars(scrutinee, out);
            for a in arms { collect_expr_vars(&a.body, out); }
        }
        Expr::Try { body, catch_body, .. } => {
            out.extend(collect_used_vars_after(&body.stmts, body.tail.as_deref()));
            if let Some(cb) = catch_body {
                out.extend(collect_used_vars_after(&cb.stmts, cb.tail.as_deref()));
            }
        }
        Expr::Block(b, _) => {
            out.extend(collect_used_vars_after(&b.stmts, b.tail.as_deref()));
        }
        Expr::Int(_, _) | Expr::Float(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => {}
    }
}
