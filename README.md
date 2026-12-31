# Miter

> **Precision-verified systems speed. Sub-second feedback. Zero forced tradeoffs.**

**Miter** (`.mtr`) is a systems & general-purpose programming language engineered by synthesizing the breakthroughs of **Anthropic's Rattle** (`anthropics/rattle`) and **Anomaly/OpenCode's Blood** (`anomalyco/blood`)—while systematically eliminating the architectural limits, trust holes, and soundness gaps of both.

> **Status (`v0.2.0-frontier`)**: Working zero-dependency reference compiler, verifier, proof-producing e-graph optimizer, spec-mutation auditor, and alpha-equivalent AST hasher (`miterc`). Not yet self-hosted or production-audited. See [ROADMAP.md](ROADMAP.md) for the path to sealed `v1.0.0`.

## Why Miter?

In December 2026, Rattle and Blood pushed the frontier in two orthogonal directions—yet **both** still lag specialized research leaders on spec gaming, phase ordering, heterogeneous GPU/NPU compute, cyclic graphs, uncolored effects, name-fragile caches, and side channels.

**Miter v2 fuses 14 frontier PL breakthroughs into one clean language:**
1. **5-Tier Progressive Verification Ladder** (`safe` → `proved_bounds` → `tested` → `contracted` → `sealed`) in **one ASCII syntax**.
2. **Proof-Producing E-Graph Superoptimizer (`src/egraph.rs`)** — eliminates phase ordering and logs verifiable rewrite certificates gated on `no_wrap` proofs.
3. **Specification Mutation Adequacy Auditor (`src/spec_audit.rs`)** — mutates implementations and flags surviving mutants so weak/AI-gamed contracts cannot sneak past proofs.
4. **Unison-Style Alpha-Equivalent Semantic AST Hashing (`src/semantic_hash.rs`)** — De Bruijn 256-bit hashes mean cosmetic renames never invalidate caches or proofs.
5. **Sound Lifetime-Free Ownership + `BrandedVec`/`GhostCell` Regions** — closes Blood's `count-holes/store.blood` bugs *and* catches cross-region index mismatches (`E_BRAND_MISMATCH`).
6. **Unified Effects, `@constant_time` & `@no_alloc`** — rejects pure-IO escapes, missing capabilities, timing side-channel branches, and hidden hot-path allocations.

## Quickstart (`v0.2.0-frontier`)

Requires `rustc` and `gcc` (zero external crate dependencies).

```sh
rustc -O --edition=2021 src/main.rs -o target/miterc

# Typecheck, effect-check, ownership-check, security/brand-check, prove & cache
./target/miterc check examples/safe_vec.mtr
./target/miterc audit examples/safe_vec.mtr

# Proof-producing e-graph equality saturation superoptimizer
./target/miterc opt examples/superopt_demo.mtr

# Specification mutation adequacy test (catches weak/gameable contracts!)
./target/miterc spec-audit examples/superopt_demo.mtr

# Alpha-equivalent De Bruijn semantic AST hash (identical across renames!)
./target/miterc semhash examples/rename_a.mtr
./target/miterc semhash examples/rename_b.mtr

# Compile via proof-consuming C23 backend (bounds checks elided where proved!) and run
./target/miterc run examples/safe_vec.mtr
./target/miterc run examples/effects_bill.mtr

# Machine-readable diagnostics for AI coding agents
./target/miterc check tests/negative/blood_hole_split_reassign.mtr --format json
```

## Layout

| Path | Contents |
|---|---|
| `src/` | Zero-dependency Rust reference compiler (`lexer`, `ast`, `parser`, `types`, `effects`, `ownership`, `prover`, `cache`, `codegen`, `main`) |
| `examples/` | Showcase `.mtr` programs (`safe_vec.mtr`, `effects_bill.mtr`) |
| `tests/negative/` | Regression suite proving Miter catches Blood's `count-holes`, Rattle's `Some LIMIT`, pure-IO escapes, and unproved bounds |
| `SPEC.md` | Normative mini-specification (grammar, types, effects, ownership, tiers, Assurance Manifest) |
| `docs/` | Deep research & architecture blueprints ([Rattle vs. Blood](docs/rattle-vs-blood-research.md), [Miter v2 Frontier Blueprint](docs/frontier-v2-blueprint.md)) |
| `BENCHMARKS.md` | Anti-hype reproducible benchmark protocol across Miter, Rattle, Blood, Rust, and C |
| `ROADMAP.md` | Phased engineering plan to `v1.0.0` (self-hosting, Lean-verified kernel, multi-target O3 + AVX-512/SVE2/WASM128) |
| `AGENTS.md` / `skills/miter/SKILL.md` | First-class onboarding instructions for AI coding agents |
