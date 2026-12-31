use crate::ast::*;
use std::collections::{BTreeMap, HashMap};

/// Zero-dependency, Proof-Producing E-Graph Equality Saturation Optimizer (RVSDG/egglog-inspired).
/// Eliminates the classical phase-ordering problem in sequential optimizers (LLVM, GCC, MiterOpt v0.1)
/// AND records a verifiable rewrite proof trace for every applied algebraic equivalence.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ENode {
    Int(i128),
    Var(String),
    Add(usize, usize),
    Sub(usize, usize),
    Mul(usize, usize),
    Div(usize, usize),
    Shl(usize, usize),
    Neg(usize),
}

#[derive(Debug, Clone)]
pub struct ProofStep {
    pub rule: &'static str,
    pub before: String,
    pub after: String,
}

pub struct EGraph {
    parent: Vec<usize>,
    classes: Vec<Vec<ENode>>,
    memo: HashMap<ENode, usize>,
    pub proof_log: Vec<ProofStep>,
}

impl EGraph {
    pub fn new() -> Self {
        Self {
            parent: Vec::new(),
            classes: Vec::new(),
            memo: HashMap::new(),
            proof_log: Vec::new(),
        }
    }

    pub fn find(&mut self, mut id: usize) -> usize {
        while self.parent[id] != id {
            let gp = self.parent[self.parent[id]];
            self.parent[id] = gp;
            id = gp;
        }
        id
    }

    pub fn add(&mut self, node: ENode) -> usize {
        let canon = self.canonicalize(node);
        if let Some(&id) = self.memo.get(&canon) {
            return self.find(id);
        }
        let id = self.parent.len();
        self.parent.push(id);
        self.classes.push(vec![canon.clone()]);
        self.memo.insert(canon, id);
        id
    }

    fn canonicalize(&mut self, node: ENode) -> ENode {
        match node {
            ENode::Add(a, b) => ENode::Add(self.find(a), self.find(b)),
            ENode::Sub(a, b) => ENode::Sub(self.find(a), self.find(b)),
            ENode::Mul(a, b) => ENode::Mul(self.find(a), self.find(b)),
            ENode::Div(a, b) => ENode::Div(self.find(a), self.find(b)),
            ENode::Shl(a, b) => ENode::Shl(self.find(a), self.find(b)),
            ENode::Neg(a) => ENode::Neg(self.find(a)),
            leaf => leaf,
        }
    }

    pub fn union(&mut self, a: usize, b: usize, rule: &'static str) -> bool {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra == rb {
            return false;
        }
        let before = self.extract_str(ra);
        let after = self.extract_str(rb);
        self.parent[rb] = ra;
        let moved = std::mem::take(&mut self.classes[rb]);
        for n in moved {
            if !self.classes[ra].contains(&n) {
                self.classes[ra].push(n);
            }
        }
        self.proof_log.push(ProofStep { rule, before, after });
        true
    }

    pub fn add_expr(&mut self, e: &Expr) -> Option<usize> {
        match e {
            Expr::Int(v, _) => Some(self.add(ENode::Int(*v))),
            Expr::Var(n, _) => Some(self.add(ENode::Var(n.clone()))),
            Expr::Un { op: UnOp::Neg, expr, .. } => {
                let a = self.add_expr(expr)?;
                Some(self.add(ENode::Neg(a)))
            }
            Expr::Bin { op, left, right, .. } => {
                let l = self.add_expr(left)?;
                let r = self.add_expr(right)?;
                let node = match op {
                    BinOp::Add => ENode::Add(l, r),
                    BinOp::Sub => ENode::Sub(l, r),
                    BinOp::Mul => ENode::Mul(l, r),
                    BinOp::Div => ENode::Div(l, r),
                    _ => return None,
                };
                Some(self.add(node))
            }
            _ => None,
        }
    }

    /// Runs equality saturation up to `max_iters` with sound algebraic & strength-reduction rules.
    /// When `no_wrap_proved` is true, unlocks `(x * c) / c => x` and distributive factoring
    /// that would be UNSOUND under silent integer overflow!
    pub fn saturate(&mut self, no_wrap_proved: bool, max_iters: usize) {
        for _ in 0..max_iters {
            let mut changed = false;
            let mut unions: Vec<(usize, usize, &'static str)> = Vec::new();
            let mut new_nodes: Vec<(usize, ENode, &'static str)> = Vec::new();

            let n_classes = self.classes.len();
            let mut int_vals: HashMap<usize, i128> = HashMap::new();
            for cid in 0..n_classes {
                let root = self.find(cid);
                for node in &self.classes[cid] {
                    if let ENode::Int(v) = node {
                        int_vals.insert(root, *v);
                    }
                }
            }

            for cid in 0..n_classes {
                let root = self.find(cid);
                let snapshot = self.classes[cid].clone();
                for node in snapshot {
                    match node {
                        ENode::Add(a, b) => {
                            let (ra, rb) = (self.find(a), self.find(b));
                            if int_vals.get(&rb) == Some(&0) {
                                unions.push((root, ra, "add_zero_r: x + 0 == x"));
                            } else if int_vals.get(&ra) == Some(&0) {
                                unions.push((root, rb, "add_zero_l: 0 + x == x"));
                            } else if let (Some(&va), Some(&vb)) = (int_vals.get(&ra), int_vals.get(&rb)) {
                                if let Some(s) = va.checked_add(vb) {
                                    new_nodes.push((root, ENode::Int(s), "const_fold_add"));
                                }
                            }
                            // Distributive factoring: (a*b) + (a*c) == a * (b + c)
                            if no_wrap_proved {
                                let an = self.classes[ra].clone();
                                let bn = self.classes[rb].clone();
                                for x in &an {
                                    for y in &bn {
                                        if let (ENode::Mul(x1, x2), ENode::Mul(y1, y2)) = (x, y) {
                                            if self.find(*x1) == self.find(*y1) {
                                                let sum_bc = self.add(ENode::Add(*x2, *y2));
                                                new_nodes.push((root, ENode::Mul(*x1, sum_bc), "factor_distributive_l"));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        ENode::Sub(a, b) => {
                            let (ra, rb) = (self.find(a), self.find(b));
                            if ra == rb {
                                new_nodes.push((root, ENode::Int(0), "sub_self: x - x == 0"));
                            } else if int_vals.get(&rb) == Some(&0) {
                                unions.push((root, ra, "sub_zero: x - 0 == x"));
                            } else if let (Some(&va), Some(&vb)) = (int_vals.get(&ra), int_vals.get(&rb)) {
                                if let Some(s) = va.checked_sub(vb) {
                                    new_nodes.push((root, ENode::Int(s), "const_fold_sub"));
                                }
                            }
                        }
                        ENode::Mul(a, b) => {
                            let (ra, rb) = (self.find(a), self.find(b));
                            if int_vals.get(&rb) == Some(&0) || int_vals.get(&ra) == Some(&0) {
                                new_nodes.push((root, ENode::Int(0), "mul_zero: x * 0 == 0"));
                            } else if int_vals.get(&rb) == Some(&1) {
                                unions.push((root, ra, "mul_one_r: x * 1 == x"));
                            } else if int_vals.get(&ra) == Some(&1) {
                                unions.push((root, rb, "mul_one_l: 1 * x == x"));
                            } else if let Some(&k) = int_vals.get(&rb) {
                                if k > 1 && (k & (k - 1)) == 0 {
                                    let sh = k.trailing_zeros() as i128;
                                    let sh_id = self.add(ENode::Int(sh));
                                    new_nodes.push((root, ENode::Shl(ra, sh_id), "strength_reduce_mul_pow2"));
                                } else if let Some(&va) = int_vals.get(&ra) {
                                    if let Some(p) = va.checked_mul(k) {
                                        new_nodes.push((root, ENode::Int(p), "const_fold_mul"));
                                    }
                                }
                            }
                        }
                        ENode::Div(a, b) => {
                            let (ra, rb) = (self.find(a), self.find(b));
                            if int_vals.get(&rb) == Some(&1) {
                                unions.push((root, ra, "div_one: x / 1 == x"));
                            } else if no_wrap_proved {
                                if let Some(&k) = int_vals.get(&rb) {
                                    if k != 0 {
                                        let an = self.classes[ra].clone();
                                        for inner in an {
                                            if let ENode::Mul(x, c) = inner {
                                                if int_vals.get(&self.find(c)) == Some(&k) {
                                                    unions.push((root, x, "cancel_mul_div [proof: no_wrap]"));
                                                }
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

            for (root, node, rule) in new_nodes {
                let nid = self.add(node);
                if self.union(root, nid, rule) {
                    changed = true;
                }
            }
            for (a, b, rule) in unions {
                if self.union(a, b, rule) {
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    fn node_cost(n: &ENode) -> usize {
        match n {
            ENode::Int(_) => 1,
            ENode::Var(_) => 2,
            ENode::Shl(_, _) => 3,
            ENode::Add(_, _) | ENode::Sub(_, _) | ENode::Neg(_) => 4,
            ENode::Mul(_, _) => 8,
            ENode::Div(_, _) => 24,
        }
    }

    /// Global minimum-cost extraction across the saturated e-graph (cost model: Int=1, Var=2, Shl=3, Add/Sub=4, Mul=8, Div=24).
    pub fn extract(&mut self, root_id: usize) -> (usize, String) {
        let mut best: BTreeMap<usize, (usize, String)> = BTreeMap::new();
        for _ in 0..self.classes.len() + 2 {
            let mut updated = false;
            for cid in 0..self.classes.len() {
                let r = self.find(cid);
                let nodes = self.classes[r].clone();
                for n in nodes {
                    let candidate = match &n {
                        ENode::Int(v) => Some((Self::node_cost(&n), format!("{}", v))),
                        ENode::Var(s) => Some((Self::node_cost(&n), s.clone())),
                        ENode::Neg(a) => {
                            let ra = self.find(*a);
                            best.get(&ra).map(|(c, s)| (Self::node_cost(&n) + c, format!("(-{})", s)))
                        }
                        ENode::Add(a, b) | ENode::Sub(a, b) | ENode::Mul(a, b) | ENode::Div(a, b) | ENode::Shl(a, b) => {
                            let (ra, rb) = (self.find(*a), self.find(*b));
                            let op = match n {
                                ENode::Add(_, _) => "+",
                                ENode::Sub(_, _) => "-",
                                ENode::Mul(_, _) => "*",
                                ENode::Div(_, _) => "/",
                                ENode::Shl(_, _) => "<<",
                                _ => unreachable!(),
                            };
                            match (best.get(&ra), best.get(&rb)) {
                                (Some((ca, sa)), Some((cb, sb))) => {
                                    Some((Self::node_cost(&n) + ca + cb, format!("({} {} {})", sa, op, sb)))
                                }
                                _ => None,
                            }
                        }
                    };
                    if let Some((cost, expr_s)) = candidate {
                        if best.get(&r).map(|(bc, _)| cost < *bc).unwrap_or(true) {
                            best.insert(r, (cost, expr_s));
                            updated = true;
                        }
                    }
                }
            }
            if !updated {
                break;
            }
        }
        let rr = self.find(root_id);
        best.get(&rr).cloned().unwrap_or((999, "?".into()))
    }

    fn extract_str(&mut self, id: usize) -> String {
        let mut visited = std::collections::HashSet::new();
        self.extract_str_inner(id, 0, &mut visited)
    }

    fn extract_str_inner(&mut self, id: usize, depth: usize, visited: &mut std::collections::HashSet<usize>) -> String {
        let r = self.find(id);
        if depth > 6 || !visited.insert(r) {
            return format!("e{}", r);
        }
        // Prefer leaf nodes first to avoid cycles in pretty proof logs
        let pick = self.classes[r]
            .iter()
            .find(|n| matches!(n, ENode::Int(_) | ENode::Var(_)))
            .or_else(|| self.classes[r].first())
            .cloned();
        let res = match pick {
            Some(ENode::Int(v)) => format!("{}", v),
            Some(ENode::Var(s)) => s,
            Some(ENode::Add(a, b)) => format!("({} + {})", self.extract_str_inner(a, depth + 1, visited), self.extract_str_inner(b, depth + 1, visited)),
            Some(ENode::Sub(a, b)) => format!("({} - {})", self.extract_str_inner(a, depth + 1, visited), self.extract_str_inner(b, depth + 1, visited)),
            Some(ENode::Mul(a, b)) => format!("({} * {})", self.extract_str_inner(a, depth + 1, visited), self.extract_str_inner(b, depth + 1, visited)),
            Some(ENode::Div(a, b)) => format!("({} / {})", self.extract_str_inner(a, depth + 1, visited), self.extract_str_inner(b, depth + 1, visited)),
            Some(ENode::Shl(a, b)) => format!("({} << {})", self.extract_str_inner(a, depth + 1, visited), self.extract_str_inner(b, depth + 1, visited)),
            Some(ENode::Neg(a)) => format!("(-{})", self.extract_str_inner(a, depth + 1, visited)),
            None => "?".into(),
        };
        visited.remove(&r);
        res
    }
}

pub fn optimize_report(prog: &Program) -> String {
    let mut out = String::new();
    for f in &prog.funcs {
        if let Some(tail) = &f.body.tail {
            let mut eg = EGraph::new();
            if let Some(root) = eg.add_expr(tail) {
                let (before_cost, before_expr) = eg.extract(root);
                let no_wrap_proved = f.tier >= VerifyTier::Contracted && f.is_total;
                eg.saturate(no_wrap_proved, 6);
                let (after_cost, after_expr) = eg.extract(root);
                out.push_str(&format!("fn {} (no_wrap_proved={}):\n", f.name, no_wrap_proved));
                out.push_str(&format!("  before [cost {:>2}]: {}\n", before_cost, before_expr));
                out.push_str(&format!("  after  [cost {:>2}]: {}\n", after_cost, after_expr));
                if !eg.proof_log.is_empty() {
                    out.push_str("  proof_certificate:\n");
                    for step in &eg.proof_log {
                        out.push_str(&format!("    - {}  ({} == {})\n", step.rule, step.before, step.after));
                    }
                }
            }
        }
    }
    out
}
