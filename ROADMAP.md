# Miter Engineering Roadmap: `v0.1` → `v1.0`

## Phase 1: `v0.1.0-ref` (Done in This Repository)
- Zero-dependency Rust reference frontend & verifier (`src/`).
- Unambiguous, semicolon-free grammar with zero implicit coercions.
- Sound origin-flow ownership checker closing Blood's `count-holes/store.blood` patterns.
- Unified `pure`/`total`/`needs`/`fails`/`provide` effect checker.
- Pattern-shadows-const guard closing Rattle's `Some LIMIT` trap.
- Zero-SMT interval/relational prover eliding bounds & division checks.
- Domain-tagged, length-framed SHA-256 query cache.
- Assurance Manifest JSON (`miter.assurance.v1`) + C23/gcc-O3 backend.

## Phase 2: `v0.3.0` — Self-Hosted Frontend & Full Dev Velocity
- Rewrite `miterc` in Miter with flat arena-allocated AST (`IndexVec` data-oriented design).
- Add pure tracked query engine (`Stage<R>` over `R: Reads`, BLAKE3-256, WAL/pack store).
- Add W^X resident incremental patcher backends for **x86-64**, **ARM64**, and **WASM32** (`<100 ms` edit→test).
- Add first-class effect-polymorphic closures, `needs` on traits/`impl`s, `@derive(SoA, AoSoA, Json, Row, Eq)`.
- Ship **zero-CRT-bloat static runtime** targeting `<1 ms` cold CLI startup across all tools.
- Add native + VM deterministic fiber scheduler (`Tasks.Deterministic` + `SimClock`) and built-in shrinking property tester.

## Phase 3: `v0.6.0` — Verified Core, Minimal Kernel & Resource Bounds
- Formalize `Miter-Core` (AST → MIR) semantics and emit proof-carrying elaboration witnesses (closing Rattle's unverified-frontend gap).
- Build `<5k LOC` `miter-kernel` with Aeneas/Lean soundness proof of its type-checking rules (no mutable tactic state, controlled unfolding, opaque-by-default declarations).
- Add full octagon/polyhedra + bitvector parity abstract domains + pure bidirectional tactics (`auto`, `arith`, `slice`, `induct`, `unfold`).
- Add explicit `stack_bound`, `heap_bound`, `steps` resource proofs (closing Rattle's stack/heap overflow gap).
- Add `#[constant_time]` taint checker forbidding secret-dependent branches, memory indices, and variable-time divides.
- Launch capability-sandboxed package manager (`miter pkg`) with mandatory `allows { ... }` dependency manifests.

## Phase 4: `v1.0.0` — Multi-Target Sealed Backend & Launch
- Self-hosted verified optimizing backend (`MiterOpt`) emitting **x86-64-v3/v4**, **ARM64 (NEON/SVE2)**, and **WASM32 (SIMD128/WASI P2)** with translation-validated/proved refinement.
- Portable verified `asm fn` kernels with multi-arch ISA specs (AVX-512, SVE2, WASM SIMD128) + runtime CPU multiversioning.
- Built-in `miter profile` (PGO + BOLT-style block/function ordering) + guaranteed tail calls (`become`).
- `<10 min` Diverse Double-Compiling (DDC) bootstrap from tiny audited Stage-0 compiler.
- Public CI running the full `BENCHMARKS.md` matrix against C, Rust, Blood, and Rattle on x86-64 and ARM64 with third-party reproducibility.
- Security audit of `miter-kernel`, ownership soundness proof, crypto/TLS standard packages, and FFI ingress validators.
