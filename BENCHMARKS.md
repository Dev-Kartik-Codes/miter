# Miter Reproducible Benchmark Protocol

Both Rattle and Blood attracted scrutiny in December 2026 for preliminary or asymmetric headline benchmarks:
- Rattle's `zlib` and `ray_tracer` benchmarks were preliminary single-CPU runs (AMD Zen 5 / Ice Lake) without portable multi-arch scripts for the ray tracer.
- Blood's `bgrep` headline (`2.37x` vs ripgrep 14 on 50 MB) lost to ripgrep 15.1.0 on 50 MB in independent Linux testing due to `37 ms` startup overhead in `bgrep`, winning only on larger `472 MB` files. *(Correction measured Dec 31, 2026: minimal Blood `0.0.28` `hello` binaries start in **`1.87 ms` min / `2.01 ms` med**, essentially matching C `gcc -O3` at `1.84 / 1.95 ms`! The `37 ms` figure was specific to `bgrep`, not Blood's runtime generally.)*

**Miter forbids uncontextualized headline ratios.** Every launch benchmark MUST report all columns below, verified by SHA-256 stdout parity and ABBA interleaving.

## Mandatory Metrics Matrix

| Suite | Workload Sizes | Rivals (exact flags) | Required Columns |
|---|---|---|---|
| **Startup** | `--version`, empty stdin, tiny 1 KB input | C (`gcc -O3`), Rust (`--release`), Blood (`bgrep`), Rattle | `min`, `p50`, `p99` ms, binary bytes, RSS |
| **Scan / Regex** | 50 MB, 500 MB, 4 GB logs | `rg` latest, Blood `bgrep`, C SIMD, Miter | Throughput GB/s, cold vs warm page cache, startup fraction |
| **Compression (`zlib`)** | Held-out 42-file corpus | `libdeflate`, `zlib-ng`, `ISA-L`, Rattle `zlib`, Blood `std.compress`, Miter | MB/s vs ratio Pareto curve, proof tier |
| **Ray Tracer (`BVH`)** | 27 to 11.4M primitives (incl. BVH build) | Embree 4.4 AVX-512, Rattle `fast`, Rust, Miter AoSoA | Build ms, render ms, pixel MAE, proof tier |
| **Compile & Check** | Cold, noop, 1-line leaf edit, 1-line dep edit, O3+PGO, clean bootstrap | Rust `cargo`, Zig, Blood `blood check`, Rattle `bazel`, Miter | Wall ms, peak RAM, cache hit %, proof check ms |
| **WASM** | `hello`, JSON parser, codec, UI demo | Rust `wasm32`, Blood `wasm32`, TinyGo, Miter | Raw bytes, gzipped bytes, brotli bytes, cold instantiate µs |
| **Safety / Checks Parity** | Same workload with checked vs proved-elided | `rustc -O -C overflow-checks=yes` **and** `=no`, C `-O3 -fno-strict-overflow` | Exact runtime delta & % of checks statically proved away |

## Verified Live Measurements (`v0.3.0-hardened`, Dec 31, 2026)

Host: Ubuntu 24.04 x86-64, 4 vCPU, 15 GiB RAM (`avx2`/`bmi2`/`sse4_2`). Rattle (`anthropics/rattle`) was **not** executed live (no prebuilt releases; bootstrap requires 32 GiB RAM / 12 cores / 4–6 h).

### 1. Startup Latency (`hello`, 30 runs, 3 warmups)
| Language / Binary | Size | Min | Median | Max |
|---|---|---|---|---|
| **C (`gcc -O3`)** | `16 KB` | `1.84 ms` | `1.95 ms` | `2.23 ms` |
| **Miter `0.2` (C23)** | `16 KB` | `1.87 ms` | `1.94 ms` | `2.47 ms` |
| **Blood `0.0.28` (`--opt 3`)** | `155 KB` | `1.87 ms` | `2.01 ms` | `2.38 ms` |
| **Rust `1.100.0` (`-O`)** | `4.3 MB` | `2.25 ms` | `2.47 ms` | `3.29 ms` |

### 2. Compute Throughput (`lcg_sum` 50M iterations, `% 2^31`, exact output `374732736`, 7 interleaved ABBA rounds, 2 warmups)
| Contender | Min | Median | Max | vs. Blood `0.0.28` | Binary Size |
|---|---|---|---|---|---|
| **Miter `0.3.0` (`@overflow(wrap) &`, `gcc -O3`)** | `80.36 ms` | **`81.69 ms`** | `107.10 ms` | **`0.99×`** | `16,024 B` |
| **Miter `0.3.0` (ring-deferred `%`, NO wrap, `gcc -O3`)** | `81.18 ms` | **`81.95 ms`** | `116.21 ms` | **`0.99×`** | `16,024 B` |
| **Blood `0.0.28` `--opt 3` (LLVM)** | `80.37 ms` | `82.87 ms` | `113.74 ms` | `1.00×` | `194,904 B` |
| **Rust `1.100.0` `-O` (unchecked)** | `81.96 ms` | `83.32 ms` | `110.97 ms` | `1.01×` | `4,493,176 B` |
| **Rust `1.100.0` `-O` (checked)** | `80.76 ms` | `83.84 ms` | `110.14 ms` | `1.01×` | `4,493,176 B` |
| Miter `0.3.0` ring (`clang -O3`, NO wrap) | `87.38 ms` | `91.82 ms` | `129.80 ms` | `1.11×` | `16,064 B` |
| C `gcc -O3` (`uint64_t`) | `101.34 ms` | `104.53 ms` | `164.96 ms` | `1.26×` | `15,968 B` |
| C `gcc -O3` (`int64_t`) | `195.77 ms` | `201.51 ms` | `275.01 ms` | `2.43×` | `15,976 B` |
| Miter `0.2.0` baseline (`gcc -O3`, `int64_t %`) | `200.76 ms` | `204.76 ms` | `272.02 ms` | `2.47×` | `16,024 B` |

*(Intermediate step before ring-homomorphism mask deferral: proof-gated `% 2^31 → & 0x7fffffff` alone dropped Miter from `197.76 ms` to `101.89 ms`, matching C `gcc -O3 uint64_t` at `103.90 ms`. Adding exact `Z/2^64Z → Z/2^kZ` ring-mask deferral in `src/codegen.rs` eliminated the loop-carried `and $0x7fffffff` instruction, matching LLVM-backed Blood `0.0.28` and Rust `1.100.0` with **zero C UB** verified via `-fsanitize=undefined -fno-sanitize-recover=all` and **zero `@overflow(wrap)`** required.)*

> **Caveat**: `lcg_sum` is a single tight integer kernel. General workloads (`json_parse`, `blake3`, `zlib`, `bgrep`, `nbody`, floating-point BVH) are **not** yet implemented in Miter.

### 3. Verifier & Regression Suite (`v0.3.0-hardened`)
| Measurement | Value | Notes |
|---|---|---|
| `miterc check examples/safe_vec.mtr` (cold) | `247 µs` | Lex + parse + fail-closed types + effects + ownership + `Secret<T>`/brands + `i128` prover |
| `miterc check examples/lcg_sum.mtr` | `167 µs` | Proves `no_wrap_proved: true`, `proved_div_sites: 2`, `non_neg_mod_sites: 2`, termination |
| `examples/safe_vec.mtr` bounds checks elided | `2 / 2 (100%)` | Verified in generated C (`xs.ptr[i]`, `xs.ptr[idx]`) |
| Negative soundness/security/type tests | **`28 / 28 (100%)`** | Exact expected error code asserted via `tests/negative/expected_codes.tsv` |
| Runtime safety traps (`safe` tier) | `div0=102`, `INT64_MIN/-1=102`, `mod0=103` | Zero raw C UB on unproved divisions/modulos |
