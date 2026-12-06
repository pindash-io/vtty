# vtty_simd

<!-- cargo-rdme start -->

SWAR and SIMD byte-scanning primitives shared by the vtty crates.

Each scanner answers one question: the index of the first byte matching a
class. Two backends — an 8-bytes-per-iteration SWAR loop, and, with the
`simd` feature (default), a vectorized scan selected by the [`dispatch!`](https://docs.rs/vtty_simd/latest/vtty_simd/macro.dispatch.html)
macro. Byte classes live in `byte` so the two paths cannot drift.

## Features

- `simd` (default): vectorized scans on the architecture baseline (SSE2 on
  x86, NEON on aarch64). Without it, the SWAR path still works.

<!-- cargo-rdme end -->

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](../../LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](../../LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.
