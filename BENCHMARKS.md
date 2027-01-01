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

## Verified Multi-Workload Benchmarks (`v0.4.0`, Jan 1, 2027, 5 interleaved rounds, exact stdout parity)

### A. `lcg_sum` 50M (integer loop + ring-mask deferral, exact output `374732736`)
| Contender | Min | Median | Max | Binary Size |
|---|---|---|---|---|
| **Miter `0.4.0` (NO wrap, `gcc -O3`)** | `79.70 ms` | **`80.17 ms`** | `93.46 ms` | `16,024 B` |
| Rust `1.100.0` `-O` (unchecked) | `80.20 ms` | `82.44 ms` | `87.67 ms` | `4,493,176 B` |
| Blood `0.0.28` `--opt 3` (LLVM) | `80.04 ms` | `82.76 ms` | `87.05 ms` | `194,904 B` |
| Rust `1.100.0` `-O` (checked) | `81.70 ms` | `84.06 ms` | `89.98 ms` | `4,493,176 B` |
| C `gcc -O3` (`uint64_t`) | `102.62 ms` | `104.25 ms` | `105.67 ms` | `15,968 B` |
| C `gcc -O3` (`int64_t`) | `196.11 ms` | `197.91 ms` | `214.64 ms` | `15,976 B` |

### B. `orbit_energy` 20M (`f64` + `struct Body` + `sqrt` + `for` range, exact output `-0.555580468683`)
| Contender | Min | Median | Max | Binary Size |
|---|---|---|---|---|
| **Miter `0.4.0` (`@tier(sealed) total fn`, `gcc -O3`)** | `565.70 ms` | **`585.65 ms`** | `601.49 ms` | `16,032 B` |
| C `gcc -O3` (`-lm`) | `593.49 ms` | `602.88 ms` | `635.47 ms` | `15,968 B` |
| Rust `1.100.0` `-O` | `594.19 ms` | `604.88 ms` | `623.49 ms` | `4,518,512 B` |

### C. `vec_scan` 5M × 10 (heap `Vec<i64>` + `for i in 0..xs.len`, exact output `25574569920`)
| Contender | Min | Median | Max | Binary Size |
|---|---|---|---|---|
| C `gcc -O3` (unchecked) | `62.29 ms` | **`64.50 ms`** | `81.30 ms` | `16,056 B` |
| Rust `1.100.0` `-O` (checked slice) | `67.96 ms` | `70.74 ms` | `86.93 ms` | `4,495,504 B` |
| Miter `0.4.0` (bounds elided `1/1`, `gcc -O3`) | `71.81 ms` | `77.10 ms` | `345.56 ms` | `16,240 B` |

*(Blood `0.0.28` was not benchmarked on `orbit_energy`/`vec_scan` due to Blood package syntax/API differences in this turn. `v0.4.0` verification suite: **36/36** negative tests exact match, standalone `miter-kernel` verifies `lcg_sum.mcert` (12 obligations) and rejects 3 forged certificates, `miterc test` shrinks `100 → 50` and `-100 → -50` in 8 probes with `--replay`.)*
