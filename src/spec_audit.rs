use crate::ast::*;
use crate::prover;

/// Specification Adequacy Mutation Auditor (solves Dec 2026 "specification gaming" problem!).
/// Mutates every contracted function's body with realistic faults (+1/-1 off-by-one,
/// operator flips `+`<->`-`, `*`<->`+`, `/`<->`*`, boundary shifts `<`<->`<=`)
/// and asks the prover whether the function's `ensures` contracts KILL each mutant.
/// A surviving mutant reveals a WEAK or UNDER-SPECIFIED contract where an AI agent
/// could satisfy the proof checker while introducing a silent bug!
#[derive(Debug, Clone)]
pub struct SpecAuditReport {
    pub fn_name: String,
    pub mutants_tested: usize,
    pub mutants_killed: usize,
    pub survivors: Vec<String>,
}

impl SpecAuditReport {
    pub fn score_pct(&self) -> f64 {
        if self.mutants_tested == 0 {
            100.0
        } else {
            (self.mutants_killed as f64 / self.mutants_tested as f64) * 100.0
        }
    }
}

pub fn audit_specs(prog: &Program) -> Vec<SpecAuditReport> {
    let mut reports = Vec::new();
    for f in &prog.funcs {
        if f.ensures.is_empty() {
            continue;
        }
        let mut mutants: Vec<(String, Expr)> = Vec::new();
        if let Some(tail) = &f.body.tail {
            generate_expr_mutants(tail, &mut mutants);
        }
        let mut killed = 0;
        let mut survivors = Vec::new();

        for (desc, mutated_tail) in &mutants {
            let mut mfn = f.clone();
            mfn.tier = VerifyTier::Contracted;
            mfn.body.tail = Some(Box::new(mutated_tail.clone()));
            let mprog = Program {
                imports: Vec::new(),
                consts: prog.consts.clone(),
                structs: prog.structs.clone(),
                enums: prog.enums.clone(),
                services: prog.services.clone(),
                externs: prog.externs.clone(),
                funcs: vec![mfn],
            };
            let (_cert, diags) = prover::prove_program(&mprog);
            if !diags.is_empty() {
                killed += 1;
            } else {
                survivors.push(desc.clone());
            }
        }

        reports.push(SpecAuditReport {
            fn_name: f.name.clone(),
            mutants_tested: mutants.len(),
            mutants_killed: killed,
            survivors,
        });
    }
    reports
}

fn generate_expr_mutants(e: &Expr, out: &mut Vec<(String, Expr)>) {
    match e {
        Expr::Int(v, sp) => {
            out.push((format!("literal {} -> {}", v, v + 1), Expr::Int(v + 1, *sp)));
            out.push((format!("literal {} -> {}", v, v - 1), Expr::Int(v - 1, *sp)));
            if *v != 0 {
                out.push((format!("literal {} -> 0", v), Expr::Int(0, *sp)));
            }
        }
        Expr::Var(n, sp) => {
            out.push((format!("return {} -> ({} - 1)", n, n), Expr::Bin {
                op: BinOp::Sub,
                left: Box::new(Expr::Var(n.clone(), *sp)),
                right: Box::new(Expr::Int(1, *sp)),
                span: *sp,
            }));
            out.push((format!("return {} -> 0", n), Expr::Int(0, *sp)));
        }
        Expr::Bin { op, left, right, span } => {
            let flips: &[BinOp] = match op {
                BinOp::Add => &[BinOp::Sub, BinOp::Mul],
                BinOp::Sub => &[BinOp::Add],
                BinOp::Mul => &[BinOp::Add, BinOp::Div],
                BinOp::Div => &[BinOp::Mul],
                BinOp::Lt => &[BinOp::Le],
                BinOp::Le => &[BinOp::Lt],
                BinOp::Gt => &[BinOp::Ge],
                BinOp::Ge => &[BinOp::Gt],
                _ => &[],
            };
            for &nop in flips {
                out.push((
                    format!("operator {:?} -> {:?}", op, nop),
                    Expr::Bin { op: nop, left: left.clone(), right: right.clone(), span: *span },
                ));
            }
            // Off-by-one on RHS constant
            if let Expr::Int(c, csp) = right.as_ref() {
                out.push((
                    format!("rhs constant {} -> {}", c, c - 1),
                    Expr::Bin {
                        op: *op,
                        left: left.clone(),
                        right: Box::new(Expr::Int(c - 1, *csp)),
                        span: *span,
                    },
                ));
                out.push((
                    format!("rhs constant {} -> {}", c, c + 1),
                    Expr::Bin {
                        op: *op,
                        left: left.clone(),
                        right: Box::new(Expr::Int(c + 1, *csp)),
                        span: *span,
                    },
                ));
            }
        }
        _ => {}
    }
}
