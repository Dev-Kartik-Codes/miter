# Miter Reproducible Benchmark Protocol

Both Rattle and Blood attracted scrutiny in December 2026 for preliminary or asymmetric headline benchmarks:
- Rattle's `zlib` and `ray_tracer` benchmarks were preliminary single-CPU runs (AMD Zen 5 / Ice Lake) without portable multi-arch scripts for the ray tracer.
- Blood's `bgrep` headline (`2.37x` vs ripgrep 14 on 50 MB) lost to ripgrep 15.1.0 on 50 MB in independent Linux testing due to `37 ms` startup overhead, winning only on larger `472 MB` files.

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

## Baseline Measurements Recorded in This Workspace (`v0.1.0-ref`, Dec 31, 2026)

| Measurement | Value | Notes |
|---|---|---|
| `miterc check examples/safe_vec.mtr` (cold) | `243 µs` | Lex + parse + types + effects + ownership + zero-SMT prover + SHA-256 key |
| `miterc check examples/safe_vec.mtr` (warm cache hit) | `49 µs` | Full 256-bit framed SHA-256 lookup |
| `examples/safe_vec.mtr` bounds checks elided | `2 / 2 (100%)` | Verified in generated C (`xs.ptr[i]`, `xs.ptr[idx]`) |
| Native binary size (`safe_vec`, gcc -O3) | `16 KB` | Unstripped ELF x86-64 Linux |
| Native wall time (`safe_vec`, incl. Python `subprocess.run` fork+exec) | `1.80 ms` min / `2.00 ms` p50 | 30 runs; sub-millisecond process execution |
| Negative soundness regressions rejected | `6 / 6 (100%)` | Blood `count-holes` (3), Rattle `LIMIT` shadow (1), pure-IO escape (1), unproved bounds (1) |
