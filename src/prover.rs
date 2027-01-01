use crate::ast::*;
use crate::lexer::Span;
use crate::types::Diagnostic;
use std::collections::{HashMap, HashSet};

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
    pub fn fits_i64(self) -> bool {
        self.lo >= i64::MIN as i128 && self.hi <= i64::MAX as i128
    }
}

#[derive(Debug, Clone, Default)]
pub struct FactState {
    pub intervals: HashMap<String, Interval>,
    pub lt_facts: HashSet<(String, String)>,
    pub le_facts: HashSet<(String, String)>,
    pub len_aliases: HashMap<String, String>,
    pub f64_vars: HashSet<String>,
    pub var_struct: HashMap<String, String>,
    pub struct_f64_fields: HashSet<(String, String)>,
    pub enum_f64_variants: HashSet<(String, String)>,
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
                        let b_hi = self.get_interval(&b).hi;
                        if b_hi < i128::MAX {
                            self.refine_lt_const(&a, b_hi);
                        }
                        let a_lo = self.get_interval(&a).lo;
                        if a_lo > i128::MIN {
                            self.refine_gt_const(&b, a_lo);
                        }
                        self.lt_facts.insert((a.clone(), b.clone()));
                        self.le_facts.insert((a.clone(), b.clone()));
                        if let Some(arr) = self.len_aliases.get(&b).cloned() {
                            self.lt_facts.insert((a, format!("{}.len", arr)));
                        }
                    }
                    (BinOp::Le, Some(a), Some(b), _, _) => {
                        let b_hi = self.get_interval(&b).hi;
                        self.refine_le_const(&a, b_hi);
                        let a_lo = self.get_interval(&a).lo;
                        self.refine_ge_const(&b, a_lo);
                        self.le_facts.insert((a, b));
                    }
                    (BinOp::Gt, Some(a), Some(b), _, _) => {
                        let b_lo = self.get_interval(&b).lo;
                        if b_lo > i128::MIN {
                            self.refine_gt_const(&a, b_lo);
                        }
                        let a_hi = self.get_interval(&a).hi;
                        if a_hi < i128::MAX {
                            self.refine_lt_const(&b, a_hi);
                        }
                        self.lt_facts.insert((b.clone(), a.clone()));
                        self.le_facts.insert((b, a));
                    }
                    (BinOp::Ge, Some(a), Some(b), _, _) => {
                        let b_lo = self.get_interval(&b).lo;
                        self.refine_ge_const(&a, b_lo);
                        let a_hi = self.get_interval(&a).hi;
                        self.refine_le_const(&b, a_hi);
                        self.le_facts.insert((b, a));
                    }
                    (BinOp::Lt, Some(a), None, _, _) if const_int_val(right).is_some() => self.refine_lt_const(&a, const_int_val(right).unwrap()),
                    (BinOp::Le, Some(a), None, _, _) if const_int_val(right).is_some() => self.refine_le_const(&a, const_int_val(right).unwrap()),
                    (BinOp::Gt, Some(a), None, _, _) if const_int_val(right).is_some() => self.refine_gt_const(&a, const_int_val(right).unwrap()),
                    (BinOp::Ge, Some(a), None, _, _) if const_int_val(right).is_some() => self.refine_ge_const(&a, const_int_val(right).unwrap()),
                    (BinOp::Eq, Some(a), None, _, _) if const_int_val(right).is_some() => {
                        self.intervals.insert(a, Interval::exact(const_int_val(right).unwrap()));
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn proves_lt(&self, a: &str, b: &str) -> bool {
        if self.lt_facts.contains(&(a.into(), b.into())) {
            return true;
        }
        for (x, y) in &self.lt_facts {
            if x == a && self.le_facts.contains(&(y.clone(), b.into())) {
                return true;
            }
            if y == b && self.le_facts.contains(&(a.into(), x.clone())) {
                return true;
            }
        }
        if let Some(arr) = b.strip_suffix(".len") {
            for (alias, target) in &self.len_aliases {
                if target == arr && self.proves_lt(a, alias) {
                    return true;
                }
            }
        }
        if let (Some(ia), Some(ib)) = (self.intervals.get(a), self.intervals.get(b)) {
            if ia.hi < ib.lo {
                return true;
            }
        }
        false
    }

    fn proves_non_neg(&self, e: &Expr) -> bool {
        let iv = self.eval_interval_exact(e);
        iv.lo >= 0 && iv.fits_i64()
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
            if let (Some(iv), Some(lv)) = (self.intervals.get(&idx_key), self.intervals.get(&len_key)) {
                if iv.lo >= 0 && iv.hi < lv.lo {
                    return true;
                }
            }
        }
        false
    }

    /// Exact unbounded i128 interval evaluation (NEVER clamps prematurely so overflow checks are sound!).
    fn eval_interval_exact(&self, e: &Expr) -> Interval {
        match e {
            Expr::Int(v, _) => Interval::exact(*v),
            Expr::Un { op: UnOp::Neg, expr, .. } => {
                let a = self.eval_interval_exact(expr);
                Interval { lo: a.hi.saturating_neg(), hi: a.lo.saturating_neg() }
            }
            Expr::If { cond, then_blk, else_blk: Some(eb), .. } => {
                let mut tf = self.clone();
                tf.assume_expr(cond);
                let mut ef = self.clone();
                ef.assume_negated_expr(cond);
                let ti = then_blk.tail.as_ref().map(|t| tf.eval_interval_exact(t)).unwrap_or(Interval::ANY_I64);
                let ei = eb.tail.as_ref().map(|t| ef.eval_interval_exact(t)).unwrap_or(Interval::ANY_I64);
                ti.join(ei)
            }
            Expr::Var(n, _) => self.get_interval(n),
            Expr::Len { obj, .. } => {
                if let Some(k) = expr_sym_key(obj) {
                    self.intervals.get(&format!("{}.len", k)).copied().unwrap_or(Interval::NON_NEG)
                } else {
                    Interval::NON_NEG
                }
            }
            Expr::Bin { op, left, right, .. } => {
                if *op == BinOp::Sub {
                    if let (Some(lk), Some(rk)) = (expr_sym_key(left), expr_sym_key(right)) {
                        if lk == rk {
                            return Interval::exact(0);
                        }
                    }
                }
                let a = self.eval_interval_exact(left);
                let b = self.eval_interval_exact(right);
                match op {
                    BinOp::Add => Interval {
                        lo: a.lo.saturating_add(b.lo),
                        hi: a.hi.saturating_add(b.hi),
                    },
                    BinOp::Sub => Interval {
                        lo: a.lo.saturating_sub(b.hi),
                        hi: a.hi.saturating_sub(b.lo),
                    },
                    BinOp::Mul => {
                        let p1 = a.lo.saturating_mul(b.lo);
                        let p2 = a.lo.saturating_mul(b.hi);
                        let p3 = a.hi.saturating_mul(b.lo);
                        let p4 = a.hi.saturating_mul(b.hi);
                        Interval {
                            lo: p1.min(p2).min(p3).min(p4),
                            hi: p1.max(p2).max(p3).max(p4),
                        }
                    }
                    BinOp::Div if b.lo > 0 && a.lo >= 0 && a.fits_i64() => Interval {
                        lo: a.lo / b.hi,
                        hi: a.hi / b.lo,
                    },
                    BinOp::Mod if b.lo > 0 && a.lo >= 0 && a.fits_i64() => Interval {
                        lo: 0,
                        hi: b.hi - 1,
                    },
                    BinOp::BitAnd if b.lo >= 0 && b.hi <= i64::MAX as i128 => Interval {
                        lo: 0,
                        hi: if a.lo >= 0 { a.hi.min(b.hi) } else { b.hi },
                    },
                    _ => Interval::ANY_I64,
                }
            }
            _ => Interval::ANY_I64,
        }
    }

    fn assume_negated_expr(&mut self, e: &Expr) {
        if let Expr::Bin { op, left, right, .. } = e {
            if let (Some(a), Some(c)) = (expr_sym_key(left), const_int_val(right)) {
                match op {
                    BinOp::Lt => self.refine_ge_const(&a, c),
                    BinOp::Le => self.refine_gt_const(&a, c),
                    BinOp::Gt => self.refine_le_const(&a, c),
                    BinOp::Ge => self.refine_lt_const(&a, c),
                    _ => {}
                }
            }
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

fn const_int_val(e: &Expr) -> Option<i128> {
    match e {
        Expr::Int(v, _) => Some(*v),
        Expr::Un { op: UnOp::Neg, expr, .. } => match expr.as_ref() {
            Expr::Int(v, _) => Some(-*v),
            _ => None,
        },
        _ => None,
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
    pub elided_bounds_checks: HashSet<(usize, usize)>,
    pub proved_div_sites: HashSet<(usize, usize)>,
    /// Expression spans whose arithmetic is PROVED free of signed i64 overflow!
    pub no_wrap_sites: HashSet<(usize, usize)>,
    /// Expression spans whose left operand is PROVED >= 0 (enables `% 2^k -> & (2^k - 1)`!).
    pub non_neg_lhs_sites: HashSet<(usize, usize)>,
    /// Functions where EVERY arithmetic op is proved overflow-free (or explicitly `@overflow(wrap)`).
    pub no_wrap_fns: HashSet<String>,
    pub total_index_sites: usize,
    pub proved_ensures: usize,
    pub fn_tiers: HashMap<String, VerifyTier>,
    /// Deterministic proof obligations + i128 interval witnesses for standalone `miter-kernel`!
    pub witnesses: Vec<String>,
}

fn is_float_expr(e: &Expr, facts: &FactState) -> bool {
    match e {
        Expr::Float(_, _) => true,
        Expr::Var(n, _) => facts.f64_vars.contains(n),
        Expr::Field { obj, field, .. } => {
            if let Expr::Var(v, _) = obj.as_ref() {
                if let Some(sn) = facts.var_struct.get(v) {
                    return facts.struct_f64_fields.contains(&(sn.clone(), field.clone()));
                }
            }
            false
        }
        Expr::Call { callee, .. } => matches!(callee.as_str(), "sqrt" | "fabs" | "sin" | "cos" | "floor"),
        Expr::Un { expr, .. } | Expr::Move(expr, _) | Expr::View(expr, _) => is_float_expr(expr, facts),
        Expr::Bin { op: BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod, left, right, .. } => {
            is_float_expr(left, facts) || is_float_expr(right, facts)
        }
        _ => false,
    }
}

pub fn prove_program(prog: &Program) -> (ProofCert, Vec<Diagnostic>) {
    let mut cert = ProofCert::default();
    let mut diags = Vec::new();
    let mut struct_f64_fields: HashSet<(String, String)> = HashSet::new();
    for s in &prog.structs {
        for fld in &s.fields {
            if fld.ty.is_f64() {
                struct_f64_fields.insert((s.name.clone(), fld.name.clone()));
            }
        }
    }
    let mut enum_f64_variants: HashSet<(String, String)> = HashSet::new();
    for e in &prog.enums {
        for (vn, pt) in &e.variants {
            if pt.as_ref().map(|t| t.is_f64()).unwrap_or(false) {
                enum_f64_variants.insert((e.name.clone(), vn.clone()));
            }
        }
    }

    for f in &prog.funcs {
        let mut facts = FactState::default();
        facts.struct_f64_fields = struct_f64_fields.clone();
        facts.enum_f64_variants = enum_f64_variants.clone();
        for c in &prog.consts {
            facts.intervals.insert(c.name.clone(), Interval::exact(c.value));
        }
        for p in &f.params {
            if matches!(p.ty, TypeExpr::Slice(_) | TypeExpr::Vec(_)) {
                facts.intervals.insert(format!("{}.len", p.name), Interval::NON_NEG);
            }
            if p.ty.is_f64() {
                facts.f64_vars.insert(p.name.clone());
            }
            if let TypeExpr::Named(sn) = &p.ty {
                facts.var_struct.insert(p.name.clone(), sn.clone());
            }
        }
        for req in &f.requires {
            facts.assume_expr(req);
        }

        let mut fn_had_unproved_wrap = false;
        let tail_expr = check_block_prove(
            &f.body,
            f,
            &mut facts,
            &mut cert,
            &mut fn_had_unproved_wrap,
            &mut diags,
        );

        if !fn_had_unproved_wrap && !f.overflow_wrap {
            cert.no_wrap_fns.insert(f.name.clone());
        }

        for ens in &f.ensures {
            let proved = check_ensures(ens, tail_expr, &facts);
            if proved {
                cert.proved_ensures += 1;
            } else if f.tier >= VerifyTier::Contracted {
                diags.push(
                    Diagnostic::err(
                        "E_ENSURES_UNPROVED",
                        "prover",
                        format!("failed to prove `ensures` contract on {} function '{}'", f.tier.as_str(), f.name),
                        ens.span(),
                    )
                    .with_hint("Tighten `requires`, clamp return expression, or simplify to linear interval bounds."),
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
        let iv = facts.eval_interval_exact(t);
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
            let a = facts.eval_interval_exact(left);
            let b = facts.eval_interval_exact(right);
            if a.lo >= b.hi {
                return true;
            }
            if let (Some(lk), Some(rk)) = (expr_sym_key(left), expr_sym_key(right)) {
                return facts.le_facts.contains(&(rk, lk));
            }
            false
        }
        Expr::Bin { op: BinOp::Le, left, right, .. } => {
            let a = facts.eval_interval_exact(left);
            let b = facts.eval_interval_exact(right);
            if a.hi <= b.lo {
                return true;
            }
            if let (Some(lk), Some(rk)) = (expr_sym_key(left), expr_sym_key(right)) {
                return facts.le_facts.contains(&(lk, rk));
            }
            false
        }
        Expr::Bin { op: BinOp::Lt, left, right, .. } => {
            let a = facts.eval_interval_exact(left);
            let b = facts.eval_interval_exact(right);
            if a.hi < b.lo {
                return true;
            }
            if let (Some(lk), Some(rk)) = (expr_sym_key(left), expr_sym_key(right)) {
                return facts.proves_lt(&lk, &rk);
            }
            false
        }
        Expr::Bin { op: BinOp::Gt, left, right, .. } => {
            let a = facts.eval_interval_exact(left);
            let b = facts.eval_interval_exact(right);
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

fn collect_assigned_vars_expr(e: &Expr, out: &mut HashSet<String>) {
    match e {
        Expr::If { cond, then_blk, else_blk, .. } => {
            collect_assigned_vars_expr(cond, out);
            collect_assigned_vars(then_blk, out);
            if let Some(eb) = else_blk {
                collect_assigned_vars(eb, out);
            }
        }
        Expr::While { cond, body, .. } => {
            collect_assigned_vars_expr(cond, out);
            collect_assigned_vars(body, out);
        }
        Expr::ForRange { start, end, body, .. } => {
            collect_assigned_vars_expr(start, out);
            collect_assigned_vars_expr(end, out);
            collect_assigned_vars(body, out);
        }
        Expr::SliceRange { obj, start, end, .. } => {
            collect_assigned_vars_expr(obj, out);
            collect_assigned_vars_expr(start, out);
            collect_assigned_vars_expr(end, out);
        }
        Expr::StructLit { fields, .. } => {
            for (_, fe) in fields { collect_assigned_vars_expr(fe, out); }
        }
        Expr::EnumVariant { payload, .. } => {
            if let Some(p) = payload { collect_assigned_vars_expr(p, out); }
        }
        Expr::Match { scrutinee, arms, .. } => {
            collect_assigned_vars_expr(scrutinee, out);
            for a in arms { collect_assigned_vars_expr(&a.body, out); }
        }
        Expr::Block(b, _) => collect_assigned_vars(b, out),
        Expr::Try { body, catch_body, .. } => {
            collect_assigned_vars(body, out);
            if let Some(cb) = catch_body {
                collect_assigned_vars(cb, out);
            }
        }
        Expr::Bin { left, right, .. } => {
            collect_assigned_vars_expr(left, out);
            collect_assigned_vars_expr(right, out);
        }
        Expr::Call { args, .. } => {
            for a in args {
                collect_assigned_vars_expr(&a.expr, out);
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            collect_assigned_vars_expr(receiver, out);
            for a in args {
                collect_assigned_vars_expr(&a.expr, out);
            }
        }
        Expr::Un { expr, .. } | Expr::Move(expr, _) | Expr::View(expr, _) | Expr::Len { obj: expr, .. } | Expr::Field { obj: expr, .. } => {
            collect_assigned_vars_expr(expr, out);
        }
        Expr::Index { obj, idx, .. } => {
            collect_assigned_vars_expr(obj, out);
            collect_assigned_vars_expr(idx, out);
        }
        Expr::ArrayLit(es, _) => {
            for x in es {
                collect_assigned_vars_expr(x, out);
            }
        }
        _ => {}
    }
}

fn collect_assigned_vars(blk: &Block, out: &mut HashSet<String>) {
    for s in &blk.stmts {
        match s {
            Stmt::Assign { target: AssignTarget::Var(v), value, .. } => {
                out.insert(v.clone());
                collect_assigned_vars_expr(value, out);
            }
            Stmt::Assign { target: AssignTarget::Index(_, idx), value, .. } => {
                collect_assigned_vars_expr(idx, out);
                collect_assigned_vars_expr(value, out);
            }
            Stmt::Assign { value, .. } | Stmt::Let { value, .. } => {
                collect_assigned_vars_expr(value, out);
            }
            Stmt::Expr { expr, .. } => collect_assigned_vars_expr(expr, out),
            Stmt::Provide { body, .. } => collect_assigned_vars(body, out),
            Stmt::Return { value: Some(v), .. } => collect_assigned_vars_expr(v, out),
            _ => {}
        }
    }
    if let Some(t) = &blk.tail {
        collect_assigned_vars_expr(t, out);
    }
}

/// Checks whether a variable is assigned at most once unconditionally at top-level of `blk`,
/// and NEVER assigned inside any nested block/branch/loop. Returns that sole top-level RHS.
fn sole_top_level_assign<'a>(blk: &'a Block, var: &str) -> Option<&'a Expr> {
    let mut found: Option<&'a Expr> = None;
    for s in &blk.stmts {
        match s {
            Stmt::Assign { target: AssignTarget::Var(v), value, .. } => {
                let mut rhs_assigned = HashSet::new();
                collect_assigned_vars_expr(value, &mut rhs_assigned);
                if rhs_assigned.contains(var) {
                    return None;
                }
                if v == var {
                    if found.is_some() {
                        return None;
                    }
                    found = Some(value);
                }
            }
            Stmt::Let { value, .. } | Stmt::Assign { value, .. } => {
                let mut nested = HashSet::new();
                collect_assigned_vars_expr(value, &mut nested);
                if nested.contains(var) {
                    return None;
                }
            }
            Stmt::Expr { expr, .. } => {
                let mut nested = HashSet::new();
                collect_assigned_vars_expr(expr, &mut nested);
                if nested.contains(var) {
                    return None;
                }
            }
            Stmt::Provide { body, .. } => {
                let mut nested = HashSet::new();
                collect_assigned_vars(body, &mut nested);
                if nested.contains(var) {
                    return None;
                }
            }
            Stmt::Return { value: Some(v), .. } => {
                let mut nested = HashSet::new();
                collect_assigned_vars_expr(v, &mut nested);
                if nested.contains(var) {
                    return None;
                }
            }
            _ => {}
        }
    }
    if let Some(t) = &blk.tail {
        let mut nested = HashSet::new();
        collect_assigned_vars_expr(t, &mut nested);
        if nested.contains(var) {
            return None;
        }
    }
    found
}

fn body_assigns(blk: &Block, var: &str) -> bool {
    let mut assigned = HashSet::new();
    collect_assigned_vars(blk, &mut assigned);
    assigned.contains(var)
}

fn body_strictly_increments_by(blk: &Block, var: &str) -> Option<i128> {
    let rhs = sole_top_level_assign(blk, var)?;
    if let Expr::Bin { op: BinOp::Add, left, right, .. } = rhs {
        if matches!(left.as_ref(), Expr::Var(x, _) if x == var) {
            if let Expr::Int(k, _) = right.as_ref() {
                if *k > 0 {
                    return Some(*k);
                }
            }
        }
    }
    None
}

fn body_strictly_increments(blk: &Block, var: &str) -> bool {
    body_strictly_increments_by(blk, var).is_some()
}

fn body_strictly_decrements(blk: &Block, var: &str) -> bool {
    let Some(rhs) = sole_top_level_assign(blk, var) else {
        return false;
    };
    if let Expr::Bin { op: BinOp::Sub, left, right, .. } = rhs {
        if matches!(left.as_ref(), Expr::Var(x, _) if x == var) {
            if let Expr::Int(k, _) = right.as_ref() {
                return *k > 0;
            }
        }
    }
    false
}

/// Checks whether a `while` loop strictly progresses toward termination (P0 fix for `exp1`).
fn verify_loop_terminates(cond: &Expr, body: &Block, decreases: Option<&Expr>, overflow_wrap: bool) -> bool {
    // Pattern 1: `while i < bound` (or `<=` when non-wrapping) where `i` strictly increases unconditionally
    if let Expr::Bin { op, left, right, .. } = cond {
        if matches!(op, BinOp::Lt | BinOp::Le) {
            if *op == BinOp::Le && overflow_wrap {
                return false;
            }
            if let Expr::Var(counter, _) = left.as_ref() {
                let bound_unchanged = match right.as_ref() {
                    Expr::Var(bv, _) => !body_assigns(body, bv),
                    Expr::Len { obj, .. } => expr_sym_key(obj).map(|k| !body_assigns(body, &k)).unwrap_or(true),
                    Expr::Int(_, _) => true,
                    _ => false,
                };
                if bound_unchanged && body_strictly_increments(body, counter) {
                    return true;
                }
            }
        }
    }
    // Pattern 2: `while n > 0` where `n` strictly decreases unconditionally
    if let Expr::Bin { op: BinOp::Gt | BinOp::Ge, left, right, .. } = cond {
        if let (Expr::Var(counter, _), Expr::Int(c, _)) = (left.as_ref(), right.as_ref()) {
            if *c >= 0 && body_strictly_decrements(body, counter) {
                if !overflow_wrap || *c > 0 {
                    return true;
                }
            }
        }
    }
    // Pattern 3: explicit `decreases { v }` where `v` is lower-bounded by `cond` and strictly decreases
    if let Some(Expr::Var(dv, _)) = decreases {
        let lower_bounded = match cond {
            Expr::Bin { op: BinOp::Gt, left, right, .. } => {
                matches!(left.as_ref(), Expr::Var(x, _) if x == dv) && matches!(right.as_ref(), Expr::Int(c, _) if *c >= 0)
            }
            Expr::Bin { op: BinOp::Ge, left, right, .. } if !overflow_wrap => {
                matches!(left.as_ref(), Expr::Var(x, _) if x == dv) && matches!(right.as_ref(), Expr::Int(c, _) if *c >= 0)
            }
            _ => false,
        };
        return lower_bounded && body_strictly_decrements(body, dv);
    }
    false
}

fn check_block_prove<'a>(
    blk: &'a Block,
    f: &FnDecl,
    facts: &mut FactState,
    cert: &mut ProofCert,
    fn_had_wrap: &mut bool,
    diags: &mut Vec<Diagnostic>,
) -> Option<&'a Expr> {
    for stmt in &blk.stmts {
        match stmt {
            Stmt::Let { name, ty, value, .. } => {
                check_expr_prove(value, f, facts, cert, fn_had_wrap, diags);
                if ty.as_ref().map(|t| t.is_f64()).unwrap_or(false) || is_float_expr(value, facts) {
                    facts.f64_vars.insert(name.clone());
                } else {
                    facts.f64_vars.remove(name);
                }
                if let Some(TypeExpr::Named(sn)) = ty {
                    facts.var_struct.insert(name.clone(), sn.clone());
                } else if let Expr::StructLit { name: sn, .. } = value {
                    facts.var_struct.insert(name.clone(), sn.clone());
                }
                if let Expr::Len { obj, .. } = value {
                    if let Some(arr) = expr_sym_key(obj) {
                        facts.len_aliases.insert(name.clone(), arr.clone());
                        facts.intervals.insert(name.clone(), Interval::NON_NEG);
                        facts.le_facts.insert((name.clone(), format!("{}.len", arr)));
                        facts.le_facts.insert((format!("{}.len", arr), name.clone()));
                    }
                } else {
                    let iv = facts.eval_interval_exact(value);
                    let clamped = if iv.fits_i64() { iv } else { Interval::ANY_I64 };
                    facts.intervals.insert(name.clone(), clamped);
                }
            }
            Stmt::Assign { target, value, .. } => {
                check_expr_prove(value, f, facts, cert, fn_had_wrap, diags);
                match target {
                    AssignTarget::Var(v) => {
                        let iv = facts.eval_interval_exact(value);
                        // Preserve non-negativity across `x = expr % 2^k` and `x = expr & mask`!
                        let keep_nonneg = matches!(
                            value,
                            Expr::Bin { op: BinOp::Add, left, right, .. }
                                if matches!(left.as_ref(), Expr::Var(x, _) if x == v)
                                    && facts.eval_interval_exact(right).lo >= 0
                        ) && facts.get_interval(v).lo >= 0;
                        facts.invalidate_var(v);
                        if iv.lo >= 0 && iv.fits_i64() {
                            facts.intervals.insert(v.clone(), iv);
                        } else if keep_nonneg {
                            facts.intervals.insert(v.clone(), Interval::NON_NEG);
                        } else if iv.fits_i64() {
                            facts.intervals.insert(v.clone(), iv);
                        } else {
                            facts.intervals.insert(v.clone(), Interval::ANY_I64);
                        }
                    }
                    AssignTarget::Index(arr, idx) => {
                        check_index_site(arr, idx, f, facts, cert, diags, idx.span());
                    }
                    AssignTarget::Field(_, _) => {}
                }
            }
            Stmt::Return { value: Some(v), span } => {
                check_expr_prove(v, f, facts, cert, fn_had_wrap, diags);
                // P0 fix (`exp12`): EVERY early return MUST satisfy `ensures`!
                if f.tier >= VerifyTier::Contracted {
                    for ens in &f.ensures {
                        if !check_ensures(ens, Some(v), facts) {
                            diags.push(Diagnostic::err(
                                "E_EARLY_RETURN_ENSURES",
                                "prover",
                                format!(
                                    "early return in {} function '{}' violates `ensures` contract",
                                    f.tier.as_str(),
                                    f.name
                                ),
                                *span,
                            ));
                        }
                    }
                }
            }
            Stmt::Provide { body, .. } => {
                let _ = check_block_prove(body, f, facts, cert, fn_had_wrap, diags);
            }
            Stmt::Expr { expr, .. } => {
                check_expr_prove(expr, f, facts, cert, fn_had_wrap, diags);
            }
            _ => {}
        }
    }
    if let Some(tail) = &blk.tail {
        check_expr_prove(tail, f, facts, cert, fn_had_wrap, diags);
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
        let iv = facts.eval_interval_exact(idx);
        let lv = facts.intervals.get(&format!("{}.len", arr_key)).copied().unwrap_or(Interval::NON_NEG);
        let sym = if expr_sym_key(idx).map(|k| facts.proves_lt(&k, &format!("{}.len", arr_key))).unwrap_or(false) { 1 } else { 0 };
        cert.witnesses.push(format!("BOUNDS_OK {} {}:{} {} {} {} {}", f.name, span.line, span.col, iv.lo, iv.hi, lv.lo, sym));
    } else if f.tier >= VerifyTier::Sealed {
        diags.push(
            Diagnostic::err(
                "E_BOUNDS_UNPROVED",
                "prover",
                format!("sealed function '{}' indexes '{}' without proving 0 <= index < {}.len", f.name, arr_key, arr_key),
                span,
            )
            .with_hint(format!("Guard with `if i < {}.len` / `while i < {}.len` / `for i in 0..{}.len` or add `requires {{ i >= 0 && i < {}.len }}`.", arr_key, arr_key, arr_key, arr_key)),
        );
    }
}

fn check_expr_prove(
    expr: &Expr,
    f: &FnDecl,
    facts: &mut FactState,
    cert: &mut ProofCert,
    fn_had_wrap: &mut bool,
    diags: &mut Vec<Diagnostic>,
) {
    match expr {
        Expr::Index { obj, idx, span } => {
            check_expr_prove(obj, f, facts, cert, fn_had_wrap, diags);
            check_expr_prove(idx, f, facts, cert, fn_had_wrap, diags);
            if let Some(arr_key) = expr_sym_key(obj) {
                check_index_site(&arr_key, idx, f, facts, cert, diags, *span);
            }
        }
        Expr::SliceRange { obj, start, end, span } => {
            check_expr_prove(obj, f, facts, cert, fn_had_wrap, diags);
            check_expr_prove(start, f, facts, cert, fn_had_wrap, diags);
            check_expr_prove(end, f, facts, cert, fn_had_wrap, diags);
            if let Some(arr_key) = expr_sym_key(obj) {
                cert.total_index_sites += 1;
                let s_iv = facts.eval_interval_exact(start);
                let e_iv = facts.eval_interval_exact(end);
                let lo_ok = s_iv.lo >= 0;
                let ord_ok = s_iv.hi <= e_iv.lo
                    || matches!((expr_sym_key(start), expr_sym_key(end)), (Some(sk), Some(ek)) if facts.le_facts.contains(&(sk.clone(), ek.clone())));
                let len_key = format!("{}.len", arr_key);
                let hi_ok = e_iv.hi <= facts.intervals.get(&len_key).copied().unwrap_or(Interval::NON_NEG).lo
                    || expr_sym_key(end).map(|ek| facts.le_facts.contains(&(ek, len_key.clone()))).unwrap_or(false);
                if lo_ok && ord_ok && hi_ok {
                    cert.elided_bounds_checks.insert((span.line, span.col));
                } else if f.tier >= VerifyTier::Sealed {
                    diags.push(Diagnostic::err(
                        "E_BOUNDS_UNPROVED",
                        "prover",
                        format!("sealed function '{}' slices '{}' without proving 0 <= start <= end <= {}.len", f.name, arr_key, arr_key),
                        *span,
                    ));
                }
            }
        }
        Expr::Bin { op: BinOp::Div | BinOp::Mod, left, right, span } => {
            check_expr_prove(left, f, facts, cert, fn_had_wrap, diags);
            check_expr_prove(right, f, facts, cert, fn_had_wrap, diags);
            if is_float_expr(left, facts) || is_float_expr(right, facts) {
                return;
            }
            let liv = facts.eval_interval_exact(left);
            let riv = facts.eval_interval_exact(right);
            if liv.lo >= 0 && liv.fits_i64() {
                cert.non_neg_lhs_sites.insert((span.line, span.col));
                if let Expr::Int(k, _) = right.as_ref() {
                    if *k > 1 && *k <= (1i128 << 62) && (*k & (*k - 1)) == 0 {
                        cert.witnesses.push(format!("NON_NEG_MOD {} {}:{} {} {} {}", f.name, span.line, span.col, liv.lo, liv.hi, k));
                    }
                }
            }
            let nonzero = riv.lo > 0 || riv.hi < 0;
            // P0 fix (`exp2`): check INT64_MIN / -1 overflow trap!
            let no_min_neg1 = riv.lo > -1 || riv.hi < -1 || liv.lo > i64::MIN as i128;
            if nonzero && no_min_neg1 {
                cert.proved_div_sites.insert((span.line, span.col));
                cert.witnesses.push(format!("DIV_SAFE {} {}:{} {} {} {} {}", f.name, span.line, span.col, liv.lo, liv.hi, riv.lo, riv.hi));
            } else if !nonzero && f.tier >= VerifyTier::Sealed {
                diags.push(Diagnostic::err(
                    "E_DIV_ZERO_UNPROVED",
                    "prover",
                    format!("sealed function '{}' divides without proving divisor != 0", f.name),
                    *span,
                ));
            } else if nonzero && !no_min_neg1 && f.tier >= VerifyTier::Sealed {
                diags.push(
                    Diagnostic::err(
                        "E_DIV_OVERFLOW_UNPROVED",
                        "prover",
                        format!("sealed function '{}' divides without ruling out INT64_MIN / -1 overflow", f.name),
                        *span,
                    )
                    .with_hint("Require `b > 0`, `b < -1`, or `a > -9223372036854775807`."),
                );
            }
        }
        Expr::Bin { op: BinOp::Add | BinOp::Sub | BinOp::Mul, left, right, span } => {
            check_expr_prove(left, f, facts, cert, fn_had_wrap, diags);
            check_expr_prove(right, f, facts, cert, fn_had_wrap, diags);
            if is_float_expr(left, facts) || is_float_expr(right, facts) {
                return;
            }
            let iv = facts.eval_interval_exact(expr);
            if iv.fits_i64() {
                cert.no_wrap_sites.insert((span.line, span.col));
                cert.witnesses.push(format!("NO_WRAP {} {}:{} {} {}", f.name, span.line, span.col, iv.lo, iv.hi));
            } else {
                *fn_had_wrap = true;
                if f.tier >= VerifyTier::Sealed && !f.overflow_wrap {
                    diags.push(
                        Diagnostic::err(
                            "E_OVERFLOW_UNPROVED",
                            "prover",
                            format!(
                                "sealed function '{}' may overflow i64 (computed range [{}, {}])",
                                f.name, iv.lo, iv.hi
                            ),
                            *span,
                        )
                        .with_hint("Bound inputs with `requires { ... }` or opt into explicit two's-complement `@overflow(wrap)`."),
                    );
                }
            }
        }
        Expr::Bin { left, right, .. } => {
            check_expr_prove(left, f, facts, cert, fn_had_wrap, diags);
            check_expr_prove(right, f, facts, cert, fn_had_wrap, diags);
        }
        Expr::If { cond, then_blk, else_blk, .. } => {
            check_expr_prove(cond, f, facts, cert, fn_had_wrap, diags);
            let mut tf = facts.clone();
            tf.assume_expr(cond);
            let _ = check_block_prove(then_blk, f, &mut tf, cert, fn_had_wrap, diags);
            let mut ef = facts.clone();
            ef.assume_negated_expr(cond);
            if let Some(eb) = else_blk {
                let _ = check_block_prove(eb, f, &mut ef, cert, fn_had_wrap, diags);
            }
            let f64_keep = facts.f64_vars.clone();
            let vs_keep = facts.var_struct.clone();
            let sf_keep = facts.struct_f64_fields.clone();
            let efv_keep = facts.enum_f64_variants.clone();
            *facts = tf.join(&ef);
            facts.f64_vars = f64_keep;
            facts.var_struct = vs_keep;
            facts.struct_f64_fields = sf_keep;
            facts.enum_f64_variants = efv_keep;
        }
        Expr::ForRange { var, start, end, body, .. } => {
            check_expr_prove(start, f, facts, cert, fn_had_wrap, diags);
            check_expr_prove(end, f, facts, cert, fn_had_wrap, diags);
            let s_iv = facts.eval_interval_exact(start);
            let e_iv = facts.eval_interval_exact(end);
            let mut mutated = HashSet::new();
            collect_assigned_vars(body, &mut mutated);
            let mut bf = facts.clone();
            for v in &mutated {
                bf.invalidate_var(v);
            }
            let hi = if e_iv.hi > i128::MIN { e_iv.hi - 1 } else { e_iv.hi };
            bf.intervals.insert(var.clone(), Interval { lo: s_iv.lo, hi });
            if let Some(ek) = expr_sym_key(end) {
                bf.lt_facts.insert((var.clone(), ek.clone()));
                bf.le_facts.insert((var.clone(), ek.clone()));
                if let Some(arr) = bf.len_aliases.get(&ek).cloned() {
                    bf.lt_facts.insert((var.clone(), format!("{}.len", arr)));
                }
            }
            let _ = check_block_prove(body, f, &mut bf, cert, fn_had_wrap, diags);
            for v in &mutated {
                facts.invalidate_var(v);
            }
        }
        Expr::While { cond, decreases, body, span } => {
            // P0 fix (`exp1`): total functions MUST prove loop termination!
            if f.is_total && !verify_loop_terminates(cond, body, decreases.as_deref(), f.overflow_wrap) {
                diags.push(
                    Diagnostic::err(
                        "E_NON_DECREASING_LOOP",
                        "prover",
                        format!("total function '{}' contains a loop without a proved termination measure", f.name),
                        *span,
                    )
                    .with_hint("Use a strictly increasing counter bounded by an unchanged limit, or add `decreases { expr }`."),
                );
            }
            check_expr_prove(cond, f, facts, cert, fn_had_wrap, diags);

            // Recursively gather ALL variables mutated anywhere inside the loop body.
            let mut mutated = HashSet::new();
            collect_assigned_vars(body, &mut mutated);

            // Build inductive loop-invariant candidates (base case holds on entry):
            // 1. Monotonic non-negative counter `i = i + k` (k > 0) -> candidate `[0, i64::MAX]`
            // 2. Bitmask reduction `x = expr & m` (0 <= m <= i64::MAX) -> candidate `[0, m]`
            // 3. Modulo reduction `x = expr % k` (k > 0) -> candidate `[0, k-1]` (if `expr` stays in `[0, i64::MAX]`)
            enum InvKind<'a> {
                Counter(&'a Expr),
                BitMask,
                ModLhs(&'a Expr),
            }
            let mut cands: HashMap<String, (Interval, InvKind<'_>)> = HashMap::new();
            for v in &mutated {
                let init_iv = facts.get_interval(v);
                let Some(rhs) = sole_top_level_assign(body, v) else {
                    continue;
                };
                if init_iv.lo >= 0 && body_strictly_increments_by(body, v).is_some() {
                    cands.insert(v.clone(), (Interval::NON_NEG, InvKind::Counter(rhs)));
                } else if let Expr::Bin { op: BinOp::BitAnd, right, .. } = rhs {
                    if let Expr::Int(m, _) = right.as_ref() {
                        if *m >= 0 && *m <= i64::MAX as i128 && init_iv.lo >= 0 && init_iv.hi <= *m {
                            cands.insert(v.clone(), (Interval { lo: 0, hi: *m }, InvKind::BitMask));
                        }
                    }
                } else if let Expr::Bin { op: BinOp::Mod, left, right, .. } = rhs {
                    if let Expr::Int(k, _) = right.as_ref() {
                        if *k > 0 && init_iv.lo >= 0 && init_iv.hi <= *k - 1 {
                            cands.insert(v.clone(), (Interval { lo: 0, hi: *k - 1 }, InvKind::ModLhs(left.as_ref())));
                        }
                    }
                }
            }

            // Greatest-fixpoint check: drop any candidate whose inductive step does not verify!
            loop {
                let mut trial = facts.clone();
                for v in &mutated {
                    trial.invalidate_var(v);
                }
                for (v, (iv, _)) in &cands {
                    trial.intervals.insert(v.clone(), *iv);
                }
                trial.assume_expr(cond);
                let mut drop_vars = Vec::new();
                for (v, (_, kind)) in &cands {
                    let ok = match kind {
                        InvKind::BitMask => true,
                        InvKind::Counter(rhs) => {
                            let step_iv = trial.eval_interval_exact(rhs);
                            step_iv.lo >= 0 && step_iv.fits_i64()
                        }
                        InvKind::ModLhs(lhs) => {
                            let lhs_iv = trial.eval_interval_exact(lhs);
                            lhs_iv.lo >= 0 && lhs_iv.fits_i64()
                        }
                    };
                    if !ok {
                        drop_vars.push(v.clone());
                    }
                }
                if drop_vars.is_empty() {
                    break;
                }
                for v in drop_vars {
                    cands.remove(&v);
                }
            }

            let mut bf = facts.clone();
            for v in &mutated {
                bf.invalidate_var(v);
            }
            for (v, (iv, _)) in &cands {
                bf.intervals.insert(v.clone(), *iv);
            }
            bf.assume_expr(cond);
            let _ = check_block_prove(body, f, &mut bf, cert, fn_had_wrap, diags);
            for v in &mutated {
                facts.invalidate_var(v);
                if let Some((iv, _)) = cands.get(v) {
                    facts.intervals.insert(v.clone(), *iv);
                }
            }
        }
        Expr::StructLit { fields, .. } => {
            for (_, fe) in fields {
                check_expr_prove(fe, f, facts, cert, fn_had_wrap, diags);
            }
        }
        Expr::EnumVariant { payload, .. } => {
            if let Some(p) = payload {
                check_expr_prove(p, f, facts, cert, fn_had_wrap, diags);
            }
        }
        Expr::Match { scrutinee, arms, .. } => {
            check_expr_prove(scrutinee, f, facts, cert, fn_had_wrap, diags);
            for a in arms {
                let mut af = facts.clone();
                if let Pattern::Variant { enum_name: Some(en), name, binding: Some(b) } = &a.pattern {
                    if af.enum_f64_variants.contains(&(en.clone(), name.clone())) {
                        af.f64_vars.insert(b.clone());
                    }
                }
                check_expr_prove(&a.body, f, &mut af, cert, fn_had_wrap, diags);
            }
        }
        Expr::Call { args, .. } => {
            for a in args {
                check_expr_prove(&a.expr, f, facts, cert, fn_had_wrap, diags);
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            check_expr_prove(receiver, f, facts, cert, fn_had_wrap, diags);
            for a in args {
                check_expr_prove(&a.expr, f, facts, cert, fn_had_wrap, diags);
            }
        }
        Expr::Block(b, _) => {
            let _ = check_block_prove(b, f, facts, cert, fn_had_wrap, diags);
        }
        Expr::Try { body, catch_body, .. } => {
            let _ = check_block_prove(body, f, facts, cert, fn_had_wrap, diags);
            if let Some(cb) = catch_body {
                let _ = check_block_prove(cb, f, facts, cert, fn_had_wrap, diags);
            }
        }
        Expr::ArrayLit(es, _) => {
            for e in es {
                check_expr_prove(e, f, facts, cert, fn_had_wrap, diags);
            }
        }
        Expr::Un { expr: e, .. } | Expr::Move(e, _) | Expr::View(e, _) | Expr::Len { obj: e, .. } | Expr::Field { obj: e, .. } => {
            check_expr_prove(e, f, facts, cert, fn_had_wrap, diags);
        }
        _ => {}
    }
}
