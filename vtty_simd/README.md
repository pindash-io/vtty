<div align="center">

# vtty_simd

**Byte scanning and UTF-8 transcoding**

[![crates.io](https://img.shields.io/crates/v/vtty_simd.svg)](https://crates.io/crates/vtty_simd)
[![docs.rs](https://docs.rs/vtty_simd/badge.svg)](https://docs.rs/vtty_simd)
[![Apache 2.0 or MIT license.](https://img.shields.io/badge/license-Apache--2.0_OR_MIT-blue.svg)](#license)
[![Build status](https://github.com/pindash-io/vtty/workflows/CI/badge.svg)](https://github.com/pindash-io/vtty/actions)
[![dependency status](https://deps.rs/crate/vtty_simd/latest/status.svg)](https://deps.rs/crate/vtty_simd)

</div>

<!-- cargo-rdme start -->

SWAR and SIMD byte scanning and UTF-8 transcoding.

Scanners return the index of the first byte matching a class, via a SWAR
loop (8 bytes at a time) or a vectorized scan selected by [`dispatch!`](https://docs.rs/vtty_simd/latest/vtty_simd/macro.dispatch.html)
(the `simd` feature, default). Both paths share the same byte classes.

- The vectorized backend runs on
  [fearless_simd](https://docs.rs/fearless_simd), re-exported for callers
  that need a `Simd` token.
- The `simd` feature batches consecutive 2-byte ([`decode_2byte_run`](https://docs.rs/vtty_simd/latest/vtty_simd/simd/fn.decode_2byte_run.html)) and
  3-byte ([`decode_3byte_run`](https://docs.rs/vtty_simd/latest/vtty_simd/simd/fn.decode_3byte_run.html)) UTF-8 code points for the parser's
  non-ASCII decode path.
- The `transcode` feature adds SIMD UTF-8 to UTF-32 transcoding:
  - The ASCII, 2-byte, and 4-byte fast paths adapt
    [xutf](https://github.com/can1357/xutf)'s kernels.
  - The 3-byte path reimplements
    [simdutf](https://github.com/simdutf/simdutf)'s compile-time tables.
- [`Scanner::is_printable_ascii`](https://docs.rs/vtty_simd/latest/vtty_simd/scanner/struct.Scanner.html#method.is_printable_ascii) applies the branchless OR-fold technique described in
  [UTF-8 vs. ASCII validation in Rust](https://gendx.dev/blog/2026/12/14/ascii-validation.html)
  to printable ASCII (`0x20..=0x7e`).

## Features

- `simd` (default): vectorized scans selected at runtime (SSE2/SSE4.2/AVX2/AVX-512
  on x86, NEON on aarch64, SIMD128 on wasm32), plus scalar `Fallback` kernels.
  Without it, the SWAR path still works.
- `transcode`: SIMD UTF-8 to UTF-32 transcode. Implies `simd`.

## Formal verification

The byte scanners are formalized and proved in Lean 4 under
[`proofs/`](https://github.com/pindash-io/vtty/tree/main/proofs)
(`Simd.Swar` / `Simd.Simd`): each SWAR/SIMD mask is exact, complete,
first-hit-sound, and high-bits-only against its scalar predicate.

<!-- cargo-rdme end -->

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.
