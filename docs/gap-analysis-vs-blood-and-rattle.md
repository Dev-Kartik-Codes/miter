# Brutal Test & Gap Analysis: **Miter `0.2.0-frontier`** vs. **Blood `v0.0.28`**, **Rattle**, **Rust `1.100`**, and **C (`gcc 13.3`)**

> **Date**: December 31, 2026  
> **Test Host**: Ubuntu 24.04 x86-64, 4 vCPU, 15 GiB RAM, 85 GiB free disk, `avx2` / `bmi2` / `sse4_2`  
> **Live Compilers Executed**:
> - **Miter**: `miterc 0.2.0-frontier` (`Dev-Kartik-Codes/miter` @ `0ca8542`)
> - **Blood**: **`blood 0.0.28 (#de7e0ab5)`** — official Linux x86-64 release tarball, **SHA-256 verified** against `SHA256SUMS.txt`
> - **Rust**: `rustc 1.100.0`
> - **C**: `gcc 13.3.0`
> - **Rattle (`anthropics/rattle`)**: **NOT executed live** — no prebuilt GitHub releases exist, and bootstrapping requires **32 GiB RAM / 12 cores / 4–6 hours** (exceeds this 15 GiB / 4-core VM). Audited against its real test suites (`rattle/tests/programs/*`, `tests/errors/*`, `tests/prover/*`, `tests/dialect/*`).

> **Bottom-Line Verdict**: **Right now, Miter is a promising concept-demonstrator prototype—NOT a competitor to Blood `0.0.28`, Rattle, Rust, or C.** Empirical testing exposed **11/14 bypassed adversarial soundness exploits**, **7/10 silent type-checker false-passes**, **12/14 failed core language features**, and a **2.51× runtime loss vs. Blood `0.0.28` & Rust** on a tight integer loop. Blood `0.0.28` also turned out **substantially stronger** than older docs suggested.

---

## 1. Live Measured Benchmarks (Exact Output Parity Verified)

### 1.1 Startup Latency (`hello`, 30 runs, 3 warmups)
| Language / Binary | Size | Min | Median | Max | Notes |
|---|---|---|---|---|---|
| **C (`gcc -O3`)** | `16 KB` | `1.84 ms` | `1.95 ms` | `2.23 ms` | Baseline |
| **Miter `0.2.0` (C23)** | `16 KB` | `1.87 ms` | `1.94 ms` | `2.47 ms` | Transpiled to C23 |
| **Blood `0.0.28` `-O3`** | `155 KB` | `1.87 ms` | `2.01 ms` | `2.38 ms` | **Correction**: minimal Blood binaries do **NOT** suffer `37 ms` startup (that was specific to `bgrep`!) |
| **Rust `1.100.0` `-O`** | `4.3 MB` | `2.25 ms` | `2.47 ms` | `3.29 ms` | Dynamic/libstd init |

### 1.2 Compute Throughput (`lcg_sum` 50M iterations, `% 2^31`, exact output `374732736`, 7 runs)
| Language / Flags | Binary | Min | Median | Max | Relative to Blood |
|---|---|---|---|---|---|
| **Blood `0.0.28` `--opt 3` (`@overflow(wrap)`)** | `191 KB` | **`79.70 ms`** | **`80.34 ms`** | `84.41 ms` | **1.00× (Fastest!)** |
| **Rust `1.100.0` `-O` (unchecked)** | `4.3 MB` | `79.93 ms` | `80.62 ms` | `82.58 ms` | `1.00×` |
| **Rust `1.100.0` `-O` (checked)** | `4.3 MB` | `80.33 ms` | `81.74 ms` | `85.17 ms` | `1.02×` |
| **C (`gcc -O3`, `uint64_t`)** | `16 KB` | — | `101.58 ms` | — | `1.26×` slower |
| **C (`gcc -O3`, `int64_t`)** | `16 KB` | `195.91 ms` | `196.92 ms` | `198.22 ms` | `2.45×` slower |
| **Miter `0.2.0` (`gcc -O3`, `int64_t`)** | `16 KB` | `195.29 ms` | **`201.94 ms`** | `212.22 ms` | **`2.51×` slower (LACKS LLVM/native strength reduction!)** |

**Why Miter lost by 2.51×**:
1. Miter delegates codegen to C23 + `gcc -O3` on signed `int64_t`. GCC emitted sign-handling code for `% 2147483648` instead of LLVM's optimal mask/shift lowering.
2. **`src/egraph.rs` is NOT wired into `src/codegen.rs`** — it only prints optimization reports in `miterc opt`!
3. Miter `lcg_sum` passed UBSan (`rc=0`) only *by coincidence* (because `s < 2^31` kept `s * 1103515245 < i64::MAX`), **not** because Miter verified overflow freedom.

### 1.3 Compile & Check Latency (`lcg_sum`, single file)
| Tool | Wall Time | Note |
|---|---|---|
| Miter `check` (cold / warm) | `3.1 ms` / `2.6 ms` | Tiny toy frontend; no stdlib or workspace graph |
| Blood `0.0.28` `check` (cold / warm) | `124.6 ms` / `8.9 ms` | Full workspace + stdlib + query DB |
| C `gcc -O3` | `82.0 ms` | Full native compile |
| Miter `build` (C23 + `gcc -O3`) | `88.2 ms` | Dominated by `gcc` |
| Rust `rustc -O` | `153.5 ms` | Full LLVM optimize |
| Blood `0.0.28` `build --dev` | `579.5 ms` | First dev build (subsequent patches faster) |
| Blood `0.0.28` `build --opt 3` | `2,382 ms` | Full LLVM `-O3` (`hello`: `1,171 ms`) |

### 1.4 Live Test of Blood `0.0.28`'s Own `count-holes` & Built-in Property Testing
- **Factual correction on Blood `0.0.28`**: running `blood check` directly against `anomalyco/blood/docs/features/count-holes/*.blood` showed Blood `0.0.28` **refused 13 definitions in `store.blood`, 26 in `index.blood`, and 6 in `views.blood`!** Blood is actively closing those documented holes rapidly.
- **Blood `0.0.28` property testing**: `blood test` executed in the VM, found a bug at `rows = 535`, **auto-shrank to `rows = 1` in `14/192` probes**, emitted `--replay 'bt1_28_b_prop.all rows fit on pages_0_1' --engine vm`, and printed local stack frames. Miter has **none of this**.
- **Blood `0.0.28` WASM**: `--target wasm32-unknown` worked up to linking; only failed because `wasm-ld` is not installed on this VM.

---

## 2. Adversarial Soundness Audit: **11 / 14 Exploits Bypassed Miter!**

Every exploit below was executed directly against `miterc 0.2.0-frontier`:

| # | Exploit Test | Expected | Actual Result | Root Cause (Where Miter Lacks) |
|---|---|---|---|---|
| 1 | `exp1_total_infinite_loop` (`while i >= 0 { i = i + 1 }`) | Reject | **BYPASSED (`[ok]`)** | `total fn` never checks termination or `decreases` measures! |
| 2 | `exp2_signed_div_min_neg1` (`requires { b < 0 }`, `a / b`) | Reject | **BYPASSED (`[ok]`)** | Prover only checks `b != 0`; misses `INT64_MIN / -1` overflow trap! |
| 3 | `exp3` (`miterc opt` on `(x * 8) / 8`) | Refuse `no_wrap` | **UNSOUND CERT** | `egraph.rs` blindly trusts `f.tier >= Contracted && f.is_total` as `no_wrap_proved=true` **even though `prover.rs` never proved `x * 8 <= i64::MAX`!** (`miterc check` caught weak `ensures`, but `miterc opt` lied!) |
| 4 | `exp4_ownership_aliasing_mut` (`swap_bad(mut v, mut v)`) | Reject | **BYPASSED (`[ok]`)** | `ownership.rs` does not check duplicate/aliased `mut` arguments! |
| 5 | `exp5_ownership_view_escape` (`return view local_arr`) | Reject | **BYPASSED (`[ok]`)** | No check forbidding returning views whose origin is a local variable! |
| 6 | `exp6_ownership_double_move_loop` (`out.push(a)` in `while`) | Reject | **BYPASSED (`[ok]`)** | `ownership.rs` checks loop body once without fixed-point / move-across-iteration check! |
| 7 | `exp7_ct_unnamed_secret_bypass` (`pw` instead of `secret_key`) | Reject | **BYPASSED (`[ok]`)** | `security.rs` guesses secrets via substring `"secret"`/`"key"`/`"nonce"` instead of a real `Secret<T>` taint type! |
| 8 | `exp8_ct_loop_secret_bypass` (`while i < secret_n`) | Reject | **BYPASSED (`[ok]`)** | `security.rs` checks `if` conditions, indices, and `/`, but **forgets `while` loop conditions**! |
| 9 | `exp9_bounds_mutate_index_in_loop` (`i = i + 100; xs[i]`) | Reject | **CAUGHT** | `invalidate_var("i")` properly dropped `i < xs.len`. |
| 10 | `exp10` / `signed_overflow_in_sum_slice` (`@tier(sealed) total fn a + b`) | Reject | **BYPASSED (`[ok]`)** | Zero integer overflow verification on `+`, `-`, `*`! |
| 11 | `exp11_ownership_alias_let_copy` (`let b = a; out.push(a); b.push(4)`) | Reject | **BYPASSED (`[ok]`)** | `let b = a` doesn't transfer ownership out of `a` or track aliasing! |
| 12 | `exp12_prover_early_return_ensures_bypass` (`if x == 0 { return -999 }; x + 100`) | Reject | **BYPASSED (`[ok]`)** | `prover.rs` only verifies `ensures` against the block `tail`, **ignoring early `return` statements!** |
| 13 | `exp13_sealed_calls_unsealed_safe` (with IO) | Reject | **CAUGHT** | Caught by `E_EFFECT_IN_PURE` (only because callee needed `Stdio`!). |
| 14 | `exp14_brand_reassign_or_copy` (`let id_copy = id1; brand_get(g2, id_copy)`) | Reject | **BYPASSED (`[ok]`)** | `brands` map does not propagate provenance through `let` copies or function returns! |

---

## 3. Type-Checker False-Pass Audit: **7 / 10 Bugs Silently Passed!**

| Test Case | Actual Result | Missing Check in `src/types.rs` |
|---|---|---|
| `unknown_fn_silent_pass` (`totally_nonexistent_fn(123, 456)`) | **FALSE-PASS (`[ok]`)** | Returns `None` instead of emitting `E_UNKNOWN_FN`! |
| `undefined_var_silent_pass` (`ghost_var_does_not_exist`) | **FALSE-PASS (`[ok]`)** | Returns `None` instead of emitting `E_UNDEFINED_VAR`! |
| `bad_assign_type` (`let mut x: i64 = 1; x = "hello"`) | **FALSE-PASS (`[ok]`)** | `Stmt::Assign` never compares RHS type with LHS variable type! |
| `sealed_calls_safe_pure` (`@tier(sealed)` calling `@tier(safe)`) | **FALSE-PASS (`[ok]`)** | `SPEC.md`'s monotonic assurance rule is **never implemented in code!** |
| `local_elem_escape` (`let e = v[0]; e` for nested Vec) | **FALSE-PASS (`[ok]`)** | No `Vec<Vec<T>>`, `Option`, or `elem_across_clear` ownership model! |
| `div_by_zero_safe_tier` (`a / b` unchecked) | **FALSE-PASS (`[ok]`)** | `codegen.rs` emits raw C `/` (UB!) instead of checked trap in `safe` tier! |
| `bool_if_nonbool` (`if 42 { 1 } else { 0 }`) | **FALSE-PASS (`[ok]`)** | `Expr::If` and `Expr::While` never verify condition type is `bool`! |
| `missing_return_in_fn` | Rejected (`E_TYPE_MISMATCH`) | Working |
| `float_missing` (`let x = 3.14`) | Rejected (`E_PARSE`) | Lexer lacks floats |

---

## 4. Core Language Feature Completeness (14 Tests)

| Feature | **Miter `0.2.0`** | **Blood `0.0.28`** | **Rattle (Repo Audit)** |
|---|---|---|---|
| Recursion (`fib(10) = 55`) | **PASS** (runs!) | **PASS** | Supported |
| Struct literal & fields | FAIL (parse) | **PASS** | Supported |
| Generics (`fn id<T>`) | FAIL (parse) | *(syntax: needs `move`)* | Supported (Swift witnesses + spec) |
| `for i in 0..10` ranges | FAIL (parse) | **PASS** | Supported |
| Closures & HOFs | FAIL (lex `\|`) | **PASS** | Supported |
| Floating-point `f64` | FAIL (parse) | **PASS** | Supported (proved ray tracer!) |
| Bitwise ops (`<<`, `>>`, `&`, `\|`, `^`) | FAIL (lex) | **PASS** | Supported |
| Slice ranges (`xs[1..3]`) | FAIL (parse) | **PASS** | Supported |
| Traits / `impl` | FAIL (parse) | **PASS** | Supported + `dyn` |
| Modules / imports | FAIL (parse) | **PASS** (full-path) | Supported (`use`, crates) |
| Concurrency (`scope`/`fork`/`race`) | FAIL (type) | *(needs `main` root)* | Supported (Iris + Ghost Signals + deadlock-free) |
| `Map` / `Vec` heap containers | **FAKE PASS** | **PASS** | Supported (`core`/`alloc`/`std`) |
| `try`/`catch` error matching | FAIL (type) | **PASS** | `Result<T, E>` + `?` |
| `extern "C"` / inline `asm fn` | FAIL (parse) | **PASS** | Verified `asm fn` (AVX-512) |

---

## 5. Deep Comparison Gaps vs. **Blood `0.0.28`** & **Rattle**

### Where Miter Lacks vs. **Blood `0.0.28`**
1. **Runtime speed**: **2.51× slower** on `lcg_sum` because of C23/`gcc` instead of LLVM/native optimizing IR.
2. **Real tooling**: Blood ships `new`, `test` (`--fuzz`, `--replay`, `--asan`/`--tsan`/`--ubsan`), `build` (`--dev`, `--opt 3`, `--lto`, `--pgo`), `lint --fix`, `map`, `show`, `profile`, `bench`, `pkg`, `toolchain`, `rewrite --to`, `lsp`, `guide`, `cache`, `--store-branch`. Miter has only a single-file CLI.
3. **Ecosystem & Stdlib**: Blood ships `std`, `ui`, `bsqlite`, `pg`, `http`, `grpc`, `regex`, `json`, `crypto`, `compress`, `wasm32`. Miter has only `println` and stubbed `Fs.write`.
4. **Property testing & deterministic simulation**: Shrinking `std.Tape` tests + VM fiber scheduler + exact `--replay`. Miter has zero.

### Where Miter Lacks vs. **Rattle** (Repo Audit)
1. **No real proof assistant or machine-checked kernel**: Rattle's `AnTT` checks **230k+ Mathlib theorems** and carries proofs through **`IsCompiledFrom`** down to a Linux-booting **x86-64 processor model** (`x86-model`). Miter's `prover.rs` is a ~400-line interval checker and `egraph.rs`'s proof log is unverified strings.
2. **No Polonius-level borrow checker or real memory model**: Rattle handles full Rust lifetimes, `Pin`, `unsafe` verification, `Cell`/`Mutex`, and verified `Vec`/`String`/`Box`.
3. **No verified optimizing backend or verified `asm fn`**: Rattle achieves `~1.5× libdeflate` with verified AVX-512 assembly and `0.9–1.0× Embree` with a verified path tracer.
4. **No self-hosting or byte-for-byte DDC bootstrap**: Rattle rebuilds itself 4× until two O3 builds match byte-for-byte.
5. **No multi-file / Bazel-grade crate graph or Rust dialect migration**.

---

## 6. Prioritized Fix Plan (Exact Order to Turn Miter Real)

### **P0 — Fix Every Soundness Lie & False-Pass Immediately (1–2 days)**
1. **Fail-closed typechecker (`src/types.rs`)**: emit `E_UNKNOWN_FN`, `E_UNDEFINED_VAR`, `E_ASSIGN_TYPE_MISMATCH`, `E_COND_NOT_BOOL`, and enforce `callee.tier >= caller.tier` (`E_TIER_VIOLATION`).
2. **Close all 11 exploit gaps**:
   - Check early `return` paths against `ensures` (`prover.rs`).
   - Check `INT64_MIN / -1` and integer overflow (`+`, `-`, `*`) before stamping `no_wrap` or `sealed`.
   - Remove the bogus `f.tier >= Contracted && f.is_total` shortcut in `egraph.rs` — **only unlock `cancel_mul_div` when `ProofCert` genuinely carries a proved `no_wrap` token!**
   - Add duplicate-`mut` aliasing check, `view_escapes` return check, loop-fixed-point move check, and `let b = a` move/alias tracking in `ownership.rs`.
   - Add a real `Secret<T>` type + `while` condition taint check in `security.rs` (drop variable-name substring guessing!), and propagate `brands` through `let` copies and calls.
   - Require `decreases <expr>` on every `while` loop and recursive call inside `total fn`.
   - Emit checked division/overflow traps in `safe` tier (`codegen.rs`) instead of raw C UB!

### **P1 — Beat Blood `0.0.28` on Speed & Core Expressiveness (1–2 weeks)**
1. **Wire `egraph.rs` into `codegen.rs` + add `x % 2^k → x & (2^k - 1)`** (for `x >= 0`) **and switch native release backend to LLVM IR or QBE/Cranelift** so Miter hits **≤ 80 ms** (matching/beating Blood `0.0.28` and Rust on `lcg_sum`!).
2. **Complete the core language**: `f64`, bitwise operators, `struct`/`enum` codegen + exhaustive `match`, `for i in a..b`, slices `xs[a..b]`, generics `<T>`, traits/`impl`, first-class closures, heap `Vec`/`Map`/`str`, multi-file `import`, and real `try`/`catch`.
3. **Add `miterc test` with built-in property shrinking & deterministic replay**, matching Blood `0.0.28`'s killer UX.

### **P2 — Machine-Checked Kernel & Real Proof Story (1–3 months)**
1. Build a **standalone, zero-search proof-certificate checker (`miter-kernel`)** that *actually* rechecks `egraph.rs` rewrite certificates and `prover.rs` interval/DBM witnesses.
2. Expand `spec-audit` from single tail expressions to full CFGs, loops, and branches — flagging weak `modifies` frames as well as numeric constants.
3. Add real `Blood`-class benchmark suites (`vec_sum_i64`, `json_parse`, `blake3`, `heapsort`, `nbody`, `bgrep`-style scan) directly into CI.

### **P3 — Heterogeneous, Self-Hosted, Verified `v1.0`**
Self-hosting, W^X dev patcher, OxCaml modal kinds, `Lexa` zero-cost effect lowering, `tile`/`schedule` GPU/NPU lowering, formal ISA verification, and third-party security audit.

---

## 7. P0 + P1 Fix Verification Update (`v0.3.0-hardened`, branch `fix/p0-soundness-and-p1-perf`)

All **P0 soundness/security lies**, all **fail-closed type-checker false-passes** (except unimplemented container types), nested generic `>>` parsing, bitwise operators, `decreases { expr }`, **and** the `lcg_sum` performance gap have been closed and verified:

### 7.1 Closed Exploits & False-Passes (**28 / 28** negative tests assert **exact** expected error codes)
- **Closed (`prover.rs`)**: `exp1` (`E_NON_DECREASING_LOOP`, recursive mutation/step check + `decreases { expr }`), `exp2` (`E_DIV_OVERFLOW_UNPROVED` for `INT64_MIN / -1`), `exp10` (`E_OVERFLOW_UNPROVED` via exact `i128` intervals + explicit `@overflow(wrap)`), `exp12` (`E_EARLY_RETURN_ENSURES`), `tc_hidden_loop_bound_mutation` (`E_NON_DECREASING_LOOP`).
- **Closed (`egraph.rs`)**: `exp3` — removed bogus `f.tier >= Contracted && f.is_total` shortcut. `examples/superopt_demo.mtr` now proves `no_wrap_proved=true, kernel_check=PASS` on bounded functions and reports `no_wrap_proved=false` while **refusing `cancel_mul_div`** on `unproved_wrap_refused`. Added `verify_proof_log` validation against `SOUND_RULES` and `<= 2^62` power-of-two shift guard.
- **Closed (`ownership.rs`)**: `exp4` (`E_CALL_ALIAS_MUT` checking both call-site `mut` and callee `param_modes`), `exp5` (`E_VIEW_ESCAPE`), `exp6` (`E_DOUBLE_MOVE_IN_LOOP`), `exp11` (`E_USE_AFTER_MOVE` across `let b = a` non-Copy moves).
- **Closed (`security.rs`)**: `exp7` (removed variable-name substring guessing; real `Secret<T>` type taint catches renamed `pw`), `exp8` (`E_CT_SECRET_LOOP` on `while`), `exp14` (`BrandedVec` provenance propagated across `let` copies and cleared on non-brand reassignment), plus full recursive expression traversal.
- **Closed (`types.rs`)**: `E_UNKNOWN_FN`, `E_UNDEFINED_VAR`, `E_ASSIGN_TYPE_MISMATCH`, `E_COND_NOT_BOOL`, `E_UNKNOWN_METHOD`, `E_TIER_VIOLATION` (`callee_tier < caller_tier`), `Secret<T>` propagation, and JSON backslash escaping fix.
- **Closed (`codegen.rs` & `parser.rs`)**: `miter_div_checked` (`exit 102`), `miter_mod_checked` (`exit 103`), `miter_set_checked` (`exit 101`), UB-free wrapping arithmetic for unproved/`@overflow(wrap)` ops and negation, `>>` splitting in `parse_type` for `Vec<Vec<i64>>`, contextual `tier` keyword, bitwise ops (`<<`, `>>`, `&`, `|`, `^`).

### 7.2 Closed `lcg_sum` 50M Performance Gap (**2.50× faster** than Miter `0.2.0`, matching Blood `0.0.28` & Rust `1.100.0`)
- Added **inductive loop-invariant prover** (`prover.rs`) proving `0 <= s < 2^31`, `0 <= acc < 2^31`, `0 <= i <= i64::MAX`, termination, and `no_wrap_proved: true` on `examples/lcg_sum.mtr` with **no `@overflow(wrap)`**.
- Added **proof-gated `% 2^k → & (2^k - 1)`** (requiring `liv.lo >= 0 && liv.fits_i64()`) + **sound `Z/2^64Z → Z/2^kZ` modular-ring mask deferral** (`codegen.rs`), eliminating loop-carried `%` and `&` instructions cleanly (`UBSan` exit `0`).
- **Interleaved 7-round result (`374732736`)**: Miter `0.3.0` **`81.69 ms` (`@overflow(wrap) &`) / `81.95 ms` (ring `%`, NO wrap)** vs. Blood `0.0.28` `82.87 ms` (`0.99×`), Rust `1.100.0` `83.32 ms` / `83.84 ms`, C `gcc -O3 uint64_t` `104.53 ms`, C `gcc -O3 int64_t` `201.51 ms`, Miter `0.2.0` `204.76 ms`. Binary size: **`16,024 B`** (12× smaller than Blood, 280× smaller than Rust).

### 7.3 Remaining Open Gaps (Honest Accounting)
- **Not yet closed (P1)**: `f64`, `struct`/`enum`/exhaustive `match` codegen, `for i in a..b`, slices `xs[a..b]`, generics `<T>`, traits/`impl`, closures, heap `Vec`/`Map`/`str`, multi-file imports, real `try`/`catch`, `extern "C"` / `asm fn`, structured concurrency, and built-in shrinking/replay property tests (`miterc test`).
- **Not yet closed (P2/P3)**: standalone zero-search `miter-kernel` proof checker (re-verifying `prover.rs` witnesses + `egraph.rs` logs independently), full CFG `spec-audit`, real multi-workload benchmark suite (`json_parse`, `blake3`, `zlib`, `bgrep`, `nbody`, BVH), LLVM/Cranelift native backend for general code, and self-hosting.
- **Note on `local_elem_escape`**: `Vec<Vec<T>>` now parses cleanly, but element-borrow-across-`clear` for heap `Vec<Vec<T>>` awaits full heap container codegen/ownership modeling (P1).

---

## 8. `v0.4.0` Production Foundation Update

Closed in `v0.4.0`:
- **Core language**: `f64` (+ `sqrt`/`fabs`/`sin`/`cos`/`floor`), `struct` declarations/literals/field reads & writes (topologically ordered C structs), `enum` tagged unions with typed payloads, exhaustive `match` (`E_NON_EXHAUSTIVE_MATCH`), `for i in a..b` (auto bounds elision & termination), slice sub-ranges `xs[lo..hi]` (`miter_slice_checked` / proved elision), heap `Vec<i64>`/`Vec<f64>` (`vec_new`, `.push()`, `.pop()`, `.free()`), `E_ARG_TYPE_MISMATCH`, and `extern "C"` FFI (`UnsafeFFI` effect + blocked inside `@tier(sealed)`).
- **Multi-file modules**: cycle-safe `import "rel/path.mtr"` (`src/modules.rs`, `E_IMPORT_CYCLE`) with cache invalidation and starter `std/math.mtr`.
- **Standalone proof kernel (`src/kernel.rs` → `target/miter-kernel`)**: independently checks `.mcert` witness certificates (`NO_WRAP`, `DIV_SAFE`, `NON_NEG_MOD`, `BOUNDS_OK`, `EGRAPH_RULE`) with zero shared code from `miterc`; rejects forged certificates.
- **Property testing (`miterc test`)**: SplitMix64 PRNG, edge-case corpus, POSIX-safe `volatile`/`setjmp` binary shrinking (`100 → 50`, `-100 → -50` in 8 probes), and deterministic `--replay`.
- **Negative suite**: expanded from 28 → **36 / 36** exact diagnostic code checks.
- **Multi-workload benchmarks**: `lcg_sum` (`80.17 ms` vs Blood `82.76 ms` / Rust `82.44 ms`), `orbit_energy` (`585.65 ms` vs C `602.88 ms` / Rust `604.88 ms`), `vec_scan` (`77.10 ms` vs C `64.50 ms` / Rust `70.74 ms`).

**Still genuinely open on the path to `v1.0.0` (do not overclaim)**:
- Generics `<T>` & monomorphization/specialization, traits/`impl`, first-class closures, heap `HashMap`/`String` stdlib, real `try`/`catch` error-value propagation, structured concurrency (`scope`/`fork`/`race`), verified `asm fn` / SIMD intrinsics, `local_elem_escape` for heap `Vec<Vec<T>>`.
- Replacing C23/GCC with an LLVM/Cranelift native backend (+ WASM/ARM64/GPU targets), LSP server, package manager, debugger info, full-CFG `spec-audit`, formally verified (`Lean`/`Rocq`) `miter-kernel`, and byte-for-byte self-hosting bootstrap.


