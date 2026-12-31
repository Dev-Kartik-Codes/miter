use crate::ast::*;
use crate::lexer::Span;
use crate::types::Diagnostic;
use std::collections::{HashMap, HashSet};

/// Zero-SMT deterministic interval + symbolic upper/lower-bound verifier.
/// Unifies Blood's fast abstract interpretation (`compiler/prove`) with
/// Rattle's proof-driven bounds-check elimination!
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interval {
    pub lo: i128,
    pub hi: i128,
}

impl Interval {
    pub const ANY_I64: Self = Self { lo: i64::MIN as i128, hi: i64::MAX as i128 };
    pub const NON_NEG: Self = Self { lo: 0, hi: i64::MAX as i128 };
    pub fn exact(v: i128) -> Self { Self { lo: v, hi: v } }
    pub fn join(self, other: Self) -> Self {
        Self { lo: self.lo.min(other.lo), hi: self.hi.max(other.hi) }
    }
}

/// Symbolic relational facts: var -> set of strict upper bounds (e.g. `i < n` stored as `(i, n)`).
#[derive(Debug, Clone, Default)]
pub struct FactState {
    pub intervals: HashMap<String, Interval>,
    /// `lt_facts` contains `(a, b)` meaning `a < b` holds on this path.
    pub lt_facts: HashSet<(String, String)>,
    /// `le_facts` contains `(a, b)` meaning `a <= b` holds on this path.
    pub le_facts: HashSet<(String, String)>,
    /// `len_alias`: maps `len_var -> arr_name` when `let n = arr.len`.
    pub len_aliases: HashMap<String, String>,
}

impl FactState {
    fn get_interval(&self, name: &str) -> Interval {
        self.intervals.get(name).copied().unwrap_or(Interval::ANY_I64)
    }

    fn refine_lt_const(&mut self, name: &str, c: i128) {
        let cur = self.get_interval(name);
        self.intervals.insert(name.into(), Interval { lo: cur.lo, hi: cur.hi.min(c - 1) });
    }

    fn refine_le_const(&mut self, name: &str, c: i128) {
        let cur = self.get_interval(name);
        self.intervals.insert(name.into(), Interval { lo: cur.lo, hi: cur.hi.min(c) });
    }

    fn refine_gt_const(&mut self, name: &str, c: i128) {
        let cur = self.get_interval(name);
        self.intervals.insert(name.into(), Interval { lo: cur.lo.max(c + 1), hi: cur.hi });
    }

    fn refine_ge_const(&mut self, name: &str, c: i128) {
        let cur = self.get_interval(name);
        self.intervals.insert(name.into(), Interval { lo: cur.lo.max(c), hi: cur.hi });
    }

    fn assume_expr(&mut self, e: &Expr) {
        match e {
            Expr::Bin { op: BinOp::And, left, right, .. } => {
                self.assume_expr(left);
                self.assume_expr(right);
            }
            Expr::Bin { op, left, right, .. } => {
                let lkey = expr_sym_key(left);
                let rkey = expr_sym_key(right);
                match (op, lkey, rkey, left.as_ref(), right.as_ref()) {
                    (BinOp::Lt, Some(a), Some(b), _, _) => {
                        self.lt_facts.insert((a.clone(), b.clone()));
                        self.le_facts.insert((a.clone(), b.clone()));
                        if let Some(arr) = self.len_aliases.get(&b).cloned() {
                            self.lt_facts.insert((a, format!("{}.len", arr)));
                        }
                    }
                    (BinOp::Le, Some(a), Some(b), _, _) => {
                        self.le_facts.insert((a, b));
                    }
                    (BinOp::Gt, Some(a), Some(b), _, _) => {
                        self.lt_facts.insert((b.clone(), a.clone()));
                        self.le_facts.insert((b, a));
                    }
                    (BinOp::Ge, Some(a), Some(b), _, _) => {
                        self.le_facts.insert((b, a));
                    }
                    (BinOp::Lt, Some(a), None, _, Expr::Int(c, _)) => self.refine_lt_const(&a, *c),
                    (BinOp::Le, Some(a), None, _, Expr::Int(c, _)) => self.refine_le_const(&a, *c),
                    (BinOp::Gt, Some(a), None, _, Expr::Int(c, _)) => self.refine_gt_const(&a, *c),
                    (BinOp::Ge, Some(a), None, _, Expr::Int(c, _)) => self.refine_ge_const(&a, *c),
                    (BinOp::Eq, Some(a), None, _, Expr::Int(c, _)) => {
                        self.intervals.insert(a, Interval::exact(*c));
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Returns true if `a < b` is strictly proven by our relational closure.
    fn proves_lt(&self, a: &str, b: &str) -> bool {
        if self.lt_facts.contains(&(a.into(), b.into())) {
            return true;
        }
        // Transitivity 1-hop: a < m && m <= b, or a <= m && m < b
        for (x, y) in &self.lt_facts {
            if x == a && self.le_facts.contains(&(y.clone(), b.into())) {
                return true;
            }
            if y == b && self.le_facts.contains(&(a.into(), x.clone())) {
                return true;
            }
        }
        // Check len alias: `b` might be `arr.len` while we proved `a < n` and `n == arr.len`
        if let Some(arr) = b.strip_suffix(".len") {
            for (alias, target) in &self.len_aliases {
                if target == arr && self.proves_lt(a, alias) {
                    return true;
                }
            }
        }
        // Constant comparison
        if let (Some(ia), Some(ib)) = (self.intervals.get(a), self.intervals.get(b)) {
            if ia.hi < ib.lo {
                return true;
            }
        }
        false
    }

    fn proves_non_neg(&self, e: &Expr) -> bool {
        let iv = self.eval_interval(e);
        iv.lo >= 0
    }

    fn proves_index_safe(&self, arr_key: &str, idx_expr: &Expr) -> bool {
        if !self.proves_non_neg(idx_expr) {
            return false;
        }
        if let Some(idx_key) = expr_sym_key(idx_expr) {
            let len_key = format!("{}.len", arr_key);
            if self.proves_lt(&idx_key, &len_key) {
                return true;
            }
            // Check exact numeric range vs known len interval
            if let (Some(iv), Some(lv)) = (self.intervals.get(&idx_key), self.intervals.get(&len_key)) {
                if iv.lo >= 0 && iv.hi < lv.lo {
                    return true;
                }
            }
        }
        false
    }

    fn eval_interval(&self, e: &Expr) -> Interval {
        match e {
            Expr::Int(v, _) => Interval::exact(*v),
            Expr::Var(n, _) => self.get_interval(n),
            Expr::Len { obj, .. } => {
                if let Some(k) = expr_sym_key(obj) {
                    self.intervals.get(&format!("{}.len", k)).copied().unwrap_or(Interval::NON_NEG)
                } else {
                    Interval::NON_NEG
                }
            }
            Expr::Bin { op, left, right, .. } => {
                let a = self.eval_interval(left);
                let b = self.eval_interval(right);
                match op {
                    BinOp::Add => Interval {
                        lo: a.lo.saturating_add(b.lo).max(i64::MIN as i128),
                        hi: a.hi.saturating_add(b.hi).min(i64::MAX as i128),
                    },
                    BinOp::Sub => Interval {
                        lo: a.lo.saturating_sub(b.hi).max(i64::MIN as i128),
                        hi: a.hi.saturating_sub(b.lo).min(i64::MAX as i128),
                    },
                    BinOp::Div if b.lo > 0 && a.lo >= 0 => Interval {
                        lo: a.lo / b.hi,
                        hi: a.hi / b.lo,
                    },
                    _ => Interval::ANY_I64,
                }
            }
            _ => Interval::ANY_I64,
        }
    }

    fn invalidate_var(&mut self, var: &str) {
        self.intervals.remove(var);
        self.lt_facts.retain(|(a, b)| a != var && b != var);
        self.le_facts.retain(|(a, b)| a != var && b != var);
    }

    fn join(&self, other: &Self) -> Self {
        let mut out = Self::default();
        for (k, v) in &self.intervals {
            if let Some(ov) = other.intervals.get(k) {
                out.intervals.insert(k.clone(), v.join(*ov));
            }
        }
        out.lt_facts = self.lt_facts.intersection(&other.lt_facts).cloned().collect();
        out.le_facts = self.le_facts.intersection(&other.le_facts).cloned().collect();
        for (k, v) in &self.len_aliases {
            if other.len_aliases.get(k) == Some(v) {
                out.len_aliases.insert(k.clone(), v.clone());
            }
        }
        out
    }
}

fn expr_sym_key(e: &Expr) -> Option<String> {
    match e {
        Expr::Var(n, _) => Some(n.clone()),
        Expr::Len { obj, .. } => expr_sym_key(obj).map(|k| format!("{}.len", k)),
        _ => None,
    }
}

#[derive(Debug, Clone, Default)]
pub struct ProofCert {
    /// Source `(line, col)` spans of indexing expressions PROVEN in-bounds (runtime check ELIDED!).
    pub elided_bounds_checks: HashSet<(usize, usize)>,
    /// Total indexing sites examined.
    pub total_index_sites: usize,
    /// Total division sites proved non-zero.
    pub proved_div_sites: usize,
    /// Total `ensures` obligations proved.
    pub proved_ensures: usize,
    /// Per-function verified tier achieved.
    pub fn_tiers: HashMap<String, VerifyTier>,
}

pub fn prove_program(prog: &Program) -> (ProofCert, Vec<Diagnostic>) {
    let mut cert = ProofCert::default();
    let mut diags = Vec::new();

    for f in &prog.funcs {
        let mut facts = FactState::default();
        for c in &prog.consts {
            facts.intervals.insert(c.name.clone(), Interval::exact(c.value));
        }
        for p in &f.params {
            if matches!(p.ty, TypeExpr::Slice(_) | TypeExpr::Vec(_)) {
                facts.intervals.insert(format!("{}.len", p.name), Interval::NON_NEG);
            }
        }
        for req in &f.requires {
            facts.assume_expr(req);
        }

        let tail_expr = check_block_prove(&f.body, f, &mut facts, &mut cert, &mut diags);

        // Verify `ensures` clauses at function exit
        for ens in &f.ensures {
            let proved = check_ensures(ens, tail_expr, &facts);
            if proved {
                cert.proved_ensures += 1;
            } else if f.tier >= VerifyTier::Contracted {
                diags.push(
                    Diagnostic::err(
                        "E_ENSURES_UNPROVED",
                        "prover",
                        format!(
                            "failed to prove `ensures` contract on {} function '{}'",
                            f.tier.as_str(),
                            f.name
                        ),
                        ens.span(),
                    )
                    .with_hint("Tighten `requires` precondition, clamp the return expression, or simplify to linear interval bounds."),
                );
            }
        }

        cert.fn_tiers.insert(f.name.clone(), f.tier);
    }

    (cert, diags)
}

fn check_ensures(ens: &Expr, tail: Option<&Expr>, facts: &FactState) -> bool {
    let mut exit_facts = facts.clone();
    if let Some(t) = tail {
        let iv = facts.eval_interval(t);
        exit_facts.intervals.insert("result".into(), iv);
        if let Some(tk) = expr_sym_key(t) {
            if let Some(rv) = facts.intervals.get(&tk) {
                exit_facts.intervals.insert("result".into(), *rv);
            }
            for (a, b) in &facts.lt_facts {
                if a == &tk {
                    exit_facts.lt_facts.insert(("result".into(), b.clone()));
                }
            }
            for (a, b) in &facts.le_facts {
                if a == &tk {
                    exit_facts.le_facts.insert(("result".into(), b.clone()));
                }
                if b == &tk {
                    exit_facts.le_facts.insert((a.clone(), "result".into()));
                }
            }
        }
    }
    eval_fact_bool(ens, &exit_facts)
}

fn eval_fact_bool(e: &Expr, facts: &FactState) -> bool {
    match e {
        Expr::Bool(b, _) => *b,
        Expr::Bin { op: BinOp::And, left, right, .. } => {
            eval_fact_bool(left, facts) && eval_fact_bool(right, facts)
        }
        Expr::Bin { op: BinOp::Or, left, right, .. } => {
            eval_fact_bool(left, facts) || eval_fact_bool(right, facts)
        }
        Expr::Bin { op: BinOp::Ge, left, right, .. } => {
            let a = facts.eval_interval(left);
            let b = facts.eval_interval(right);
            if a.lo >= b.hi {
                return true;
            }
            if let (Some(lk), Some(rk)) = (expr_sym_key(left), expr_sym_key(right)) {
                return facts.le_facts.contains(&(rk, lk));
            }
            false
        }
        Expr::Bin { op: BinOp::Le, left, right, .. } => {
            let a = facts.eval_interval(left);
            let b = facts.eval_interval(right);
            if a.hi <= b.lo {
                return true;
            }
            if let (Some(lk), Some(rk)) = (expr_sym_key(left), expr_sym_key(right)) {
                return facts.le_facts.contains(&(lk, rk));
            }
            false
        }
        Expr::Bin { op: BinOp::Lt, left, right, .. } => {
            let a = facts.eval_interval(left);
            let b = facts.eval_interval(right);
            if a.hi < b.lo {
                return true;
            }
            if let (Some(lk), Some(rk)) = (expr_sym_key(left), expr_sym_key(right)) {
                return facts.proves_lt(&lk, &rk);
            }
            false
        }
        Expr::Bin { op: BinOp::Gt, left, right, .. } => {
            let a = facts.eval_interval(left);
            let b = facts.eval_interval(right);
            if a.lo > b.hi {
                return true;
            }
            if let (Some(lk), Some(rk)) = (expr_sym_key(left), expr_sym_key(right)) {
                return facts.proves_lt(&rk, &lk);
            }
            false
        }
        _ => false,
    }
}

fn check_block_prove<'a>(
    blk: &'a Block,
    f: &FnDecl,
    facts: &mut FactState,
    cert: &mut ProofCert,
    diags: &mut Vec<Diagnostic>,
) -> Option<&'a Expr> {
    for stmt in &blk.stmts {
        match stmt {
            Stmt::Let { name, value, .. } => {
                check_expr_prove(value, f, facts, cert, diags);
                if let Expr::Len { obj, .. } = value {
                    if let Some(arr) = expr_sym_key(obj) {
                        facts.len_aliases.insert(name.clone(), arr.clone());
                        facts.intervals.insert(name.clone(), Interval::NON_NEG);
                        facts.le_facts.insert((name.clone(), format!("{}.len", arr)));
                        facts.le_facts.insert((format!("{}.len", arr), name.clone()));
                    }
                } else {
                    let iv = facts.eval_interval(value);
                    facts.intervals.insert(name.clone(), iv);
                }
            }
            Stmt::Assign { target, value, .. } => {
                check_expr_prove(value, f, facts, cert, diags);
                match target {
                    AssignTarget::Var(v) => {
                        let iv = facts.eval_interval(value);
                        // Preserve non-negativity across `i = i + 1` inside a loop!
                        let keep_nonneg = matches!(
                            value,
                            Expr::Bin { op: BinOp::Add, left, right, .. }
                                if matches!(left.as_ref(), Expr::Var(x, _) if x == v)
                                    && facts.eval_interval(right).lo >= 0
                        ) && facts.get_interval(v).lo >= 0;
                        facts.invalidate_var(v);
                        if keep_nonneg {
                            facts.intervals.insert(v.clone(), Interval::NON_NEG);
                        } else {
                            facts.intervals.insert(v.clone(), iv);
                        }
                    }
                    AssignTarget::Index(arr, idx) => {
                        check_index_site(arr, idx, f, facts, cert, diags, idx.span());
                    }
                    AssignTarget::Field(_, _) => {}
                }
            }
            Stmt::Return { value: Some(v), .. } => {
                check_expr_prove(v, f, facts, cert, diags);
            }
            Stmt::Provide { body, .. } => {
                let _ = check_block_prove(body, f, facts, cert, diags);
            }
            Stmt::Expr { expr, .. } => {
                check_expr_prove(expr, f, facts, cert, diags);
            }
            _ => {}
        }
    }
    if let Some(tail) = &blk.tail {
        check_expr_prove(tail, f, facts, cert, diags);
        Some(tail.as_ref())
    } else {
        None
    }
}

fn check_index_site(
    arr_key: &str,
    idx: &Expr,
    f: &FnDecl,
    facts: &FactState,
    cert: &mut ProofCert,
    diags: &mut Vec<Diagnostic>,
    span: Span,
) {
    cert.total_index_sites += 1;
    if facts.proves_index_safe(arr_key, idx) {
        cert.elided_bounds_checks.insert((span.line, span.col));
    } else if f.tier >= VerifyTier::Sealed {
        diags.push(
            Diagnostic::err(
                "E_BOUNDS_UNPROVED",
                "prover",
                format!(
                    "sealed function '{}' indexes '{}' without a proof that 0 <= index < {}.len",
                    f.name, arr_key, arr_key
                ),
                span,
            )
            .with_hint(format!("Guard with `if i < {}.len` / `while i < {}.len` or add `requires {{ i >= 0 && i < {}.len }}`.", arr_key, arr_key, arr_key)),
        );
    }
}

fn check_expr_prove(
    expr: &Expr,
    f: &FnDecl,
    facts: &mut FactState,
    cert: &mut ProofCert,
    diags: &mut Vec<Diagnostic>,
) {
    match expr {
        Expr::Index { obj, idx, span } => {
            check_expr_prove(obj, f, facts, cert, diags);
            check_expr_prove(idx, f, facts, cert, diags);
            if let Some(arr_key) = expr_sym_key(obj) {
                check_index_site(&arr_key, idx, f, facts, cert, diags, *span);
            }
        }
        Expr::Bin { op: BinOp::Div | BinOp::Mod, left, right, span } => {
            check_expr_prove(left, f, facts, cert, diags);
            check_expr_prove(right, f, facts, cert, diags);
            let riv = facts.eval_interval(right);
            if riv.lo > 0 || riv.hi < 0 {
                cert.proved_div_sites += 1;
            } else if f.tier >= VerifyTier::Sealed {
                diags.push(Diagnostic::err(
                    "E_DIV_ZERO_UNPROVED",
                    "prover",
                    format!("sealed function '{}' divides without proving divisor != 0", f.name),
                    *span,
                ));
            }
        }
        Expr::Bin { left, right, .. } => {
            check_expr_prove(left, f, facts, cert, diags);
            check_expr_prove(right, f, facts, cert, diags);
        }
        Expr::If { cond, then_blk, else_blk, .. } => {
            check_expr_prove(cond, f, facts, cert, diags);
            let mut tf = facts.clone();
            tf.assume_expr(cond);
            let _ = check_block_prove(then_blk, f, &mut tf, cert, diags);
            let mut ef = facts.clone();
            if let Some(eb) = else_blk {
                let _ = check_block_prove(eb, f, &mut ef, cert, diags);
            }
            *facts = tf.join(&ef);
        }
        Expr::While { cond, body, .. } => {
            check_expr_prove(cond, f, facts, cert, diags);
            let mut bf = facts.clone();
            bf.assume_expr(cond);
            let _ = check_block_prove(body, f, &mut bf, cert, diags);
        }
        Expr::Call { args, .. } => {
            for a in args {
                check_expr_prove(&a.expr, f, facts, cert, diags);
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            check_expr_prove(receiver, f, facts, cert, diags);
            for a in args {
                check_expr_prove(&a.expr, f, facts, cert, diags);
            }
        }
        Expr::Block(b, _) => {
            let _ = check_block_prove(b, f, facts, cert, diags);
        }
        Expr::Try { body, catch_body, .. } => {
            let _ = check_block_prove(body, f, facts, cert, diags);
            if let Some(cb) = catch_body {
                let _ = check_block_prove(cb, f, facts, cert, diags);
            }
        }
        Expr::ArrayLit(es, _) => {
            for e in es {
                check_expr_prove(e, f, facts, cert, diags);
            }
        }
        Expr::Un { expr: e, .. } | Expr::Move(e, _) | Expr::View(e, _) | Expr::Len { obj: e, .. } | Expr::Field { obj: e, .. } => {
            check_expr_prove(e, f, facts, cert, diags);
        }
        _ => {}
    }
}
