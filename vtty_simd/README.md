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
(the `simd` feature, default). Both paths share the same byte classes, so
they cannot drift.

- The vectorized backend runs on
  [fearless_simd](https://docs.rs/fearless_simd), re-exported for callers
  that need a `Simd` token.
- The `transcode` feature adds SIMD UTF-8 to UTF-32 transcoding:
  - The ASCII, 2-byte, and 4-byte fast paths adapt
    [xutf](https://github.com/can1357/xutf)'s kernels.
  - The 3-byte path reimplements
    [simdutf](https://github.com/simdutf/simdutf)'s compile-time tables.

## Features

- `simd` (default): vectorized scans on the architecture baseline (SSE4.2
  with an SSE2 fallback on x86, NEON on aarch64), plus scalar `Fallback`
  kernels. Without it, the SWAR path still works.
- `transcode`: SIMD UTF-8 to UTF-32 transcode. Implies `simd`.

<!-- cargo-rdme end -->

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.
