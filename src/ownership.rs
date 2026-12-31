use crate::ast::*;
use crate::lexer::Span;
use crate::types::Diagnostic;
use std::collections::{HashMap, HashSet};

/// Origin-flow summary for a function parameter or return value.
/// Closes Blood's `docs/features/count-holes/store.blood` soundness bugs:
/// - Tracks which parameter indices are stored into a `mut` sink (requires `move` ownership!)
/// - Tracks live view origins across locals (forbids mutating/reassigning a lender while a view is used!)
/// - Tracks moved bindings (forbids use-after-move!)
#[derive(Debug, Clone)]
pub struct OwnershipSummary {
    /// Parameter indices that escape into a mutable container (sink parameter).
    /// Callers MUST pass an owned value (`move` or freshly constructed), never a borrowed local!
    pub sink_args: HashSet<usize>,
}

#[derive(Debug, Clone)]
struct BindingState {
    mode: ParamMode,
    is_copy: bool,
    moved: bool,
    /// Places this binding borrows from (non-empty for views / slices of another variable).
    origins: HashSet<String>,
    /// True if ownership of this non-Copy value was moved into a container.
    stored_into_sink: bool,
}

pub fn check_ownership(prog: &Program) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    let mut summaries: HashMap<String, OwnershipSummary> = HashMap::new();

    // Pass 1: Infer interprocedural sink summaries (fixed-point 1 pass for direct functions)
    for f in &prog.funcs {
        let sink_args = infer_sink_params(f);
        summaries.insert(f.name.clone(), OwnershipSummary { sink_args });
    }

    // Pass 2: Check every function body with strict origin-flow ownership rules
    for f in &prog.funcs {
        let mut state: HashMap<String, BindingState> = HashMap::new();
        for p in &f.params {
            state.insert(
                p.name.clone(),
                BindingState {
                    mode: p.mode,
                    is_copy: p.ty.is_copy(),
                    moved: false,
                    origins: HashSet::new(),
                    stored_into_sink: false,
                },
            );
        }
        // Track last-use of view holders (simplified lexical + forward invalidation)
        let mut active_loans: HashMap<String, Vec<String>> = HashMap::new(); // lender -> [view_holders]
        check_block_own(&f.body, &f.name, &summaries, &mut state, &mut active_loans, &mut diags);
    }

    diags
}

/// Detect parameters stored directly into a `mut` parameter container (e.g. `out.push(a)`).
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

fn check_block_own(
    blk: &Block,
    fn_name: &str,
    summaries: &HashMap<String, OwnershipSummary>,
    state: &mut HashMap<String, BindingState>,
    active_loans: &mut HashMap<String, Vec<String>>,
    diags: &mut Vec<Diagnostic>,
) {
    for (idx, stmt) in blk.stmts.iter().enumerate() {
        // Compute which view holders are STILL used after this statement (NLL / Polonius-like last-use!)
        let used_later = collect_used_vars_after(&blk.stmts[idx + 1..], blk.tail.as_deref());
        // Expire loans whose holders are never used again
        for holders in active_loans.values_mut() {
            holders.retain(|h| used_later.contains(h));
        }
        active_loans.retain(|_, v| !v.is_empty());

        match stmt {
            Stmt::Let { name, value, .. } => {
                let origins = check_expr_own(value, fn_name, summaries, state, active_loans, diags);
                let is_copy = is_obviously_copy(value);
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
                        moved: false,
                        origins,
                        stored_into_sink: false,
                    },
                );
            }
            Stmt::Assign { target, value, span } => {
                let _ = check_expr_own(value, fn_name, summaries, state, active_loans, diags);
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
                    AssignTarget::Field(v, _fld) => {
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
                        let _ = check_expr_own(idx_e, fn_name, summaries, state, active_loans, diags);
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
            Stmt::Return { value: Some(v), .. } => {
                let _ = check_expr_own(v, fn_name, summaries, state, active_loans, diags);
            }
            Stmt::Return { value: None, .. } | Stmt::Fail { .. } => {}
            Stmt::Provide { body, .. } => {
                check_block_own(body, fn_name, summaries, state, active_loans, diags);
            }
            Stmt::Expr { expr, .. } => {
                let _ = check_expr_own(expr, fn_name, summaries, state, active_loans, diags);
            }
        }
    }
    if let Some(tail) = &blk.tail {
        let _ = check_expr_own(tail, fn_name, summaries, state, active_loans, diags);
    }
}

fn check_expr_own(
    expr: &Expr,
    fn_name: &str,
    summaries: &HashMap<String, OwnershipSummary>,
    state: &mut HashMap<String, BindingState>,
    active_loans: &mut HashMap<String, Vec<String>>,
    diags: &mut Vec<Diagnostic>,
) -> HashSet<String> {
    match expr {
        Expr::Var(name, span) => {
            if let Some(st) = state.get(name) {
                if st.moved {
                    diags.push(Diagnostic::err(
                        "E_USE_AFTER_MOVE",
                        "ownership",
                        format!(
                            "use of '{}' after ownership moved/stored into a sink (closes Blood count-holes bug)",
                            name
                        ),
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
            let _ = check_expr_own(idx, fn_name, summaries, state, active_loans, diags);
            let mut origins = check_expr_own(obj, fn_name, summaries, state, active_loans, diags);
            if let Expr::Var(name, _) = obj.as_ref() {
                origins.insert(name.clone());
            }
            origins
        }
        Expr::MethodCall { receiver, method, args, span } => {
            // 1. Check receiver mutation vs active loans
            if let Expr::Var(rv, _) = receiver.as_ref() {
                let mutates = method == "push" || method == "clear" || method == "insert";
                if mutates {
                    if let Some(st) = state.get(rv) {
                        if st.moved {
                            diags.push(Diagnostic::err(
                                "E_USE_AFTER_MOVE",
                                "ownership",
                                format!(
                                    "cannot call mutating '{}' on '{}' after ownership was moved into a container",
                                    method, rv
                                ),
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

            // 2. If calling a sinking method (`push`/`insert`), enforce ownership transfer!
            if method == "push" || method == "insert" {
                for a in args {
                    consume_into_sink(&a.expr, method, fn_name, state, diags, *span);
                }
            } else {
                for a in args {
                    let _ = check_expr_own(&a.expr, fn_name, summaries, state, active_loans, diags);
                }
            }

            // 3. `concat` returns owned value; `clone` returns owned value
            HashSet::new()
        }
        Expr::Call { callee, args, span } => {
            // `split(base, sep)` returns views borrowing from `base`!
            if callee == "split" || callee == "std.text.split" {
                let mut origins = HashSet::new();
                if let Some(first) = args.first() {
                    if let Expr::Var(base, _) = &first.expr {
                        origins.insert(base.clone());
                    }
                    let _ = check_expr_own(&first.expr, fn_name, summaries, state, active_loans, diags);
                }
                return origins;
            }

            // Enforce interprocedural sink summaries!
            let sink_set = summaries.get(callee).map(|s| &s.sink_args);
            for (idx, a) in args.iter().enumerate() {
                if sink_set.map(|s| s.contains(&idx)).unwrap_or(false) {
                    consume_into_sink(&a.expr, callee, fn_name, state, diags, *span);
                } else {
                    let _ = check_expr_own(&a.expr, fn_name, summaries, state, active_loans, diags);
                }
            }
            HashSet::new()
        }
        Expr::Bin { left, right, .. } => {
            let _ = check_expr_own(left, fn_name, summaries, state, active_loans, diags);
            let _ = check_expr_own(right, fn_name, summaries, state, active_loans, diags);
            HashSet::new()
        }
        Expr::Un { expr: e, .. } | Expr::Len { obj: e, .. } | Expr::Field { obj: e, .. } => {
            check_expr_own(e, fn_name, summaries, state, active_loans, diags)
        }
        Expr::ArrayLit(elems, _) => {
            for e in elems {
                let _ = check_expr_own(e, fn_name, summaries, state, active_loans, diags);
            }
            HashSet::new()
        }
        Expr::If { cond, then_blk, else_blk, .. } => {
            let _ = check_expr_own(cond, fn_name, summaries, state, active_loans, diags);
            let mut s1 = state.clone();
            let mut l1 = active_loans.clone();
            check_block_own(then_blk, fn_name, summaries, &mut s1, &mut l1, diags);
            let mut s2 = state.clone();
            let mut l2 = active_loans.clone();
            if let Some(eb) = else_blk {
                check_block_own(eb, fn_name, summaries, &mut s2, &mut l2, diags);
            }
            // Conservative join: if moved in either branch, mark moved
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
            let _ = check_expr_own(cond, fn_name, summaries, state, active_loans, diags);
            check_block_own(body, fn_name, summaries, state, active_loans, diags);
            HashSet::new()
        }
        Expr::Match { scrutinee, arms, .. } => {
            let _ = check_expr_own(scrutinee, fn_name, summaries, state, active_loans, diags);
            for arm in arms {
                let mut s = state.clone();
                let mut l = active_loans.clone();
                let _ = check_expr_own(&arm.body, fn_name, summaries, &mut s, &mut l, diags);
            }
            HashSet::new()
        }
        Expr::Try { body, catch_body, .. } => {
            check_block_own(body, fn_name, summaries, state, active_loans, diags);
            if let Some(cb) = catch_body {
                check_block_own(cb, fn_name, summaries, state, active_loans, diags);
            }
            HashSet::new()
        }
        Expr::Block(b, _) => {
            check_block_own(b, fn_name, summaries, state, active_loans, diags);
            HashSet::new()
        }
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => HashSet::new(),
    }
}

fn consume_into_sink(
    arg: &Expr,
    sink_name: &str,
    fn_name: &str,
    state: &mut HashMap<String, BindingState>,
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
                            "cannot store borrowed parameter '{}' into sink '{}' in '{}' (closes Blood count-holes store.blood bug)",
                            vn, sink_name, fn_name
                        ),
                        span,
                    )
                    .with_hint(format!(
                        "Change parameter '{}' to `move {}` or pass `{}.clone()`.",
                        vn, vn, vn
                    )),
                );
            } else if st.moved {
                diags.push(Diagnostic::err(
                    "E_USE_AFTER_MOVE",
                    "ownership",
                    format!("cannot store '{}' into '{}' — already moved/stored", vn, sink_name),
                    span,
                ));
            } else {
                st.moved = true;
                st.stored_into_sink = true;
            }
        }
    }
}

fn is_obviously_copy(expr: &Expr) -> bool {
    matches!(expr, Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Len { .. } | Expr::Bin { .. } | Expr::Un { .. })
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
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => {}
    }
}
