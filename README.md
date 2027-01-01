# Miter

> **Precision-verified systems speed. Sub-second feedback. Zero forced tradeoffs.**

**Miter** (`.mtr`) is a systems & general-purpose programming language engineered by synthesizing the breakthroughs of **Anthropic's Rattle** (`anthropics/rattle`) and **Anomaly/OpenCode's Blood** (`anomalyco/blood`)—while systematically eliminating the architectural limits, trust holes, and soundness gaps of both.

> **Status (`v0.4.0`)**: Zero-dependency compiled systems language with **two standalone binaries** — `miterc` (compiler, fail-closed verifier, proof-gated optimizer, property tester with shrinking & `--replay`, multi-file module loader, `extern "C"` FFI) and **`miter-kernel`** (standalone zero-search proof-certificate checker). **36/36** negative soundness/security/type regression tests pass with exact diagnostic codes. **Not yet v1.0 production-ready**: still missing generics `<T>`, traits/`impl`, closures, heap `Map`/`str`, structured concurrency, LSP/package manager, LLVM/Cranelift native backend, and self-hosting. See [docs/gap-analysis-vs-blood-and-rattle.md](docs/gap-analysis-vs-blood-and-rattle.md) and [ROADMAP.md](ROADMAP.md).

## What's Real in `v0.4.0`

1. **Core Compiled Language (Parse → Check → Prove → C23 → Native)**: `i64`, `u64`, `f64`, `bool`, `str`, `struct` (by value, nested, field read/write), `enum` (tagged unions with typed payloads), **exhaustive `match` (`E_NON_EXHAUSTIVE_MATCH`)**, `for i in a..b` (auto bounds-eliding & terminating), slice sub-ranges `xs[lo..hi]`, heap `Vec<i64>`/`Vec<f64>` (`vec_new`, `.push()`, `.pop()`, `.free()`, `.len`), bitwise ops, `extern "C"` FFI (gated by `UnsafeFFI` & blocked in `@tier(sealed)`).
2. **Multi-File Modules (`src/modules.rs`)**: Cycle-safe `import "rel/path.mtr"` (`E_IMPORT_CYCLE`) with cache invalidation across imported files and starter [std/math.mtr](std/math.mtr).
3. **Standalone Zero-Search Proof Kernel (`src/kernel.rs` → `target/miter-kernel`)**: Compiles with zero shared code from `miterc`. Independently re-verifies exported `.mcert` witness certificates (`NO_WRAP`, `DIV_SAFE`, `NON_NEG_MOD`, `BOUNDS_OK`, `EGRAPH_RULE`) and rejects tampered/forged certificates.
4. **Property-Based Testing with Shrinking & Replay (`miterc test`)**: Native C23 SplitMix64 runner with edge-case corpus, binary shrinking toward `0` (verified `100 → 50` and `-100 → -50` in 8 probes), and deterministic `--replay 'prop:val'`.
5. **5-Tier Verification, Fail-Closed Types, Ownership & `Secret<T>` Security**: Exact `i128` intervals + inductive loop-invariant prover, `If` interval joins + negated-branch assumptions, `decreases { expr }`, `@overflow(wrap)`, `E_TIER_VIOLATION`, `E_ARG_TYPE_MISMATCH`, `E_CALL_ALIAS_MUT`, `E_VIEW_ESCAPE`, `E_DOUBLE_MOVE_IN_LOOP`, `Secret<T>` type-based taint, `@no_alloc` (including `vec_new`/`.push()`), and `BrandedVec` provenance.
6. **Proof-Gated E-Graph Optimizer & Ring Deferral**: `cancel_mul_div` / `factor_distributive_l` / `mod_pow2_mask` require real `ProofCert` tokens; `Z/2^64Z → Z/2^kZ` modular-ring deferral guarded for 0-trip loops matches Blood `0.0.28` and Rust `1.100.0` on `lcg_sum` (`80.17 ms`, `16 KB`, `UBSan` clean).

## Quickstart (`v0.4.0`)

Requires `rustc` and `gcc` (zero external crate dependencies).

```sh
rustc -O -D warnings --edition=2021 src/kernel.rs -o target/miter-kernel
rustc -O -D warnings --edition=2021 src/main.rs -o target/miterc

# Multi-file showcase (imports, f64, struct, enum, match, for, slice range, heap Vec)
./target/miterc run examples/v04_showcase.mtr
./target/miterc audit examples/vec_scan_bench.mtr

# Property-based testing with shrinking and replay
./target/miterc test examples/prop_demo.mtr --iters 500 --seed 42

# Emit & independently verify proof certificate via standalone miter-kernel
./target/miterc cert examples/lcg_sum.mtr -o /tmp/lcg.mcert
./target/miter-kernel verify /tmp/lcg.mcert

# Proof-gated e-graph superoptimizer, spec mutation auditor & semantic AST hash
./target/miterc opt examples/superopt_demo.mtr
./target/miterc spec-audit examples/superopt_demo.mtr
./target/miterc semhash examples/rename_a.mtr

# Run benchmarks
./target/miterc run examples/lcg_sum.mtr
./target/miterc run examples/nbody_bench.mtr
./target/miterc run examples/vec_scan_bench.mtr
```

## Layout

| Path | Contents |
|---|---|
| `src/` | `miterc` (`lexer`, `ast`, `parser`, `modules`, `types`, `effects`, `ownership`, `security`, `prover`, `egraph`, `spec_audit`, `semantic_hash`, `cache`, `codegen`, `main`) + standalone **`kernel.rs`** |
| `std/` | Starter standard library module (`std/math.mtr`) |
| `examples/` | `v04_showcase.mtr`, `prop_demo.mtr`, `lcg_sum.mtr`, `nbody_bench.mtr`, `vec_scan_bench.mtr`, `safe_vec.mtr`, `effects_bill.mtr`, `superopt_demo.mtr`, `rename_{a,b}.mtr` |
| `tests/negative/` | **36** regression tests + `expected_codes.tsv` asserting exact diagnostic codes |
| `SPEC.md` | Normative specification (`miter.assurance.v2`) |
| `BENCHMARKS.md` | Verified multi-workload measurements vs. Blood `0.0.28`, Rust `1.100.0`, and C (`gcc -O3`) |
| `docs/` | Research & gap analyses ([Rattle vs. Blood](docs/rattle-vs-blood-research.md), [Frontier v2](docs/frontier-v2-blueprint.md), [Gap Analysis](docs/gap-analysis-vs-blood-and-rattle.md)) |
| `ROADMAP.md` | Phased path toward `v1.0.0` |
| `AGENTS.md` / `skills/miter/SKILL.md` | AI coding agent onboarding |
