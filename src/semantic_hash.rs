use crate::ast::*;
use crate::cache::Sha256;
use std::collections::HashMap;

/// Unison-inspired Alpha-Equivalent Semantic AST Hasher!
/// Renaming local variables or parameters (e.g., `acc` -> `total_sum`, `x` -> `value`)
/// produces the EXACT SAME 256-bit semantic hash via canonical De Bruijn indices!
/// Result: cosmetic refactors NEVER invalidate compiled binaries, caches, or proofs!
pub fn semantic_fn_hash(f: &FnDecl) -> String {
    let mut h = Sha256::new();
    h.update_framed(0xA0, b"miter.semantic_ast.v1");
    h.update_framed(0xA1, f.tier.as_str().as_bytes());
    h.update_framed(0xA2, &[f.is_pure as u8, f.is_total as u8]);
    h.update_framed(0xA3, f.ret.display().as_bytes());

    let mut scope: HashMap<String, usize> = HashMap::new();
    for (idx, p) in f.params.iter().enumerate() {
        scope.insert(p.name.clone(), idx);
        h.update_framed(0xA4, &[p.mode as u8]);
        h.update_framed(0xA5, p.ty.display().as_bytes());
    }
    let mut next_idx = f.params.len();
    for r in &f.requires {
        hash_expr(r, &mut scope, &mut next_idx, &mut h);
    }
    scope.insert("result".into(), usize::MAX);
    for e in &f.ensures {
        hash_expr(e, &mut scope, &mut next_idx, &mut h);
    }
    scope.remove("result");
    hash_block(&f.body, &mut scope, &mut next_idx, &mut h);
    h.finalize_hex()
}

fn hash_block(blk: &Block, scope: &mut HashMap<String, usize>, next: &mut usize, h: &mut Sha256) {
    h.update_framed(0xB0, &(blk.stmts.len() as u64).to_le_bytes());
    for s in &blk.stmts {
        match s {
            Stmt::Let { name, value, .. } => {
                h.update(&[0xB1]);
                hash_expr(value, scope, next, h);
                scope.insert(name.clone(), *next);
                *next += 1;
            }
            Stmt::Assign { target, value, .. } => {
                h.update(&[0xB2]);
                match target {
                    AssignTarget::Var(v) => {
                        let id = scope.get(v).copied().unwrap_or(usize::MAX - 1);
                        h.update_framed(0xB3, &id.to_le_bytes());
                    }
                    AssignTarget::Field(v, fld) => {
                        let id = scope.get(v).copied().unwrap_or(usize::MAX - 1);
                        h.update_framed(0xB4, &id.to_le_bytes());
                        h.update_framed(0xB5, fld.as_bytes());
                    }
                    AssignTarget::Index(v, idx) => {
                        let id = scope.get(v).copied().unwrap_or(usize::MAX - 1);
                        h.update_framed(0xB6, &id.to_le_bytes());
                        hash_expr(idx, scope, next, h);
                    }
                }
                hash_expr(value, scope, next, h);
            }
            Stmt::Return { value, .. } => {
                h.update(&[0xB7]);
                if let Some(v) = value {
                    hash_expr(v, scope, next, h);
                }
            }
            Stmt::Fail { err_name, .. } => h.update_framed(0xB8, err_name.as_bytes()),
            Stmt::Provide { services, body, .. } => {
                h.update(&[0xB9]);
                for sv in services {
                    h.update_framed(0xBA, sv.as_bytes());
                }
                hash_block(body, scope, next, h);
            }
            Stmt::Expr { expr, .. } => {
                h.update(&[0xBB]);
                hash_expr(expr, scope, next, h);
            }
        }
    }
    if let Some(t) = &blk.tail {
        h.update(&[0xBC]);
        hash_expr(t, scope, next, h);
    }
}

fn hash_expr(e: &Expr, scope: &mut HashMap<String, usize>, next: &mut usize, h: &mut Sha256) {
    match e {
        Expr::Int(v, _) => h.update_framed(0xC0, &v.to_le_bytes()),
        Expr::Bool(b, _) => h.update(&[0xC1, *b as u8]),
        Expr::Str(s, _) => h.update_framed(0xC2, s.as_bytes()),
        Expr::Var(n, _) => {
            if let Some(&db) = scope.get(n) {
                h.update_framed(0xC3, &db.to_le_bytes());
            } else {
                h.update_framed(0xC4, n.as_bytes());
            }
        }
        Expr::Move(x, _) => { h.update(&[0xC5]); hash_expr(x, scope, next, h); }
        Expr::View(x, _) => { h.update(&[0xC6]); hash_expr(x, scope, next, h); }
        Expr::Len { obj, .. } => { h.update(&[0xC7]); hash_expr(obj, scope, next, h); }
        Expr::Index { obj, idx, .. } => {
            h.update(&[0xC8]);
            hash_expr(obj, scope, next, h);
            hash_expr(idx, scope, next, h);
        }
        Expr::Bin { op, left, right, .. } => {
            h.update(&[0xC9, *op as u8]);
            hash_expr(left, scope, next, h);
            hash_expr(right, scope, next, h);
        }
        Expr::Un { op, expr, .. } => {
            h.update(&[0xCA, *op as u8]);
            hash_expr(expr, scope, next, h);
        }
        Expr::Call { callee, args, .. } => {
            h.update_framed(0xCB, callee.as_bytes());
            for a in args { hash_expr(&a.expr, scope, next, h); }
        }
        Expr::MethodCall { receiver, method, args, .. } => {
            h.update_framed(0xCC, method.as_bytes());
            hash_expr(receiver, scope, next, h);
            for a in args { hash_expr(&a.expr, scope, next, h); }
        }
        Expr::If { cond, then_blk, else_blk, .. } => {
            h.update(&[0xCD]);
            hash_expr(cond, scope, next, h);
            hash_block(then_blk, scope, next, h);
            if let Some(eb) = else_blk {
                h.update(&[0xCE]);
                hash_block(eb, scope, next, h);
            }
        }
        Expr::While { cond, body, .. } => {
            h.update(&[0xCF]);
            hash_expr(cond, scope, next, h);
            hash_block(body, scope, next, h);
        }
        Expr::ForRange { var, start, end, body, .. } => {
            h.update(&[0xD0]);
            hash_expr(start, scope, next, h);
            hash_expr(end, scope, next, h);
            let old = scope.insert(var.clone(), *next);
            *next += 1;
            hash_block(body, scope, next, h);
            if let Some(o) = old { scope.insert(var.clone(), o); } else { scope.remove(var); }
        }
        Expr::Float(s, _) => h.update_framed(0xD1, s.as_bytes()),
        Expr::StructLit { name, fields, .. } => {
            h.update_framed(0xD2, name.as_bytes());
            for (fnm, fv) in fields {
                h.update_framed(0xD3, fnm.as_bytes());
                hash_expr(fv, scope, next, h);
            }
        }
        Expr::EnumVariant { enum_name, variant, payload, .. } => {
            h.update_framed(0xD4, enum_name.as_deref().unwrap_or("").as_bytes());
            h.update_framed(0xD5, variant.as_bytes());
            if let Some(p) = payload { hash_expr(p, scope, next, h); }
        }
        Expr::SliceRange { obj, start, end, .. } => {
            h.update(&[0xD6]);
            hash_expr(obj, scope, next, h);
            hash_expr(start, scope, next, h);
            hash_expr(end, scope, next, h);
        }
        _ => h.update(&[0xDF]),
    }
}
