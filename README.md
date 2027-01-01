# Miter

> **Precision-verified systems speed. Sub-second feedback. Zero forced tradeoffs.**

**Miter** (`.mtr`) is a systems & general-purpose programming language engineered by synthesizing the breakthroughs of **Anthropic's Rattle** (`anthropics/rattle`) and **Anomaly/OpenCode's Blood** (`anomalyco/blood`)—while systematically eliminating the architectural limits, trust holes, and soundness gaps of both.

> **Status (`v0.3.0-hardened`)**: Working zero-dependency reference compiler, fail-closed verifier, inductive loop-invariant prover, proof-gated e-graph optimizer, modular-ring mask deferral pass, spec-mutation auditor, and alpha-equivalent AST hasher (`miterc`). **28/28** negative soundness/security/type-checker regression tests rejected with exact expected error codes. Still a prototype (missing `f64`, struct/enum/match codegen, generics, traits, closures, concurrency, stdlib, standalone proof kernel, and self-hosting). See [docs/gap-analysis-vs-blood-and-rattle.md](docs/gap-analysis-vs-blood-and-rattle.md) and [ROADMAP.md](ROADMAP.md) for the honest gap matrix and path to `v1.0.0`.

## Why Miter?

In December 2026, Rattle and Blood pushed the frontier in two orthogonal directions—yet **both** still lag specialized research leaders on spec gaming, phase ordering, heterogeneous GPU/NPU compute, cyclic graphs, uncolored effects, name-fragile caches, and side channels.

**Miter v0.3.0-hardened combines:**
1. **5-Tier Progressive Verification Ladder** (`safe` → `proved_bounds` → `tested` → `contracted` → `sealed`) with enforced monotonic tier calls (`E_TIER_VIOLATION`).
2. **Hardened Interval + Inductive Loop-Invariant Prover (`src/prover.rs`)** — exact `i128` intervals, overflow verification (`E_OVERFLOW_UNPROVED`, explicit `@overflow(wrap)`), `INT64_MIN / -1` traps (`E_DIV_OVERFLOW_UNPROVED`), early-`return` contract checking (`E_EARLY_RETURN_ENSURES`), recursive loop-termination checking (`decreases { expr }`, `E_NON_DECREASING_LOOP`), and inductive non-negative `% 2^k` / `& mask` invariants.
3. **Proof-Gated E-Graph Optimizer + Modular-Ring Lowering (`src/egraph.rs`, `src/codegen.rs`)** — `cancel_mul_div` and `factor_distributive_l` require real `ProofCert` `no_wrap` tokens; `mod_pow2_mask` + Z/2^64Z → Z/2^kZ ring deferral eliminate `%` and `&` inside hot loops with zero C UB (`UBSan` clean).
4. **Specification Mutation Adequacy Auditor (`src/spec_audit.rs`)** — mutates implementations and flags surviving mutants so weak contracts are surfaced.
5. **Unison-Style Alpha-Equivalent Semantic AST Hashing (`src/semantic_hash.rs`)** — De Bruijn 256-bit hashes mean cosmetic renames never invalidate caches or proofs.
6. **Fail-Closed Types, Lifetime-Free Ownership & `Secret<T>` Security** — rejects unknown fns/vars/methods, aliased `mut` args (`E_CALL_ALIAS_MUT`), view escapes (`E_VIEW_ESCAPE`), double-moves in loops (`E_DOUBLE_MOVE_IN_LOOP`), `let`-move aliasing (`E_USE_AFTER_MOVE`), type-based `Secret<T>` branches/loops/indices/divs (`E_CT_SECRET_*`), `@no_alloc` violations, and cross-region `BrandedVec` copies (`E_BRAND_MISMATCH`).

## Quickstart (`v0.3.0-hardened`)

Requires `rustc` and `gcc` (zero external crate dependencies).

```sh
rustc -O -D warnings --edition=2021 src/main.rs -o target/miterc

# Typecheck, effect-check, ownership-check, security/brand-check, prove & cache
./target/miterc check examples/safe_vec.mtr
./target/miterc audit examples/safe_vec.mtr

# Proof-producing e-graph equality saturation superoptimizer
# (notice unproved_wrap_refused reports no_wrap_proved=false and refuses cancel_mul_div!)
./target/miterc opt examples/superopt_demo.mtr

# Specification mutation adequacy test (catches weak/gameable contracts!)
./target/miterc spec-audit examples/superopt_demo.mtr

# Alpha-equivalent De Bruijn semantic AST hash (identical across renames!)
./target/miterc semhash examples/rename_a.mtr
./target/miterc semhash examples/rename_b.mtr

# Compile via proof-consuming UB-free C23 backend and run
./target/miterc run examples/safe_vec.mtr
./target/miterc run examples/effects_bill.mtr
./target/miterc run examples/lcg_sum.mtr

# Machine-readable diagnostics for AI coding agents
./target/miterc check tests/negative/blood_hole_split_reassign.mtr --format json
```

## Layout

| Path | Contents |
|---|---|
| `src/` | Zero-dependency Rust reference compiler (`lexer`, `ast`, `parser`, `types`, `effects`, `ownership`, `security`, `prover`, `egraph`, `spec_audit`, `semantic_hash`, `cache`, `codegen`, `main`) |
| `examples/` | Showcase `.mtr` programs (`safe_vec.mtr`, `effects_bill.mtr`, `superopt_demo.mtr`, `lcg_sum.mtr`, `rename_a.mtr`, `rename_b.mtr`) |
| `tests/negative/` | **28** regression tests + `expected_codes.tsv` asserting exact diagnostic codes (Blood `count-holes`, Rattle `LIMIT` shadow, P0 adversarial exploits, fail-closed typechecker checks) |
| `SPEC.md` | Normative mini-specification (grammar, types, effects, ownership, tiers, Assurance Manifest) |
| `docs/` | Research & engineering docs ([Rattle vs. Blood](docs/rattle-vs-blood-research.md), [Miter v2 Frontier Blueprint](docs/frontier-v2-blueprint.md), [Gap Analysis vs. Blood & Rattle](docs/gap-analysis-vs-blood-and-rattle.md)) |
| `BENCHMARKS.md` | Anti-hype reproducible benchmark protocol and verified head-to-head measurements |
| `ROADMAP.md` | Phased engineering plan to `v1.0.0` |
| `AGENTS.md` / `skills/miter/SKILL.md` | First-class onboarding instructions for AI coding agents |
