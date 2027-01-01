use crate::ast::*;
use crate::prover::ProofCert;
use crate::types::escape_json;
use std::collections::{HashMap, HashSet};

struct CgCtx<'a> {
    prog: &'a Program,
    cert: &'a ProofCert,
    force_checked: bool,
    wrap: bool,
    structs: HashMap<&'a str, &'a StructDecl>,
    enums: HashMap<&'a str, &'a EnumDecl>,
    fn_sigs: HashMap<&'a str, (&'a [Param], &'a TypeExpr, bool)>, // (params, ret, is_extern)
    var_types: HashMap<String, TypeExpr>,
    tmp_id: usize,
}

impl<'a> CgCtx<'a> {
    fn new(prog: &'a Program, cert: &'a ProofCert, force_checked: bool) -> Self {
        let mut structs = HashMap::new();
        for s in &prog.structs {
            structs.insert(s.name.as_str(), s);
        }
        let mut enums = HashMap::new();
        for e in &prog.enums {
            enums.insert(e.name.as_str(), e);
        }
        let mut fn_sigs = HashMap::new();
        for f in &prog.funcs {
            fn_sigs.insert(f.name.as_str(), (f.params.as_slice(), &f.ret, false));
        }
        for ex in &prog.externs {
            fn_sigs.insert(ex.name.as_str(), (ex.params.as_slice(), &ex.ret, true));
        }
        Self {
            prog,
            cert,
            force_checked,
            wrap: false,
            structs,
            enums,
            fn_sigs,
            var_types: HashMap::new(),
            tmp_id: 0,
        }
    }

    fn next_tmp(&mut self, prefix: &str) -> String {
        self.tmp_id += 1;
        format!("_miter_{}_{}", prefix, self.tmp_id)
    }

    fn c_type(&self, t: &TypeExpr) -> String {
        match t {
            TypeExpr::I64 | TypeExpr::U64 => "int64_t".into(),
            TypeExpr::F64 => "double".into(),
            TypeExpr::Bool => "bool".into(),
            TypeExpr::Str => "const char*".into(),
            TypeExpr::Unit => "void".into(),
            TypeExpr::Slice(inner) if inner.is_f64() => "MiterSliceF64".into(),
            TypeExpr::Slice(_) => "MiterSliceI64".into(),
            TypeExpr::Vec(inner) if inner.is_f64() => "MiterVecF64".into(),
            TypeExpr::Vec(_) => "MiterVecI64".into(),
            TypeExpr::Secret(inner) => self.c_type(inner),
            TypeExpr::Named(n) => {
                if self.structs.contains_key(n.as_str()) {
                    format!("MiterS_{}", n)
                } else if self.enums.contains_key(n.as_str()) {
                    format!("MiterE_{}", n)
                } else {
                    "int64_t".into()
                }
            }
        }
    }

    fn infer_ty(&self, e: &Expr) -> Option<TypeExpr> {
        match e {
            Expr::Int(_, _) => Some(TypeExpr::I64),
            Expr::Float(_, _) => Some(TypeExpr::F64),
            Expr::Bool(_, _) => Some(TypeExpr::Bool),
            Expr::Str(_, _) => Some(TypeExpr::Str),
            Expr::Var(n, _) => self.var_types.get(n).cloned().or_else(|| {
                self.prog.consts.iter().find(|c| &c.name == n).map(|c| c.ty.clone())
            }),
            Expr::Move(inner, _) | Expr::View(inner, _) => self.infer_ty(inner),
            Expr::Len { .. } => Some(TypeExpr::I64),
            Expr::ArrayLit(es, _) => {
                let et = es.first().and_then(|x| self.infer_ty(x)).unwrap_or(TypeExpr::I64);
                Some(TypeExpr::Slice(Box::new(et)))
            }
            Expr::StructLit { name, .. } => Some(TypeExpr::Named(name.clone())),
            Expr::EnumVariant { enum_name: Some(en), .. } => Some(TypeExpr::Named(en.clone())),
            Expr::Field { obj, field, .. } => {
                if let Some(TypeExpr::Named(sn)) = self.infer_ty(obj) {
                    self.structs.get(sn.as_str())
                        .and_then(|s| s.fields.iter().find(|f| &f.name == field))
                        .map(|f| f.ty.clone())
                } else {
                    None
                }
            }
            Expr::Index { obj, .. } => match self.infer_ty(obj) {
                Some(TypeExpr::Slice(t)) | Some(TypeExpr::Vec(t)) => Some(*t),
                _ => None,
            },
            Expr::SliceRange { obj, .. } => match self.infer_ty(obj) {
                Some(TypeExpr::Slice(t)) | Some(TypeExpr::Vec(t)) => Some(TypeExpr::Slice(t)),
                _ => None,
            },
            Expr::Call { callee, .. } => match callee.as_str() {
                "sqrt" | "fabs" | "sin" | "cos" | "floor" => Some(TypeExpr::F64),
                "vec_new" => Some(TypeExpr::Vec(Box::new(TypeExpr::I64))),
                "vec_new_f64" => Some(TypeExpr::Vec(Box::new(TypeExpr::F64))),
                "vec_pop" | "brand_push" | "brand_id" | "brand_get" | "Fs.read_u64" | "std.sys.Fs.read_u64" => Some(TypeExpr::I64),
                "println" | "assert" | "vec_push" | "vec_push_f64" | "vec_free" | "vec_free_f64" | "Fs.write" | "std.sys.Fs.write" => Some(TypeExpr::Unit),
                _ => self.fn_sigs.get(callee.as_str()).map(|(_, ret, _)| (*ret).clone()),
            },
            Expr::MethodCall { receiver, method, .. } => match method.as_str() {
                "len" => Some(TypeExpr::I64),
                "pop" => match self.infer_ty(receiver) {
                    Some(TypeExpr::Vec(inner)) => Some(*inner),
                    _ => Some(TypeExpr::I64),
                },
                "push" | "free" | "clear" | "write" => Some(TypeExpr::Unit),
                _ => None,
            },
            Expr::Bin { op, left, right, .. } => match op {
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::And | BinOp::Or => Some(TypeExpr::Bool),
                _ => {
                    let lt = self.infer_ty(left);
                    if lt.as_ref().map(|t| t.is_f64()).unwrap_or(false) {
                        return Some(TypeExpr::F64);
                    }
                    let rt = self.infer_ty(right);
                    if rt.as_ref().map(|t| t.is_f64()).unwrap_or(false) {
                        return Some(TypeExpr::F64);
                    }
                    lt.or(rt)
                }
            },
            Expr::Un { op: UnOp::Not, .. } => Some(TypeExpr::Bool),
            Expr::Un { op: UnOp::Neg, expr, .. } => self.infer_ty(expr),
            Expr::If { then_blk, .. } => then_blk.tail.as_ref().and_then(|t| self.infer_ty(t)),
            Expr::Match { arms, .. } => arms.first().and_then(|a| self.infer_ty(&a.body)),
            Expr::Block(b, _) => b.tail.as_ref().and_then(|t| self.infer_ty(t)),
            _ => None,
        }
    }
}

fn emit_preamble(out: &mut String) {
    out.push_str("/* Generated by miterc 0.4.0 (Miter -> C23, proof-consuming UB-free codegen) */\n");
    out.push_str("#include <stdint.h>\n#include <stdbool.h>\n#include <stdio.h>\n#include <stdlib.h>\n#include <limits.h>\n#include <math.h>\n#include <string.h>\n\n");
    out.push_str("typedef struct { const int64_t* ptr; int64_t len; } MiterSliceI64;\n");
    out.push_str("typedef struct { const double* ptr; int64_t len; } MiterSliceF64;\n");
    out.push_str("typedef struct { int64_t* ptr; int64_t len; int64_t cap; } MiterVecI64;\n");
    out.push_str("typedef struct { double* ptr; int64_t len; int64_t cap; } MiterVecF64;\n");
    out.push_str("static inline MiterVecI64 miter_vec_new(void) { return (MiterVecI64){ NULL, 0, 0 }; }\n");
    out.push_str("static inline void miter_vec_push(MiterVecI64* v, int64_t x) {\n");
    out.push_str("    if (v->len == v->cap) {\n");
    out.push_str("        int64_t nc = v->cap == 0 ? 8 : v->cap * 2;\n");
    out.push_str("        int64_t* p = (int64_t*)realloc(v->ptr, (size_t)nc * sizeof(int64_t));\n");
    out.push_str("        if (!p) { fprintf(stderr, \"miter trap: oom\\n\"); exit(105); }\n");
    out.push_str("        v->ptr = p; v->cap = nc;\n    }\n    v->ptr[v->len++] = x;\n}\n");
    out.push_str("static inline int64_t miter_vec_pop(MiterVecI64* v) {\n");
    out.push_str("    if (v->len <= 0) { fprintf(stderr, \"miter trap: pop_empty\\n\"); exit(101); }\n");
    out.push_str("    return v->ptr[--v->len];\n}\n");
    out.push_str("static inline void miter_vec_free(MiterVecI64* v) { free(v->ptr); v->ptr = NULL; v->len = 0; v->cap = 0; }\n");
    out.push_str("static inline MiterVecF64 miter_vec_new_f64(void) { return (MiterVecF64){ NULL, 0, 0 }; }\n");
    out.push_str("static inline void miter_vec_push_f64(MiterVecF64* v, double x) {\n");
    out.push_str("    if (v->len == v->cap) {\n");
    out.push_str("        int64_t nc = v->cap == 0 ? 8 : v->cap * 2;\n");
    out.push_str("        double* p = (double*)realloc(v->ptr, (size_t)nc * sizeof(double));\n");
    out.push_str("        if (!p) { fprintf(stderr, \"miter trap: oom\\n\"); exit(105); }\n");
    out.push_str("        v->ptr = p; v->cap = nc;\n    }\n    v->ptr[v->len++] = x;\n}\n");
    out.push_str("static inline void miter_vec_free_f64(MiterVecF64* v) { free(v->ptr); v->ptr = NULL; v->len = 0; v->cap = 0; }\n");
    out.push_str("static inline int64_t miter_idx_checked(MiterSliceI64 s, int64_t i) {\n");
    out.push_str("    if (__builtin_expect((uint64_t)i >= (uint64_t)s.len, 0)) {\n");
    out.push_str("        fprintf(stderr, \"miter trap: bounds_check (%lld >= %lld)\\n\", (long long)i, (long long)s.len); exit(101);\n    }\n    return s.ptr[i];\n}\n");
    out.push_str("static inline double miter_idx_f64_checked(MiterSliceF64 s, int64_t i) {\n");
    out.push_str("    if (__builtin_expect((uint64_t)i >= (uint64_t)s.len, 0)) {\n");
    out.push_str("        fprintf(stderr, \"miter trap: bounds_check (%lld >= %lld)\\n\", (long long)i, (long long)s.len); exit(101);\n    }\n    return s.ptr[i];\n}\n");
    out.push_str("static inline MiterSliceI64 miter_slice_checked(MiterSliceI64 s, int64_t lo, int64_t hi) {\n");
    out.push_str("    if (__builtin_expect(lo < 0 || lo > hi || hi > s.len, 0)) {\n");
    out.push_str("        fprintf(stderr, \"miter trap: slice_bounds\\n\"); exit(101);\n    }\n    return (MiterSliceI64){ s.ptr + lo, hi - lo };\n}\n");
    out.push_str("static inline MiterSliceF64 miter_slice_f64_checked(MiterSliceF64 s, int64_t lo, int64_t hi) {\n");
    out.push_str("    if (__builtin_expect(lo < 0 || lo > hi || hi > s.len, 0)) {\n");
    out.push_str("        fprintf(stderr, \"miter trap: slice_bounds\\n\"); exit(101);\n    }\n    return (MiterSliceF64){ s.ptr + lo, hi - lo };\n}\n");
    out.push_str("static inline void miter_set_checked(MiterSliceI64 s, int64_t i, int64_t v) {\n");
    out.push_str("    if (__builtin_expect((uint64_t)i >= (uint64_t)s.len, 0)) {\n");
    out.push_str("        fprintf(stderr, \"miter trap: bounds_check (%lld >= %lld)\\n\", (long long)i, (long long)s.len); exit(101);\n    }\n    ((int64_t*)s.ptr)[i] = v;\n}\n");
    out.push_str("static inline void miter_set_f64_checked(MiterSliceF64 s, int64_t i, double v) {\n");
    out.push_str("    if (__builtin_expect((uint64_t)i >= (uint64_t)s.len, 0)) {\n");
    out.push_str("        fprintf(stderr, \"miter trap: bounds_check (%lld >= %lld)\\n\", (long long)i, (long long)s.len); exit(101);\n    }\n    ((double*)s.ptr)[i] = v;\n}\n");
    out.push_str("static inline int64_t miter_div_checked(int64_t a, int64_t b) {\n");
    out.push_str("    if (__builtin_expect(b == 0 || (a == INT64_MIN && b == -1), 0)) {\n");
    out.push_str("        fprintf(stderr, \"miter trap: div_invalid\\n\"); exit(102);\n    }\n    return a / b;\n}\n");
    out.push_str("static inline int64_t miter_mod_checked(int64_t a, int64_t b) {\n");
    out.push_str("    if (__builtin_expect(b == 0 || (a == INT64_MIN && b == -1), 0)) {\n");
    out.push_str("        fprintf(stderr, \"miter trap: mod_invalid\\n\"); exit(103);\n    }\n    return a % b;\n}\n");
    out.push_str("static inline void miter_assert(bool ok, int line) {\n");
    out.push_str("    if (__builtin_expect(!ok, 0)) { fprintf(stderr, \"miter assert failed at line %d\\n\", line); exit(104); }\n}\n\n");
}

fn emit_types_and_decls(out: &mut String, ctx: &CgCtx) {
    // Emit structs in dependency order (simple iterative topo sort)
    let mut emitted_s: HashSet<&str> = HashSet::new();
    for _ in 0..ctx.prog.structs.len() + 1 {
        let mut progress = false;
        for s in &ctx.prog.structs {
            if emitted_s.contains(s.name.as_str()) { continue; }
            let deps_ready = s.fields.iter().all(|f| match &f.ty {
                TypeExpr::Named(n) if ctx.structs.contains_key(n.as_str()) => emitted_s.contains(n.as_str()),
                _ => true,
            });
            if deps_ready {
                out.push_str(&format!("typedef struct {{\n"));
                for fld in &s.fields {
                    out.push_str(&format!("    {} {};\n", ctx.c_type(&fld.ty), fld.name));
                }
                out.push_str(&format!("}} MiterS_{};\n\n", s.name));
                emitted_s.insert(s.name.as_str());
                progress = true;
            }
        }
        if !progress { break; }
    }

    // Emit enums as tagged unions
    for e in &ctx.prog.enums {
        for (idx, (vn, _)) in e.variants.iter().enumerate() {
            out.push_str(&format!("#define MITER_TAG_{}_{} {}\n", e.name, vn, idx));
        }
        let has_payload = e.variants.iter().any(|(_, pt)| pt.is_some());
        out.push_str("typedef struct {\n    int32_t tag;\n");
        if has_payload {
            out.push_str("    union {\n");
            for (idx, (_, pt)) in e.variants.iter().enumerate() {
                if let Some(t) = pt {
                    out.push_str(&format!("        {} p_{};\n", ctx.c_type(t), idx));
                }
            }
            out.push_str("    } data;\n");
        }
        out.push_str(&format!("}} MiterE_{};\n\n", e.name));
    }

    for c in &ctx.prog.consts {
        out.push_str(&format!("static const int64_t {} = {}LL;\n", c.name, c.value));
    }
    if !ctx.prog.consts.is_empty() {
        out.push('\n');
    }

    for ex in &ctx.prog.externs {
        let params: Vec<String> = ex.params.iter().map(|p| format!("{} {}", ctx.c_type(&p.ty), p.name)).collect();
        let plist = if params.is_empty() { "void".into() } else { params.join(", ") };
        out.push_str(&format!("extern {} {}({});\n", ctx.c_type(&ex.ret), ex.name, plist));
    }

    for f in &ctx.prog.funcs {
        if f.name == "main" { continue; }
        out.push_str(&fn_sig(f, ctx));
        out.push_str(";\n");
    }
    out.push('\n');
}

fn fn_sig(f: &FnDecl, ctx: &CgCtx) -> String {
    let mut params = Vec::new();
    for p in &f.params {
        let cty = match (&p.mode, &p.ty) {
            (ParamMode::Mut, TypeExpr::Vec(inner)) if inner.is_f64() => "MiterVecF64*".into(),
            (ParamMode::Mut, TypeExpr::Vec(_)) => "MiterVecI64*".into(),
            _ => ctx.c_type(&p.ty),
        };
        params.push(format!("{} {}", cty, p.name));
    }
    let plist = if params.is_empty() { "void".into() } else { params.join(", ") };
    format!("{} miter_{}({})", ctx.c_type(&f.ret), f.name, plist)
}

fn emit_funcs(out: &mut String, ctx: &mut CgCtx, emit_main: bool) {
    for f in &ctx.prog.funcs {
        if f.name == "main" && !emit_main { continue; }
        ctx.wrap = f.overflow_wrap;
        ctx.var_types.clear();
        for p in &f.params {
            ctx.var_types.insert(p.name.clone(), p.ty.clone());
        }
        if f.name == "main" {
            out.push_str("int main(void) {\n");
            emit_block(out, &f.body, ctx, 1, f.ret != TypeExpr::Unit, true);
            if f.body.tail.is_none() {
                out.push_str("    return 0;\n");
            }
            out.push_str("}\n\n");
        } else {
            out.push_str(&fn_sig(f, ctx));
            out.push_str(" {\n");
            emit_block(out, &f.body, ctx, 1, f.ret != TypeExpr::Unit, false);
            out.push_str("}\n\n");
        }
    }
}

pub fn emit_c(prog: &Program, cert: &ProofCert, force_checked: bool) -> String {
    let mut out = String::new();
    let mut ctx = CgCtx::new(prog, cert, force_checked);
    emit_preamble(&mut out);
    emit_types_and_decls(&mut out, &ctx);
    emit_funcs(&mut out, &mut ctx, true);
    out
}

/// Emits a native C23 property-test & unit-test runner with SplitMix64 PRNG,
/// edge-case corpus, automatic binary/linear shrinking toward 0, and deterministic `--replay`.
pub fn emit_test_harness_c(prog: &Program, cert: &ProofCert, iters: u64, seed: u64, replay: Option<(&str, Vec<i64>)>) -> String {
    let mut out = String::new();
    let mut ctx = CgCtx::new(prog, cert, false);
    emit_preamble(&mut out);
    out.push_str("#include <setjmp.h>\n");
    out.push_str("static uint64_t _miter_rng;\n");
    out.push_str("static uint64_t _miter_next_u64(void) {\n");
    out.push_str("    uint64_t z = (_miter_rng += 0x9e3779b97f4a7c15ULL);\n");
    out.push_str("    z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ULL;\n");
    out.push_str("    z = (z ^ (z >> 27)) * 0x94d049bb133111ebULL;\n");
    out.push_str("    return z ^ (z >> 31);\n}\n");
    out.push_str("static int64_t _miter_gen_i64(uint64_t idx) {\n");
    out.push_str("    static const int64_t edges[] = {0, 1, -1, 2, -2, 10, -10, 100, -100, 1000, -1000, 65535, -65536};\n");
    out.push_str("    if (idx < 13) return edges[idx];\n");
    out.push_str("    uint64_t r = _miter_next_u64();\n");
    out.push_str("    if ((idx & 3) == 0) return (int64_t)(r % 2048ULL) - 1024;\n");
    out.push_str("    return (int64_t)(r % 2000000ULL) - 1000000;\n}\n");
    // Override assert/trap behavior in test mode using longjmp so shrinking can probe cleanly!
    out.push_str("static int _miter_test_mode = 0;\nstatic jmp_buf _miter_jb;\nstatic int _miter_last_line = 0;\n");
    // Replace miter_assert definition via macro rename before emitting funcs
    out.push_str("static inline void miter_assert_test(bool ok, int line) {\n");
    out.push_str("    if (__builtin_expect(!ok, 0)) {\n");
    out.push_str("        _miter_last_line = line;\n");
    out.push_str("        if (_miter_test_mode) longjmp(_miter_jb, 1);\n");
    out.push_str("        fprintf(stderr, \"miter assert failed at line %d\\n\", line); exit(104);\n    }\n}\n");
    out.push_str("#define miter_assert miter_assert_test\n\n");

    emit_types_and_decls(&mut out, &ctx);
    emit_funcs(&mut out, &mut ctx, false);

    out.push_str("int main(void) {\n");
    out.push_str(&format!("    _miter_rng = {}ULL;\n", seed));
    out.push_str("    int passed = 0, failed = 0;\n");
    out.push_str("    _miter_test_mode = 1;\n");

    for f in &prog.funcs {
        if f.is_test && f.params.is_empty() {
            if let Some((rname, _)) = &replay {
                if rname != &f.name { continue; }
            }
            out.push_str(&format!("    if (setjmp(_miter_jb) == 0) {{\n        miter_{}();\n        printf(\"PASS test {}\\n\"); passed++;\n    }} else {{\n        printf(\"FAIL test {} (assert line %d)\\n\", _miter_last_line); failed++;\n    }}\n", f.name, f.name, f.name));
        } else if f.is_property && f.params.iter().all(|p| p.ty == TypeExpr::I64) && !f.params.is_empty() {
            let np = f.params.len();
            if let Some((rname, ref rvals)) = replay {
                if rname != &f.name { continue; }
                let args: Vec<String> = rvals.iter().take(np).map(|v| format!("{}LL", v)).collect();
                if args.len() == np {
                    out.push_str(&format!("    if (setjmp(_miter_jb) == 0) {{\n        miter_{}({});\n        printf(\"PASS replay {}({})\\n\"); passed++;\n    }} else {{\n        printf(\"FAIL replay {}({}) at line %d\\n\", _miter_last_line); failed++;\n    }}\n", f.name, args.join(", "), f.name, rvals.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","), f.name, rvals.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",")));
                }
                continue;
            }
            let call_args: Vec<String> = (0..np).map(|k| format!("_a[{}]", k)).collect();
            out.push_str("    {\n");
            out.push_str(&format!("        volatile int64_t _a[{}]; volatile int _ok = 1;\n", np));
            out.push_str(&format!("        for (volatile uint64_t _it = 0; _it < {}ULL; _it++) {{\n", iters));
            for k in 0..np {
                out.push_str(&format!("            _a[{}] = _miter_gen_i64(_it + {});\n", k, k * 3));
            }
            out.push_str("            if (setjmp(_miter_jb) != 0) {\n");
            out.push_str("                _ok = 0;\n");
            out.push_str(&format!("                int64_t _orig[{}]; for (int _z=0; _z<{}; _z++) _orig[_z] = _a[_z];\n", np, np));
            out.push_str("                volatile int _probes = 0;\n");
            // Delta-shrink every failing parameter toward 0 via binary search!
            for k in 0..np {
                out.push_str(&format!("                {{\n                    volatile int64_t _lo = 0, _hi = _a[{}];\n", k));
                out.push_str("                    for (volatile int _st = 0; _st < 64 && _lo != _hi; _st++) {\n");
                out.push_str("                        volatile int64_t _mid = _lo + (_hi - _lo) / 2;\n");
                out.push_str(&format!("                        volatile int64_t _save = _a[{}]; _a[{}] = _mid; _probes++;\n", k, k));
                out.push_str(&format!(
                    "                        if (setjmp(_miter_jb) == 0) {{ miter_{}({}); _a[{}] = _save; if (_mid == _lo) break; _lo = _mid; }} else {{ _hi = _mid; }}\n",
                    f.name,
                    call_args.join(", "),
                    k
                ));
                out.push_str("                    }\n");
                out.push_str(&format!("                    _a[{}] = _hi;\n", k));
                out.push_str("                }\n");
            }
            let fmt_vals: String = (0..np).map(|_| "%lld".to_string()).collect::<Vec<_>>().join(",");
            let orig_list: String = (0..np).map(|k| format!("(long long)_orig[{}]", k)).collect::<Vec<_>>().join(", ");
            let shrunk_list: String = (0..np).map(|k| format!("(long long)_a[{}]", k)).collect::<Vec<_>>().join(", ");
            out.push_str(&format!(
                "                printf(\"FAIL prop {} (seed={}ULL, iter=%llu, line=%d)\\n\", (unsigned long long)_it, _miter_last_line);\n",
                f.name, seed
            ));
            out.push_str(&format!(
                "                printf(\"  original: ({}) -> shrunk: ({}) in %d probes\\n\", {}, {}, _probes);\n",
                fmt_vals, fmt_vals, orig_list, shrunk_list
            ));
            out.push_str(&format!(
                "                printf(\"  replay:   --replay '{}:{}'\\n\", {});\n",
                f.name, fmt_vals, shrunk_list
            ));
            out.push_str("                failed++; break;\n");
            out.push_str("            }\n");
            out.push_str(&format!("            miter_{}({});\n", f.name, call_args.join(", ")));
            out.push_str("        }\n");
            out.push_str(&format!("        if (_ok) {{ printf(\"PASS prop {} ({} cases)\\n\"); passed++; }}\n", f.name, iters));
            out.push_str("    }\n");
        }
    }

    out.push_str("    printf(\"SUMMARY: %d passed, %d failed\\n\", passed, failed);\n");
    out.push_str("    return failed == 0 ? 0 : 1;\n}\n");
    out
}

fn indent(n: usize) -> String {
    "    ".repeat(n)
}

fn emit_block(out: &mut String, blk: &Block, ctx: &mut CgCtx, ind: usize, return_tail: bool, is_main: bool) {
    let pad = indent(ind);
    for s in &blk.stmts {
        match s {
            Stmt::Let { name, ty, value, .. } => {
                if let Expr::ArrayLit(elems, _) = value {
                    let is_f64 = ty.as_ref().map(|t| match t {
                        TypeExpr::Slice(i) | TypeExpr::Vec(i) => i.is_f64(),
                        _ => false,
                    }).unwrap_or_else(|| elems.first().and_then(|e| ctx.infer_ty(e)).map(|t| t.is_f64()).unwrap_or(false));
                    let vals: Vec<String> = elems.iter().map(|e| emit_expr(e, ctx)).collect();
                    if is_f64 {
                        out.push_str(&format!("{}double {}_data[] = {{{}}};\n", pad, name, vals.join(", ")));
                        out.push_str(&format!("{}MiterSliceF64 {} = {{ {}_data, {}LL }};\n", pad, name, name, elems.len()));
                        ctx.var_types.insert(name.clone(), TypeExpr::Slice(Box::new(TypeExpr::F64)));
                    } else {
                        out.push_str(&format!("{}int64_t {}_data[] = {{{}}};\n", pad, name, vals.join(", ")));
                        out.push_str(&format!("{}MiterSliceI64 {} = {{ {}_data, {}LL }};\n", pad, name, name, elems.len()));
                        ctx.var_types.insert(name.clone(), TypeExpr::Slice(Box::new(TypeExpr::I64)));
                    }
                } else {
                    let resolved = ty.clone().or_else(|| ctx.infer_ty(value)).unwrap_or(TypeExpr::I64);
                    let cty = ctx.c_type(&resolved);
                    let vexpr = emit_expr(value, ctx);
                    out.push_str(&format!("{}{} {} = ({})({});\n", pad, cty, name, cty, vexpr));
                    ctx.var_types.insert(name.clone(), resolved);
                }
            }
            Stmt::Assign { target, value, .. } => match target {
                AssignTarget::Var(v) => {
                    out.push_str(&format!("{}{} = {};\n", pad, v, emit_expr(value, ctx)));
                }
                AssignTarget::Field(v, f) => {
                    out.push_str(&format!("{}{}.{} = {};\n", pad, v, f, emit_expr(value, ctx)));
                }
                AssignTarget::Index(v, idx) => {
                    let ispan = idx.span();
                    let is = emit_expr(idx, ctx);
                    let vs = emit_expr(value, ctx);
                    let is_f64 = ctx.var_types.get(v).map(|t| matches!(t, TypeExpr::Slice(i) | TypeExpr::Vec(i) if i.is_f64())).unwrap_or(false);
                    let is_vec = matches!(ctx.var_types.get(v), Some(TypeExpr::Vec(_)));
                    let slice_arg = if is_vec && is_f64 {
                        format!("(MiterSliceF64){{ {}.ptr, {}.len }}", v, v)
                    } else if is_vec {
                        format!("(MiterSliceI64){{ {}.ptr, {}.len }}", v, v)
                    } else {
                        v.clone()
                    };
                    if !ctx.force_checked && ctx.cert.elided_bounds_checks.contains(&(ispan.line, ispan.col)) {
                        let ptr_ty = if is_f64 { "double*" } else { "int64_t*" };
                        out.push_str(&format!("{}(({}){}.ptr)[{}] = {};\n", pad, ptr_ty, v, is, vs));
                    } else if is_f64 {
                        out.push_str(&format!("{}miter_set_f64_checked({}, {}, {});\n", pad, slice_arg, is, vs));
                    } else {
                        out.push_str(&format!("{}miter_set_checked({}, {}, {});\n", pad, slice_arg, is, vs));
                    }
                }
            },
            Stmt::Return { value: Some(v), .. } => {
                if is_main {
                    out.push_str(&format!("{}return (int)({});\n", pad, emit_expr(v, ctx)));
                } else {
                    out.push_str(&format!("{}return {};\n", pad, emit_expr(v, ctx)));
                }
            }
            Stmt::Return { value: None, .. } => out.push_str(&format!("{}return;\n", pad)),
            Stmt::Provide { body, .. } => {
                out.push_str(&format!("{}{{\n", pad));
                emit_block(out, body, ctx, ind + 1, false, false);
                out.push_str(&format!("{}}}\n", pad));
            }
            Stmt::Expr { expr, .. } => match expr {
                Expr::While { cond, body, .. } => emit_while(out, cond, body, ctx, ind),
                Expr::ForRange { var, start, end, body, .. } => emit_for(out, var, start, end, body, ctx, ind),
                Expr::If { cond, then_blk, else_blk, .. } => {
                    out.push_str(&format!("{}if ({}) {{\n", pad, emit_expr(cond, ctx)));
                    emit_block(out, then_blk, ctx, ind + 1, false, false);
                    if let Some(eb) = else_blk {
                        out.push_str(&format!("{}}} else {{\n", pad));
                        emit_block(out, eb, ctx, ind + 1, false, false);
                    }
                    out.push_str(&format!("{}}}\n", pad));
                }
                _ => out.push_str(&format!("{}{};\n", pad, emit_expr(expr, ctx))),
            },
            Stmt::Fail { err_name, .. } => {
                out.push_str(&format!("{}fprintf(stderr, \"miter failure: {}\\n\"); exit(1);\n", pad, err_name));
            }
        }
    }
    if let Some(tail) = &blk.tail {
        match tail.as_ref() {
            Expr::While { cond, body, .. } => {
                emit_while(out, cond, body, ctx, ind);
                if is_main { out.push_str(&format!("{}return 0;\n", pad)); }
            }
            Expr::ForRange { var, start, end, body, .. } => {
                emit_for(out, var, start, end, body, ctx, ind);
                if is_main { out.push_str(&format!("{}return 0;\n", pad)); }
            }
            _ if return_tail => {
                if is_main {
                    out.push_str(&format!("{}return (int)({});\n", pad, emit_expr(tail, ctx)));
                } else {
                    out.push_str(&format!("{}return {};\n", pad, emit_expr(tail, ctx)));
                }
            }
            _ => out.push_str(&format!("{}{};\n", pad, emit_expr(tail, ctx))),
        }
    }
}

fn emit_for(out: &mut String, var: &str, start: &Expr, end: &Expr, body: &Block, ctx: &mut CgCtx, ind: usize) {
    let pad = indent(ind);
    let end_tmp = ctx.next_tmp("end");
    let st = emit_expr(start, ctx);
    let en = emit_expr(end, ctx);
    let prev = ctx.var_types.insert(var.to_string(), TypeExpr::I64);
    out.push_str(&format!("{}for (int64_t {} = ({}), {} = ({}); {} < {}; {}++) {{\n", pad, var, st, end_tmp, en, var, end_tmp, var));
    emit_block(out, body, ctx, ind + 1, false, false);
    out.push_str(&format!("{}}}\n", pad));
    if let Some(p) = prev { ctx.var_types.insert(var.to_string(), p); } else { ctx.var_types.remove(var); }
}

fn is_ring_expr(e: &Expr) -> bool {
    match e {
        Expr::Int(_, _) | Expr::Var(_, _) => true,
        Expr::Bin { op: BinOp::Add | BinOp::Sub | BinOp::Mul, left, right, .. } => is_ring_expr(left) && is_ring_expr(right),
        _ => false,
    }
}

fn is_pure_cond(e: &Expr) -> bool {
    match e {
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Var(_, _) => true,
        Expr::Len { obj, .. } => is_pure_cond(obj),
        Expr::Bin { left, right, .. } => is_pure_cond(left) && is_pure_cond(right),
        Expr::Un { expr, .. } | Expr::Move(expr, _) | Expr::View(expr, _) => is_pure_cond(expr),
        _ => false,
    }
}

fn expr_has_control_flow(e: &Expr) -> bool {
    match e {
        Expr::If { .. } | Expr::While { .. } | Expr::ForRange { .. } | Expr::Block(_, _) | Expr::Try { .. } | Expr::Match { .. } => true,
        Expr::Bin { left, right, .. } => expr_has_control_flow(left) || expr_has_control_flow(right),
        Expr::Un { expr, .. } | Expr::Move(expr, _) | Expr::View(expr, _) | Expr::Len { obj: expr, .. } | Expr::Field { obj: expr, .. } => expr_has_control_flow(expr),
        Expr::Index { obj, idx, .. } => expr_has_control_flow(obj) || expr_has_control_flow(idx),
        Expr::SliceRange { obj, start, end, .. } => expr_has_control_flow(obj) || expr_has_control_flow(start) || expr_has_control_flow(end),
        Expr::StructLit { fields, .. } => fields.iter().any(|(_, fe)| expr_has_control_flow(fe)),
        Expr::EnumVariant { payload, .. } => payload.as_deref().map(expr_has_control_flow).unwrap_or(false),
        Expr::Call { args, .. } => args.iter().any(|a| expr_has_control_flow(&a.expr)),
        Expr::MethodCall { receiver, args, .. } => expr_has_control_flow(receiver) || args.iter().any(|a| expr_has_control_flow(&a.expr)),
        Expr::ArrayLit(es, _) => es.iter().any(expr_has_control_flow),
        _ => false,
    }
}

fn collect_vars_expr(e: &Expr, out: &mut HashSet<String>) {
    match e {
        Expr::Var(v, _) => { out.insert(v.clone()); }
        Expr::Bin { left, right, .. } => { collect_vars_expr(left, out); collect_vars_expr(right, out); }
        Expr::Un { expr, .. } | Expr::Move(expr, _) | Expr::View(expr, _) | Expr::Len { obj: expr, .. } | Expr::Field { obj: expr, .. } => collect_vars_expr(expr, out),
        Expr::Index { obj, idx, .. } => { collect_vars_expr(obj, out); collect_vars_expr(idx, out); }
        Expr::SliceRange { obj, start, end, .. } => { collect_vars_expr(obj, out); collect_vars_expr(start, out); collect_vars_expr(end, out); }
        Expr::StructLit { fields, .. } => { for (_, fe) in fields { collect_vars_expr(fe, out); } }
        Expr::EnumVariant { payload, .. } => { if let Some(p) = payload { collect_vars_expr(p, out); } }
        Expr::Call { args, .. } => { for a in args { collect_vars_expr(&a.expr, out); } }
        Expr::MethodCall { receiver, args, .. } => { collect_vars_expr(receiver, out); for a in args { collect_vars_expr(&a.expr, out); } }
        _ => {}
    }
}

fn emit_ring_u64(e: &Expr) -> String {
    match e {
        Expr::Int(v, _) => format!("{}ULL", *v as u64),
        Expr::Var(v, _) => format!("(uint64_t)({})", v),
        Expr::Bin { op: BinOp::Add, left, right, .. } => format!("({} + {})", emit_ring_u64(left), emit_ring_u64(right)),
        Expr::Bin { op: BinOp::Sub, left, right, .. } => format!("({} - {})", emit_ring_u64(left), emit_ring_u64(right)),
        Expr::Bin { op: BinOp::Mul, left, right, .. } => format!("({} * {})", emit_ring_u64(left), emit_ring_u64(right)),
        _ => "0ULL".into(),
    }
}

/// Sound modular-ring mask deferral guarded by `if (cond) { do { ... } while (cond); masks; }`.
fn emit_while(out: &mut String, cond: &Expr, body: &Block, ctx: &mut CgCtx, ind: usize) {
    let pad = indent(ind);
    let mut ring_defs: HashMap<String, (usize, u64, &Expr)> = HashMap::new();
    let mut non_ring_vars: HashSet<String> = HashSet::new();
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut shadowed_vars: HashSet<String> = HashSet::new();

    collect_vars_expr(cond, &mut non_ring_vars);
    let mut can_analyze = !ctx.force_checked && body.tail.is_none() && is_pure_cond(cond);

    if can_analyze {
        for (idx, s) in body.stmts.iter().enumerate() {
            match s {
                Stmt::Assign { target: AssignTarget::Var(v), value, .. } => {
                    if expr_has_control_flow(value) || ctx.var_types.get(v).map(|t| t.is_f64()).unwrap_or(false) {
                        can_analyze = false;
                        break;
                    }
                    *counts.entry(v.clone()).or_default() += 1;
                    let matched = match value {
                        Expr::Bin { op: BinOp::Mod, left, right, span }
                            if ctx.cert.non_neg_lhs_sites.contains(&(span.line, span.col)) && is_ring_expr(left) =>
                        {
                            if let Expr::Int(k, _) = right.as_ref() {
                                if *k > 1 && *k <= (1i128 << 62) && (*k & (*k - 1)) == 0 {
                                    Some(((*k - 1) as u64, left.as_ref()))
                                } else { None }
                            } else { None }
                        }
                        Expr::Bin { op: BinOp::BitAnd, left, right, .. } if is_ring_expr(left) => {
                            if let Expr::Int(m, _) = right.as_ref() {
                                if *m > 0 && *m <= i64::MAX as i128 && ((*m + 1) & *m) == 0 {
                                    Some((*m as u64, left.as_ref()))
                                } else { None }
                            } else { None }
                        }
                        _ => None,
                    };
                    if let Some((mask, lhs)) = matched {
                        ring_defs.insert(v.clone(), (idx, mask, lhs));
                    } else {
                        collect_vars_expr(value, &mut non_ring_vars);
                    }
                }
                Stmt::Let { name, value, .. } => {
                    if expr_has_control_flow(value) { can_analyze = false; break; }
                    shadowed_vars.insert(name.clone());
                    collect_vars_expr(value, &mut non_ring_vars);
                }
                Stmt::Expr { expr: value, .. } => {
                    if expr_has_control_flow(value) { can_analyze = false; break; }
                    collect_vars_expr(value, &mut non_ring_vars);
                }
                Stmt::Assign { target: AssignTarget::Index(arr, ix), value, .. } => {
                    if expr_has_control_flow(ix) || expr_has_control_flow(value) { can_analyze = false; break; }
                    non_ring_vars.insert(arr.clone());
                    collect_vars_expr(ix, &mut non_ring_vars);
                    collect_vars_expr(value, &mut non_ring_vars);
                }
                _ => { can_analyze = false; break; }
            }
        }
    }

    let mut deferred: HashMap<String, (usize, u64, &Expr)> = if can_analyze {
        ring_defs
            .into_iter()
            .filter(|(v, _)| counts.get(v) == Some(&1) && !non_ring_vars.contains(v) && !shadowed_vars.contains(v))
            .collect()
    } else {
        HashMap::new()
    };

    loop {
        let mut drop_list = Vec::new();
        for (_, (_, mask, lhs)) in &deferred {
            let mut deps = HashSet::new();
            collect_vars_expr(lhs, &mut deps);
            for d in deps {
                if let Some((_, dmask, _)) = deferred.get(&d) {
                    if dmask != mask && !drop_list.contains(&d) {
                        drop_list.push(d.clone());
                    }
                }
            }
        }
        if drop_list.is_empty() { break; }
        for d in drop_list { deferred.remove(&d); }
    }

    let cond_s = emit_expr(cond, ctx);
    if deferred.is_empty() {
        out.push_str(&format!("{}while ({}) {{\n", pad, cond_s));
        emit_block(out, body, ctx, ind + 1, false, false);
        out.push_str(&format!("{}}}\n", pad));
        return;
    }

    let inner_pad = indent(ind + 1);
    let body_pad = indent(ind + 2);
    let deferred_by_idx: HashMap<usize, (&str, &Expr)> = deferred
        .iter()
        .map(|(name, (idx, _, lhs))| (*idx, (name.as_str(), *lhs)))
        .collect();

    out.push_str(&format!("{}if ({}) {{\n", pad, cond_s));
    out.push_str(&format!("{}do {{\n", inner_pad));
    for (idx, s) in body.stmts.iter().enumerate() {
        if let Some((vname, lhs)) = deferred_by_idx.get(&idx) {
            out.push_str(&format!("{}{} = (int64_t)({});\n", body_pad, vname, emit_ring_u64(lhs)));
        } else {
            let single = Block { stmts: vec![s.clone()], tail: None };
            emit_block(out, &single, ctx, ind + 2, false, false);
        }
    }
    out.push_str(&format!("{}}} while ({});\n", inner_pad, cond_s));

    let mut exit_masks: Vec<(&String, u64)> = deferred.iter().map(|(k, (_, m, _))| (k, *m)).collect();
    exit_masks.sort_by_key(|(k, _)| *k);
    for (name, mask) in exit_masks {
        out.push_str(&format!("{}{} = (int64_t)((uint64_t)({}) & {}ULL);\n", inner_pad, name, name, mask));
    }
    out.push_str(&format!("{}}}\n", pad));
}

fn emit_expr(e: &Expr, ctx: &mut CgCtx) -> String {
    match e {
        Expr::Int(v, _) => format!("{}LL", v),
        Expr::Float(s, _) => format!("({})", s),
        Expr::Bool(b, _) => if *b { "true".into() } else { "false".into() },
        Expr::Str(s, _) => format!("\"{}\"", escape_json(s)),
        Expr::Var(n, _) => n.clone(),
        Expr::Move(inner, _) | Expr::View(inner, _) => emit_expr(inner, ctx),
        Expr::Len { obj, .. } => format!("{}.len", emit_expr(obj, ctx)),
        Expr::Field { obj, field, .. } => format!("{}.{}", emit_expr(obj, ctx), field),
        Expr::StructLit { name, fields, .. } => {
            let fs: Vec<String> = fields.iter().map(|(fnm, fv)| format!(".{} = {}", fnm, emit_expr(fv, ctx))).collect();
            format!("(MiterS_{}){{ {} }}", name, fs.join(", "))
        }
        Expr::EnumVariant { enum_name: Some(en), variant, payload, .. } => {
            if let Some(ed) = ctx.enums.get(en.as_str()).copied() {
                if let Some((idx, (_, pt))) = ed.variants.iter().enumerate().find(|(_, (vn, _))| vn == variant) {
                    if let (Some(pexpr), Some(_)) = (payload, pt) {
                        return format!("(MiterE_{}){{ .tag = MITER_TAG_{}_{}, .data = {{ .p_{} = {} }} }}", en, en, variant, idx, emit_expr(pexpr, ctx));
                    }
                    return format!("(MiterE_{}){{ .tag = MITER_TAG_{}_{} }}", en, en, variant);
                }
            }
            "0".into()
        }
        Expr::Index { obj, idx, span } => {
            let os = emit_expr(obj, ctx);
            let is = emit_expr(idx, ctx);
            let obj_ty = ctx.infer_ty(obj);
            let is_f64 = matches!(&obj_ty, Some(TypeExpr::Slice(i) | TypeExpr::Vec(i)) if i.is_f64());
            let is_vec = matches!(&obj_ty, Some(TypeExpr::Vec(_)));
            if !ctx.force_checked && ctx.cert.elided_bounds_checks.contains(&(span.line, span.col)) {
                format!("{}.ptr[{}]", os, is)
            } else if is_f64 {
                let sarg = if is_vec { format!("(MiterSliceF64){{ {}.ptr, {}.len }}", os, os) } else { os };
                format!("miter_idx_f64_checked({}, {})", sarg, is)
            } else {
                let sarg = if is_vec { format!("(MiterSliceI64){{ {}.ptr, {}.len }}", os, os) } else { os };
                format!("miter_idx_checked({}, {})", sarg, is)
            }
        }
        Expr::SliceRange { obj, start, end, span } => {
            let os = emit_expr(obj, ctx);
            let lo = emit_expr(start, ctx);
            let hi = emit_expr(end, ctx);
            let obj_ty = ctx.infer_ty(obj);
            let is_f64 = matches!(&obj_ty, Some(TypeExpr::Slice(i) | TypeExpr::Vec(i)) if i.is_f64());
            let is_vec = matches!(&obj_ty, Some(TypeExpr::Vec(_)));
            let stype = if is_f64 { "MiterSliceF64" } else { "MiterSliceI64" };
            if !ctx.force_checked && ctx.cert.elided_bounds_checks.contains(&(span.line, span.col)) {
                format!("({}){{ ({}).ptr + ({}), ({}) - ({}) }}", stype, os, lo, hi, lo)
            } else {
                let sarg = if is_vec { format!("({}){{ ({}).ptr, ({}).len }}", stype, os, os) } else { os };
                let helper = if is_f64 { "miter_slice_f64_checked" } else { "miter_slice_checked" };
                format!("{}({}, {}, {})", helper, sarg, lo, hi)
            }
        }
        Expr::MethodCall { receiver, method, args, .. } => {
            let rs = emit_expr(receiver, ctx);
            let rty = ctx.infer_ty(receiver);
            let is_f64 = matches!(&rty, Some(TypeExpr::Vec(i) | TypeExpr::Slice(i)) if i.is_f64());
            match method.as_str() {
                "push" => {
                    let arg = args.first().map(|a| emit_expr(&a.expr, ctx)).unwrap_or_else(|| "0".into());
                    if is_f64 { format!("miter_vec_push_f64(&{}, {})", rs, arg) } else { format!("miter_vec_push(&{}, {})", rs, arg) }
                }
                "pop" => format!("miter_vec_pop(&{})", rs),
                "free" => if is_f64 { format!("miter_vec_free_f64(&{})", rs) } else { format!("miter_vec_free(&{})", rs) },
                _ => "0".into(),
            }
        }
        Expr::Call { callee, args, span } => {
            match callee.as_str() {
                "println" => {
                    if let Some(first) = args.first() {
                        let ft = ctx.infer_ty(&first.expr);
                        let val = emit_expr(&first.expr, ctx);
                        return match ft {
                            Some(TypeExpr::Str) => format!("printf(\"%s\\n\", {})", val),
                            Some(TypeExpr::F64) => format!("printf(\"%.12g\\n\", (double)({}))", val),
                            Some(TypeExpr::Bool) => format!("printf(\"%s\\n\", ({}) ? \"true\" : \"false\")", val),
                            _ => format!("printf(\"%lld\\n\", (long long)({}))", val),
                        };
                    }
                    "puts(\"\")".into()
                }
                "assert" => {
                    let cond = args.first().map(|a| emit_expr(&a.expr, ctx)).unwrap_or_else(|| "true".into());
                    format!("miter_assert({}, {})", cond, span.line)
                }
                "sqrt" | "fabs" | "sin" | "cos" | "floor" => {
                    let a = args.first().map(|x| emit_expr(&x.expr, ctx)).unwrap_or_else(|| "0.0".into());
                    format!("{}({})", callee, a)
                }
                "vec_new" => "miter_vec_new()".into(),
                "vec_new_f64" => "miter_vec_new_f64()".into(),
                "vec_push" => {
                    let v = emit_expr(&args[0].expr, ctx);
                    let x = emit_expr(&args[1].expr, ctx);
                    format!("miter_vec_push(&{}, {})", v, x)
                }
                "vec_push_f64" => {
                    let v = emit_expr(&args[0].expr, ctx);
                    let x = emit_expr(&args[1].expr, ctx);
                    format!("miter_vec_push_f64(&{}, {})", v, x)
                }
                "vec_pop" => format!("miter_vec_pop(&{})", emit_expr(&args[0].expr, ctx)),
                "vec_free" => format!("miter_vec_free(&{})", emit_expr(&args[0].expr, ctx)),
                "vec_free_f64" => format!("miter_vec_free_f64(&{})", emit_expr(&args[0].expr, ctx)),
                _ => {
                    let sig = ctx.fn_sigs.get(callee.as_str()).copied();
                    let as_str: Vec<String> = args.iter().enumerate().map(|(i, a)| {
                        let s = emit_expr(&a.expr, ctx);
                        if let Some((params, _, _)) = sig {
                            if let Some(p) = params.get(i) {
                                let aty = ctx.infer_ty(&a.expr);
                                if matches!((&p.ty, &aty), (TypeExpr::Slice(_), Some(TypeExpr::Vec(_)))) {
                                    let stype = if p.ty.is_f64() || matches!(&p.ty, TypeExpr::Slice(in_) if in_.is_f64()) {
                                        "MiterSliceF64"
                                    } else {
                                        "MiterSliceI64"
                                    };
                                    return format!("({}){{ ({}).ptr, ({}).len }}", stype, s, s);
                                }
                                if p.mode == ParamMode::Mut && matches!(p.ty, TypeExpr::Vec(_)) {
                                    return format!("&{}", s);
                                }
                            }
                        }
                        s
                    }).collect();
                    let is_extern = sig.map(|(_, _, ex)| ex).unwrap_or(false);
                    if is_extern {
                        format!("{}({})", callee, as_str.join(", "))
                    } else {
                        format!("miter_{}({})", callee, as_str.join(", "))
                    }
                }
            }
        }
        Expr::Bin { op, left, right, span } => {
            let l = emit_expr(left, ctx);
            let r = emit_expr(right, ctx);
            let is_f64 = ctx.infer_ty(left).map(|t| t.is_f64()).unwrap_or(false)
                || ctx.infer_ty(right).map(|t| t.is_f64()).unwrap_or(false);
            if is_f64 {
                let sym = match op {
                    BinOp::Add => "+", BinOp::Sub => "-", BinOp::Mul => "*", BinOp::Div => "/",
                    BinOp::Eq => "==", BinOp::Ne => "!=", BinOp::Lt => "<", BinOp::Le => "<=",
                    BinOp::Gt => ">", BinOp::Ge => ">=", _ => "+",
                };
                return format!("(({}) {} ({}))", l, sym, r);
            }
            let use_wrap = ctx.wrap || !ctx.cert.no_wrap_sites.contains(&(span.line, span.col));
            match op {
                BinOp::Mod => {
                    if !ctx.force_checked && ctx.cert.non_neg_lhs_sites.contains(&(span.line, span.col)) {
                        if let Expr::Int(k, _) = right.as_ref() {
                            if *k > 1 && (*k & (*k - 1)) == 0 {
                                return format!("((int64_t)((uint64_t)({}) & {}ULL))", l, k - 1);
                            }
                        }
                    }
                    if !ctx.force_checked && ctx.cert.proved_div_sites.contains(&(span.line, span.col)) {
                        format!("(({}) % ({}))", l, r)
                    } else {
                        format!("miter_mod_checked({}, {})", l, r)
                    }
                }
                BinOp::Div => {
                    if !ctx.force_checked && ctx.cert.proved_div_sites.contains(&(span.line, span.col)) {
                        format!("(({}) / ({}))", l, r)
                    } else {
                        format!("miter_div_checked({}, {})", l, r)
                    }
                }
                BinOp::Add if use_wrap => format!("((int64_t)((uint64_t)({}) + (uint64_t)({})))", l, r),
                BinOp::Sub if use_wrap => format!("((int64_t)((uint64_t)({}) - (uint64_t)({})))", l, r),
                BinOp::Mul if use_wrap => format!("((int64_t)((uint64_t)({}) * (uint64_t)({})))", l, r),
                BinOp::Add => format!("(({}) + ({}))", l, r),
                BinOp::Sub => format!("(({}) - ({}))", l, r),
                BinOp::Mul => format!("(({}) * ({}))", l, r),
                BinOp::Shl => format!("((int64_t)((uint64_t)({}) << ((uint64_t)({}) & 63ULL)))", l, r),
                BinOp::Shr => format!("((int64_t)((uint64_t)({}) >> ((uint64_t)({}) & 63ULL)))", l, r),
                BinOp::BitAnd => format!("(({}) & ({}))", l, r),
                BinOp::BitOr => format!("(({}) | ({}))", l, r),
                BinOp::BitXor => format!("(({}) ^ ({}))", l, r),
                BinOp::Eq => format!("(({}) == ({}))", l, r),
                BinOp::Ne => format!("(({}) != ({}))", l, r),
                BinOp::Lt => format!("(({}) < ({}))", l, r),
                BinOp::Le => format!("(({}) <= ({}))", l, r),
                BinOp::Gt => format!("(({}) > ({}))", l, r),
                BinOp::Ge => format!("(({}) >= ({}))", l, r),
                BinOp::And => format!("(({}) && ({}))", l, r),
                BinOp::Or => format!("(({}) || ({}))", l, r),
            }
        }
        Expr::Un { op, expr, .. } => {
            let ex = emit_expr(expr, ctx);
            let is_f64 = ctx.infer_ty(expr).map(|t| t.is_f64()).unwrap_or(false);
            match op {
                UnOp::Neg if is_f64 => format!("(-({}))", ex),
                UnOp::Neg => format!("((int64_t)(0ULL - (uint64_t)({})))", ex),
                UnOp::Not => format!("(!({}))", ex),
            }
        }
        Expr::If { cond, then_blk, else_blk, .. } => {
            let c = emit_expr(cond, ctx);
            let t = then_blk.tail.as_ref().map(|x| emit_expr(x, ctx)).unwrap_or_else(|| "0".into());
            let el = else_blk.as_ref().and_then(|b| b.tail.as_ref()).map(|x| emit_expr(x, ctx)).unwrap_or_else(|| "0".into());
            format!("(({}) ? ({}) : ({}))", c, t, el)
        }
        Expr::Match { scrutinee, arms, .. } => {
            let st = ctx.infer_ty(scrutinee);
            let sc_tmp = ctx.next_tmp("scrut");
            let res_tmp = ctx.next_tmp("mres");
            let res_ty = arms.first().and_then(|a| ctx.infer_ty(&a.body)).unwrap_or(TypeExpr::I64);
            let res_cty = ctx.c_type(&res_ty);
            let mut s = format!("({{ __auto_type {} = ({}); {} {} = ({}){{0}}; ", sc_tmp, emit_expr(scrutinee, ctx), res_cty, res_tmp, res_cty);
            let mut first = true;
            for arm in arms {
                let mut bind_stmt = String::new();
                let cond_str = match &arm.pattern {
                    Pattern::Wildcard | Pattern::Ident(_) => "1".into(),
                    Pattern::IntLit(n) => format!("{} == {}LL", sc_tmp, n),
                    Pattern::BoolLit(b) => format!("{} == {}", sc_tmp, if *b { "true" } else { "false" }),
                    Pattern::Variant { enum_name, name, binding } => {
                        let en_opt = enum_name.as_deref().or_else(|| match &st {
                            Some(TypeExpr::Named(en)) => Some(en.as_str()),
                            _ => None,
                        });
                        if let Some(en) = en_opt {
                            if let Some(ed) = ctx.enums.get(en).copied() {
                                if let Some((idx, (_, pt))) = ed.variants.iter().enumerate().find(|(_, (vn, _))| vn == name) {
                                    if let (Some(b), Some(pty)) = (binding, pt) {
                                        bind_stmt = format!("{} {} = {}.data.p_{}; ", ctx.c_type(pty), b, sc_tmp, idx);
                                        ctx.var_types.insert(b.clone(), pty.clone());
                                    }
                                    format!("{}.tag == MITER_TAG_{}_{}", sc_tmp, en, name)
                                } else { "0".into() }
                            } else { "0".into() }
                        } else { "0".into() }
                    }
                };
                if first {
                    s.push_str(&format!("if ({}) {{ {}", cond_str, bind_stmt));
                    first = false;
                } else if cond_str == "1" {
                    s.push_str(&format!(" else {{ {}", bind_stmt));
                } else {
                    s.push_str(&format!(" else if ({}) {{ {}", cond_str, bind_stmt));
                }
                let body_s = emit_expr(&arm.body, ctx);
                s.push_str(&format!("{} = {}; }}", res_tmp, body_s));
                if let Pattern::Variant { binding: Some(b), .. } = &arm.pattern {
                    ctx.var_types.remove(b);
                }
            }
            s.push_str(&format!(" {}; }})", res_tmp));
            s
        }
        Expr::Block(b, _) => {
            let mut inner = String::new();
            inner.push_str("({ ");
            emit_block(&mut inner, b, ctx, 0, true, false);
            inner.push_str(" })");
            inner
        }
        _ => "0".into(),
    }
}

pub fn emit_manifest_json(file: &str, key: &str, prog: &Program, cert: &ProofCert) -> String {
    let mut fns_json = Vec::new();
    for f in &prog.funcs {
        let tier = cert.fn_tiers.get(&f.name).copied().unwrap_or(f.tier);
        let needs: Vec<String> = f.needs.iter().map(|n| format!("\"{}\"", escape_json(n))).collect();
        let fails: Vec<String> = f.fails.iter().map(|n| format!("\"{}\"", escape_json(n))).collect();
        let nw = cert.no_wrap_fns.contains(&f.name);
        fns_json.push(format!(
            "{{\"name\":\"{}\",\"tier\":\"{}\",\"pure\":{},\"total\":{},\"no_wrap_proved\":{},\"overflow_wrap\":{},\"needs\":[{}],\"fails\":[{}]}}",
            escape_json(&f.name),
            tier.as_str(),
            f.is_pure,
            f.is_total,
            nw,
            f.overflow_wrap,
            needs.join(","),
            fails.join(",")
        ));
    }
    let externs_json: Vec<String> = prog.externs.iter().map(|e| format!("\"{}\"", escape_json(&e.name))).collect();
    format!(
        "{{\n  \"schema\": \"miter.assurance.v2\",\n  \"source\": \"{}\",\n  \"query_key\": \"{}\",\n  \"backend\": \"c23-gcc-o3-v0.4 (checked traps + proof-gated mod-mask + ring deferral + f64/struct/enum/vec)\",\n  \"total_index_sites\": {},\n  \"elided_bounds_checks\": {},\n  \"proved_div_sites\": {},\n  \"no_wrap_sites\": {},\n  \"non_neg_mod_sites\": {},\n  \"proved_ensures\": {},\n  \"kernel_witnesses\": {},\n  \"axioms\": [],\n  \"extern_c\": [{}],\n  \"functions\": [\n    {}\n  ]\n}}\n",
        escape_json(file),
        key,
        cert.total_index_sites,
        cert.elided_bounds_checks.len(),
        cert.proved_div_sites.len(),
        cert.no_wrap_sites.len(),
        cert.non_neg_lhs_sites.len(),
        cert.proved_ensures,
        cert.witnesses.len(),
        externs_json.join(","),
        fns_json.join(",\n    ")
    )
}
