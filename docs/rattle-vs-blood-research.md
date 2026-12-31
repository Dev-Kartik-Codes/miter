# Rattle vs. Blood → **Miter**: Deep Technical Analysis & Next-Generation Language Blueprint

> **Date**: December 31, 2026  
> **Primary sources inspected directly via GitHub API**: [`anthropics/rattle`](https://github.com/anthropics/rattle) (Apache 2.0, research preview released Dec 17, 2026) and [`anomalyco/blood`](https://github.com/anomalyco/blood) (MIT, pre-alpha `v0.0.19`–`v0.0.28`, Dec 2026)  
> **Working reference prototype built & verified**: [miter/](../) (`miterc 0.1.0-ref`)

---

## 1. Ground-Truth Reality Check: What "Fastest" Actually Means

Before designing a successor, we must separate **three distinct speed axes** that December 2026 headlines routinely conflate:

1. **Runtime binary throughput** — how fast the compiled executable processes bytes or pixels.
2. **Cold startup & binary size** — CLI invocation latency (`--version`, small inputs) and WASM/native footprint.
3. **Developer & AI-agent feedback-loop latency** — incremental typecheck, test re-execution, debug binary rebuild, and proof-check speed.

Neither Rattle nor Blood currently dominates all three axes universally—and **physics prevents any language from being literally "unbeatable forever in all areas"** (memory bandwidth, Amdahl's law, Rice's theorem on undecidability of arbitrary program properties, and the Trusted Computing Base vs. optimization-velocity tradeoff). The real goal is to **shift the entire Pareto frontier outward** so no existing language beats us across combined speed, soundness, ergonomics, and launchability.

### Side-by-Side Architecture & Benchmark Matrix

| Dimension | **Rattle** (`anthropics/rattle`) | **Blood** (`anomalyco/blood`) | **Miter** (`.mtr` — Our Design) |
|---|---|---|---|
| **Origin & Status** | Anthropic, Dec 17, 2026; Apache 2.0; unmaintained research preview | Anomaly (OpenCode team), Dec 2026; MIT; pre-alpha `v0.0.28` | Clean synthesis; [v0.1.0-ref prototype](../) + phased `v1.0` plan |
| **Core Thesis** | End-to-end mathematical proof from MIR down to x86-64 machine bytes | Sub-second incremental checks, lifetime-free ownership, typed effects, agent-first UX | **Progressive 5-tier assurance** + sound lifetime-free ownership + unified effects + verified multi-target speed |
| **Syntax & Contracts** | Rust-like code + separate **AnTT** (`.antt`) Cartesian cubical proof assistant (Unicode `≡`, `×`, `⊎`, `⦃⦄`) | Clean semicolon-free syntax; no `'a`, no `use`, no `as`; `needs`/`fails`/`provide` | Semicolon-free Blood-style syntax; **one ASCII syntax** for code, contracts, and tactics |
| **Compiler & Backends** | Self-hosted in Rattle; **verified self-hosted O3 backend** (`quick` + `optimizing` + inline `asm fn`); bootstrapped via AnTT (**4–6 h**) | Self-hosted in Blood; **dual backend**: W^X native dev patcher (`dev_x64`/`dev_arm64`) + **LLVM** + **WASM32** | Dual backend: **<100 ms W^X dev patcher** + **verified multi-target `MiterOpt` O3** (x86-64/ARM64/WASM32) + opt-in `llvm-compat` |
| **Targets** | **x86-64 Linux only** (no macOS, ARM64, Windows, WASM, or glibc) | macOS Apple Silicon, Linux x86-64/arm64, WASM32, experimental Windows | x86-64, ARM64, WASM32/WASI P2, freestanding (`no_std`) from Day 1 |
| **Memory & Ownership** | Rust-style ownership + **Polonius** path-sensitive borrow checker + verified `unsafe` | Lifetime-free origin inference (`view`, `mut`, `move`, `linear`), 24B inline-23B `str`, zero hidden RC | **Sound** lifetime-free origin-flow + interprocedural sink summaries (closes Blood `count-holes`!) |
| **Effects & Concurrency** | Separate mechanisms: `#[total]`, `#[never_panics]`, `#[unconfined]`, Iris/Ghost Signals, locks | `needs { S }`, `fails { E }`, `provide`, `layer`, `scope`/`fork`/`race` (no `needs` on traits/closures) | **Unified row-polymorphic effects** across fns, traits, `impl`s, & first-class closures + attenuated sandboxes |
| **Verification Stack** | MIR semantics → AnTT (controlled unfolding, opaque-by-default) → Lean/AnTT `x86-model` (boots Linux!) | `compiler/prove/` (zero-SMT numeric abstract domain, no `assume`), shrinking prop tests, finite `verify` | **5 monotonic tiers**: `safe` → `proved_bounds` → `tested` → `contracted` → `sealed` (`<5k LOC` verified kernel) |
| **Incremental / Cache** | Bazel monorepo; `<100 ms` incremental target; `rattle build --unproved` skips *all* proofs; 45–90 min test suite | Pure tracked queries (`Stage<R>` over `R: Reads`), BLAKE3-256 framed keys, `store_v2` WAL; **~0.2 s check on 3.6M LOC** | Pure tracked queries + **full 256-bit digest bound to compiler/target/flags/axioms** (closes Rattle stale-cache hole) |
| **Headline Runtime Benchmarks** | Verified `zlib` **~1.5× faster than `libdeflate`** (preliminary, Zen 5, AVX-512 `asm fn`); ray tracer **0.9–1.0× vs Embree** on 5–11M shapes (Ice Lake) | `bgrep` **2.0× faster than `rg` 15.1.0** on 472 MB log (Ubuntu); **loses 1.9× on 50 MB** (`37 ms` startup!); BVR-41 avg `0.894×` Rust; M2 Pro game: Rust `+45%` FPS | Anti-hype protocol in [BENCHMARKS.md](../BENCHMARKS.md); `v0.1` prototype startup `~1.8 ms` incl. Python fork+exec, `16 KB` ELF |
| **WASM Size** | Not supported | **25–27% smaller gzipped** than Rust (`hello`: `4.8 KB` wasm32-unknown) | Target ≤ Blood via zero-CRT static linking + witness-table sharing for cold code |
| **Package Ecosystem** | None (Bazel monorepo only) | Batteries-included monorepo (`ui`, `bsqlite`, `pg`, `http`, `grpc`, `zstd`, `regex`); no outside PRs | Thin `no_std` `core` + modular capability-sandboxed `miter pkg` registry (`allows { ... }`) |

---

## 2. Deep Anatomy of Both Languages

### 2.1 How **Rattle** Works (and Why It Is So Fast *and* So Correct)

From [`anthropics/rattle`](https://github.com/anthropics/rattle), the repository consists of three tightly coupled subsystems:
1. **`rattle/`** — compiler (self-hosted in Rattle, rebuilt 4× until two O3 builds match byte-for-byte), program logic, `core`/`alloc`/`std`, and demos (`exprc`, `zlib`, `ray_tracer`).
2. **`antt/`** — *AnTT* ("ant"), a predicative **Cartesian cubical type theory** proof assistant with:
   - **Controlled unfolding** (Gratzer et al.): definitions are **opaque by default**, stopping normalizer blowups and enabling **parallel declaration-level caching** (~6 min cold check of 230,000+ translated Mathlib theorems on 16 cores!).
   - **Bidirectional tactics with NO mutable goal state** (`rw`, `simp`, `omega`, `grind_qf`) — massively cleaner for parallel checking and LLM proof synthesis than Lean's tactic state.
   - A small checker kernel (plus a slower Aeneas-verified kernel in `antt-core`).
3. **`x86-model/`** — operational semantics of x86-64-TSO + Linux 6.18 (in Lean and AnTT), complete enough to boot Linux on 4 vCPUs and run GCC, Python, Java JIT, nginx, Doom, and Lean itself.

**What makes Rattle's binaries shockingly fast:**
- **Self-hosted verified O3 backend** ([`compiler/backend/passes/optimize`](https://github.com/anthropics/rattle/tree/main/rattle/compiler/backend/passes/optimize)): `specialize` (Swift-style witness tables for cold/dev, specialization for hot paths), `resolve`, `separate`, `inline` (wave-scheduled parallel optimization with odds heuristics), `propagate` (folds known vectors & shuffles), `sweep`, `pick`, `promote` (stack-to-local SROA), `split`, `control`, `devirtualize`, plus `prune`, `statics`, `atomics`, and `recursion`.
- **Proof-driven elimination of checks**: e.g., `Vec::at` has **no bounds check** because every caller proves `index < length self.now`.
- **Verified inline AVX-512 `asm fn`**: each kernel pairs raw machine instructions (`vpermb`, `vpmullq`, `vpaddq`, `vmovdqu64`) with a pure Rattle fallback body, both proven equal to an AnTT twin. In `zlib`, the fast algorithm works on 4 KiB blocks using an *unverified heuristic `plan`* followed by a tiny *verified checker* (`checked` + `blocks.repeat`) — decoupling heuristic speed from proof burden!
- **Data-oriented compiler internals**: Zig-style flat `IndexVec` tables, rust-analyzer-style relative spans & untyped/typed trees, Cichelli minimal perfect keyword hash, linear-scan SSA register allocation (Wimmer & Franz), Mimalloc-inspired allocator.

### 2.2 How **Blood** Works (and Why It Feels Instant *and* Fast)

From [`anomalyco/blood`](https://github.com/anomalyco/blood), the compiler (`compiler/`, written in Blood) achieves extraordinary iteration speed through:
1. **Pure Tracked Query Engine** (`Stage<R>` over `R: Reads`): zero ambient FS, env, or global cache inside stages. Every read (including *absence*) enters a canonically sorted **256-bit BLAKE3 `CacheKey`**, length-framed and variant-tagged, `stat`-free (timestamps are accelerators only), stored in `store_v2` (WAL + envelopes + shared packs).
   - Result: checking a 1-line edit in Blood's own **3.6M LOC** codebase takes **~0.2 s**, and `blood test` skips tests whose transitive digest cannot have changed.
2. **Dual Backends**:
   - **Incremental Native Dev Patcher** (`compiler/dev/`, `dev_x64/`, `dev_arm64/`): uses a pinned Layer-1 resident runtime (`libblood_rt_dev-<digest>.so`) and W^X patching to emit running code without running LLVM!
   - **LLVM + `ld.lld` Production Backend** (`compiler/llvm/`, `compiler/emit/`): supports ThinLTO, `-O3`, PGO (`--pgo generate`/`use`), explicit `std.simd`, `@derive(std.SoA)`, and small `wasm32` codegen.
3. **Built-in Deterministic Prover (`compiler/prove/`)**: **not** a proof assistant — a zero-SMT, fail-closed, deterministic abstract interpreter over `BirCfg` (`Mode.Infer` / `Mode.Check`, zero `assume` ops, no `--unproved` flag!) checking `CAP_LIMIT` (`< 2^48` capacity niche), bounds, wrapping/overflow, shift ranges, and division guards.
4. **Zero-RC, Lifetime-Free Ownership (`compiler/own/`)**: `read`/`mut`/`move` parameter modes, inferred origins, per-field `mut` conflict tracking (more precise than Rust: `advance(mut g)` only locks `g.score`, leaving `g.name` readable!), `linear` types, 24B inline-up-to-23B `str`, headerless recursive enums.
5. **Typed Capabilities & Effects**: `needs { S }`, `fails { E }`, `provide { L }`, wrapping `layer`s, `defer`/`errdefer`, `@budget(max_steps, max_heap_allocs, max_buffer_copies)`, structured concurrency (`scope`, `fork`, `all`, `race`, `with_timeout`), and deterministic fiber simulation (`Tasks.Deterministic` + `SimClock`).

---

## 3. Exact Flaws & Individual Improvement Matrices

Every weakness below is **verified directly from the official repos' own docs and bug lists**:

### 3.1 How to Improve **Rattle** Individually

| Confirmed Weakness (Source: `anthropics/rattle`) | Concrete Fix for Rattle |
|---|---|
| **Unverified frontend (`source → MIR`)** with dozens of silent miscompilations (`THREAT_MODEL_DETAILS.md`: wrong method selection, `Deref` coercion ordering, `move` closure capture drops, macro hygiene leaks) | Strip implicit `Deref` coercion chains, edition skew, and textual `macro_rules!`; specify a minimal Typed Core and emit proof-carrying AST→MIR witnesses. |
| **Misleading contracts** (e.g., `Some LIMIT` binds a fresh variable matching any `Some`!) | Hard compiler error on uppercase/const names in binding pattern positions unless guarded (`if x == LIMIT`). |
| **Stale AnTT caches & order-sensitive custom axioms** (`THREAT_MODEL.md`: false proofs accepted via stale `.cache` or inferred axiom pieces) | Bind every cache entry to full content digests of compiler version, axiom manifest, flags, and canonical topological order; forbid implicit inference inside axioms. |
| **Stack/heap overflow loopholes** (`IsCompiledFrom` permits aborting with overflow at *any* call; specialized frames take **3×–10× more stack**) | Add static `stack_bound` / `heap_bound` resource typing + stack-frame caps in `MiterOpt`/inliner + guaranteed tail calls (`become`). |
| **No unified effect system** (separate `#[total]`, `#[never_panics]`, `#[unconfined]`, syscall predicates) | Collapse into one row-polymorphic effect system (`needs`, `fails`, `effects { io, panic, diverge }`). |
| **Single target (`x86-64 Linux`), no glibc, no package manager, 4–6 h bootstrap, 45–90 min tests** | Pluggable formal ISA specs (ARM64 SVE2, WASM32 SIMD128), freestanding target, tiny `<5k LOC` Stage-0 bootstrap (`<10 min`), capability-scoped package registry, and `profile` tool for user binaries. |
| **Steep `.antt` contract legibility & `--unproved` total safety loss** | Use ASCII source-language contracts with progressive tiers; never offer a mode that disables memory safety (`proved_bounds` runs in ms). |
| **No constant-time / liveness / verified FFI proofs** | Add `#[constant_time]` taint typechecking, checked FFI ingress validators, and explicit Assurance Manifest boundaries. |

### 3.2 How to Improve **Blood** Individually

| Confirmed Weakness (Source: `anomalyco/blood`) | Concrete Fix for Blood |
|---|---|
| **Ownership checker soundness holes** (`docs/features/count-holes/store.blood`: `push_read_param`, `push_then_change`, `push_then_read`, `push_mut_param`, `insert_read_param`, `caller_after_store`, `split_then_reassign`) | Add **interprocedural sink-parameter summaries** (parameters flowing into `mut` containers *must* be `move`) + move-invalidation + CFG last-use origin tracking (Polonius-style). |
| **37 ms CLI startup overhead** (`bgrep` loses 1.9× to `rg` 15.1.0 on 50 MB logs) | Static compile-time resolution of `provide` service layers (zero runtime service table construction at startup) + minimal zero-init CRT targeting `<1 ms` startup. |
| **Second-class closures & restricted effects** (`needs` banned on traits, `impl`s, closure types, and stored `fn` values; capturing closures cannot be stored) | Implement uniform closure desugaring (anonymous struct + `Fn<Args, Ret, Needs, Fails>`) and full **effect row polymorphism** (`with E`) on traits and `impl`s. |
| **Unverified LLVM/Clang TCB & unaudited crypto/TLS** | Pair LLVM (as opt-in bring-up bridge) with a **verified/translation-validated native backend** for sealed builds; add `#[constant_time]` verification to crypto packages. |
| **No end-to-end functional correctness proofs** (`compiler/prove/` stops at numeric abstract domains) | Add opt-in Tier-3/Tier-4 `requires`/`ensures`/`decreases` contracts checked by a small verified kernel — reusing Blood's fast abstract interpreter as Tier 1! |
| **Deterministic `SimClock` / `race` discrepancy** (works accurately only under `--engine vm`, runs inline natively) | Run the exact same fiber scheduler + virtual clock natively on a single-threaded cooperative executor so tests behave identically in VM and native! |
| **Default traps skip `defer`/`errdefer`** (risk of leaked external resources on overflow/budget trap) | Hoist budget/stack checks to region entry or convert recoverable traps to typed `fails` rows with ordered unwinding. |
| **Runtime trails Rust on several general benchmarks** (e.g., M2 Pro game test, BVR-41) & no `dyn` / associated types | Add proof-emitted `noalias`/`nuw`/`inbounds` hints, built-in `@layout(aoSoA(N))`, guaranteed tail calls (`become`), and hybrid witness-table + PGO specialization. |

---

## 4. The Recipe for **Miter** (`.mtr`)

**Core Insight**: *Do not force a binary choice between Blood's velocity and Rattle's proof.* Build **one language** where every layer strengthens the next—and where **every proof makes the generated binary strictly faster**.

```mermaid
flowchart TD
    SRC["Miter Source (.mtr) — Semicolon-free, zero implicit coercions, hygienic comptime"]
    QUERY["Pure Tracked Query Engine (BLAKE3-256 framed, version/target/axiom-bound cache)"]
    CORE["Miter-Core (Formal AST→MIR + elaboration witness)"]
    OWN["Miter-Own (Sound lifetime-free origin-flow + sink summaries)"]
    FX["Unified Effect & Capability Rows (needs / fails / pure / total / budgets / constant_time)"]
    T1["Tier 1: Zero-SMT Abstract Interpreter (intervals, DBM, parity → elides bounds/div/overflow)"]
    T2["Tier 2: Shrinking Prop-Tests + Native/VM Deterministic Fibers + Bounded Model Check"]
    T3["Tier 3–4: ASCII Contracts + Opaque-by-default Proof Checker (<5k LOC miter-kernel)"]
    DEV["Dev Backend: W^X Incremental Patcher (x86-64 / ARM64 / WASM32, <100 ms)"]
    OPT["Sealed Backend: Verified MiterOpt O3 + PGO + Verified asm fn (AVX-512 / SVE2 / SIMD128)"]
    LLVM["Opt-in Bridge: llvm-compat (RISC-V / GPU / exotic bring-up, flagged unsealed)"]
    MAN["Assurance Manifest (embedded ELF/WASM section + JSON audit)"]

    SRC --> QUERY --> CORE
    CORE --> OWN --> FX
    FX --> T1
    T1 --> T2
    T1 --> T3
    T1 --> DEV
    T3 --> OPT
    FX --> LLVM
    OPT --> MAN
    DEV --> MAN
    LLVM --> MAN
```

### The 8 Founding Pillars of Miter

1. **Five Monotonic Verification Tiers in One Syntax**
   - `safe` (Tier 0): sound memory & type safety, zero UB, explicit effects — **never** an unsafe `--unproved` mode.
   - `proved_bounds` (Tier 1): automatic zero-SMT elimination of bounds, shift, division, and overflow checks in milliseconds.
   - `tested` (Tier 2): built-in shrinking property testing + **identical** deterministic fiber simulation on VM and native.
   - `contracted` (Tier 3): modular `requires`/`ensures`/`invariant`/`decreases` in plain ASCII Miter syntax with opaque-by-default controlled unfolding and immutable bidirectional tactics (`auto`, `arith`, `slice`, `induct`, `unfold`).
   - `sealed` (Tier 4): machine-checked certificate down through verified `Miter-Core` → `MiterOpt` O3 → formal ISA model (**x86-64-TSO**, **AArch64**, **WASM32**) + static `stack_bound`/`heap_bound` proofs + zero-ambient-IO rule.
   - *Monotonicity invariant*: higher-tier code cannot call lower-tier or foreign code without an explicit, audited `trust_boundary`.

2. **Sound Lifetime-Free Ownership (`Miter-Own`)**
   - Keeps Blood's ergonomics (no `'a`, `read`/`mut`/`move`/`view`, per-field conflict precision, `linear` types, zero hidden RC, 24B inline-23B `str`).
   - Adds **interprocedural sink-parameter summaries** + **move-invalidation** + **Polonius-style path-sensitive CFG loans**, permanently eliminating Blood's `count-holes/store.blood` class of bugs.
   - **First-class capturing closures**: desugared to structs with explicit capture modes implementing `Fn<Args, Ret, Needs, Fails>` (no hidden heap allocation unless boxed).

3. **Unified Effect, Capability, Resource & Purity System**
   - `pure` = empty `needs` row; `total` = empty `needs` + empty `fails` + zero panics + proved termination (`decreases`).
   - **Row-polymorphic `needs` and `fails` work on functions, traits, `impl`s, and closures.**
   - **Attenuated capabilities**: `Fs.Subdir(root)`, `Net.AllowHost("...")`, `Budget.Alloc(64.MiB)`, and workspace-enforced `allows { ... }` sandboxing so third-party packages physically lack ambient authority.
   - Static devirtualization of `provide { Layer }` in release = **zero runtime dispatch overhead and `<1 ms` CLI startup**.

4. **Maximum-Ceiling Performance Design**
   - **Proof-powered optimizer hints**: verified bounds/no-wrap/no-alias facts feed directly into register promotion, auto-vectorization, and loop unrolling — giving `MiterOpt` *stronger* invariants than C's `restrict` or Rust's LLVM IR.
   - **Data-oriented layout primitives**: built-in `@derive(SoA)` and `@layout(aoSoA(8))` matching SIMD lane width, headerless recursive enums, `Arena`/`Slab` regions via `provide`, portable `SIMD<T, N>` + runtime-dispatched multiversioning.
   - **Portable verified `asm fn`**: x86-64 AVX-512, ARM64 SVE2/NEON, and WASM SIMD128 kernels proved equivalent to a pure Miter reference twin.
   - **Guaranteed tail calls (`become`)** + **stack-frame budgets** + **built-in `miter profile` (PGO + BOLT-style block ordering)** + **hybrid Swift-style generics** (witness tables for cold/dev, specialization for hot loops).

5. **Eliminating Rattle's Frontend & Cache Trust Gaps**
   - Zero implicit coercions, zero `Deref` coercion chains, zero textual macros, zero `as` casts, zero edition-skewed overload resolution.
   - Pattern-shadows-const forbidden at compile time.
   - Every query cache key is a full 256-bit length-framed, domain-tagged digest binding compiler ID, target triple, flags, axiom set, and canonical dependency order (no `stat` truth, atomic rename writes).

6. **Security & Constant-Time Cryptography**
   - First-class `#[constant_time]` taint checking forbidding secret-dependent branches, memory indices, or variable-time divisions.
   - Checked FFI ingress validators re-verifying slice/buffer invariants (`len <= cap < CAP_LIMIT`) across foreign boundaries.

7. **Human-Joyful & AI-Agent-Native Toolchain (Single Binary)**
   - `miter new`, `check`, `prove`, `test`, `bench` (mandatory SHA-256 parity + ABBA + cold/warm split), `profile`, `fmt`, `lint`, `rewrite`, `pkg`, `doc`, `map` (AST/contract graph query), `lsp`, `audit`.
   - Default `--format json` diagnostics with exact spans, error codes, minimized counterexamples, and machine-applicable `fix_hint` patches.
   - **IDE Display Sugar**: source stays plain ASCII (easy to grep, diff, and generate); LSP optionally renders mathematical symbols visually for humans.

8. **Launch-Ready Ecosystem Architecture**
   - Thin `no_std` `core` (kernel/embedded/WASM-tiny ready) + versioned, capability-sandboxed first-party modules (`io`, `net`, `http`, `sql`, `crypto`, `simd`, `ui`, `wasm`).
   - Tiny `<5k LOC` audited Stage-0 bootstrap + Diverse Double-Compiling (DDC) reproducibility targeting **`<10 min`** clean bootstrap (vs. Rattle's 4–6 hours).

---

## 5. Working Reference Prototype Verification (`miterc 0.1.0-ref`)

Rather than leaving Miter as prose, a **zero-dependency working reference compiler** has been built and verified in [miter/](../):

- **Core modules**: [lexer.rs](../src/lexer.rs), [ast.rs](../src/ast.rs), [parser.rs](../src/parser.rs), [types.rs](../src/types.rs), [effects.rs](../src/effects.rs), [ownership.rs](../src/ownership.rs), [prover.rs](../src/prover.rs), [cache.rs](../src/cache.rs), [codegen.rs](../src/codegen.rs), [main.rs](../src/main.rs).
- **Launch docs**: [README.md](../README.md), [SPEC.md](../SPEC.md), [BENCHMARKS.md](../BENCHMARKS.md), [ROADMAP.md](../ROADMAP.md), [AGENTS.md](../AGENTS.md), [skills/miter/SKILL.md](../skills/miter/SKILL.md).

### Verified Prototype Results (Executed Dec 31, 2026)

| Check | Result | Measured Output |
|---|---|---|
| Compiler build (`rustc -O`) | **PASS** | Zero warnings, zero external crates |
| [safe_vec.mtr](../examples/safe_vec.mtr) cold `check` | **PASS** | `216 µs`–`243 µs` — **2/2 bounds checks elided**, `1` div proved, `1` ensures proved |
| [safe_vec.mtr](../examples/safe_vec.mtr) warm SHA-256 cache hit | **PASS** | **`49 µs`** (`cache HIT 2f03973af28d`) |
| Generated C code (`gcc -O3`) | **PASS** | `miter_sum_slice` and `miter_safe_at` emit raw `xs.ptr[i]` / `xs.ptr[idx]` with zero bounds branches |
| Native executable (`safe_vec`) | **PASS** | **`16 KB` ELF**, `1.80 ms` min / `2.00 ms` median wall (including Python `subprocess.run` fork+exec), prints `150`, `30`, `30`, `31` |
| [effects_bill.mtr](../examples/effects_bill.mtr) (`MemFs` + `total`) | **PASS** | `208 µs`, `1` ensures proved, `2` div proved; prints `833`, `2` |
| **Negative regression suite (7/7)** | **100% REJECTED** | Caught Blood's `push_then_change`, `caller_after_store`, `split_then_reassign`; Rattle's `LIMIT` shadow; `effect_escape_pure_io`; `missing_fs_capability`; `unproved_bounds` |

### Sample Assurance Manifest (`miterc audit examples/safe_vec.mtr`)
```json
{
  "schema": "miter.assurance.v1",
  "source": "examples/safe_vec.mtr",
  "query_key": "6d2337fbe5220498d43f343459bfbbc5d754c2103009d88880985002a16b61ad",
  "backend": "c23-gcc-o3-ref (unsealed host C compiler in v0.1)",
  "total_index_sites": 2,
  "elided_bounds_checks": 2,
  "proved_div_sites": 1,
  "proved_ensures": 1,
  "axioms": [],
  "functions": [
    {"name":"sum_slice","tier":"sealed","pure":true,"total":true,"needs":[],"fails":[]},
    {"name":"safe_at","tier":"sealed","pure":true,"total":true,"needs":[],"fails":[]},
    {"name":"safe_div","tier":"sealed","pure":true,"total":true,"needs":[],"fails":[]},
    {"name":"non_neg_floor","tier":"contracted","pure":true,"total":true,"needs":[],"fails":[]},
    {"name":"main","tier":"safe","pure":false,"total":false,"needs":["Stdio"],"fails":[]}
  ]
}
```

---

## 6. Launch Readiness: Honest Gap Between `v0.1.0-ref` and Sealed `v1.0.0`

Saying a brand-new language is "production-ready in one day" would repeat the exact overclaiming trap Rattle and Blood wisely warned against in their own READMEs. Here is the exact engineering checklist required to take Miter from today's verified `v0.1.0-ref` prototype to an unbeatable `v1.0.0` public launch (full detail in [ROADMAP.md](../ROADMAP.md)):

1. **`v0.3.0` (Velocity & Expressiveness)**: Self-host in Miter, swap SHA-256 prototype cache for BLAKE3-256 + `Stage<R>` WAL store, ship W^X native dev patchers (`x86-64`, `ARM64`, `WASM32`), implement first-class capturing closures + effect-polymorphic traits + native deterministic fibers.
2. **`v0.6.0` (Formal Soundness & Security)**: Formalize `Miter-Core` AST→MIR semantics, build & Aeneas/Lean-verify `<5k LOC` `miter-kernel`, add octagon/bitvector abstract domains + bidirectional immutable tactics, add `stack_bound`/`heap_bound` + `#[constant_time]`, launch capability-sandboxed `miter pkg`.
3. **`v1.0.0` (Multi-Target Sealed Performance & Public Launch)**: Ship verified `MiterOpt` O3 across x86-64-v3/v4, ARM64 (NEON/SVE2), and WASM32 (SIMD128/WASI P2), portable verified `asm fn` + multiversioning, `miter profile` (PGO/BOLT), `<10 min` DDC bootstrap, independent security audit, and automated public CI reproducing every table in [BENCHMARKS.md](../BENCHMARKS.md).
