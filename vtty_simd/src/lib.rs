// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! SWAR and SIMD byte scanning and UTF-8 transcoding.
//!
//! Scanners return the index of the first byte matching a class, via a SWAR
//! loop (8 bytes per iteration, always available) or a vectorized scan
//! selected by [`dispatch!`] (the `simd` feature, default). Byte classes live
//! in `byte`, so the two paths cannot drift.
//!
//! The vectorized backend runs on
//! [fearless_simd](https://docs.rs/fearless_simd), re-exported for callers
//! that need a `Simd` token. The `transcode` feature adds SIMD UTF-8 to UTF-32
//! transcoding: the ASCII, 2-byte, and 4-byte fast paths adapt
//! [xutf](https://github.com/can1357/xutf)'s kernels, and the 3-byte path
//! with its compile-time lookup tables reimplements
//! [simdutf](https://github.com/simdutf/simdutf)'s.
//!
//! ## Features
//!
//! - `simd` (default): vectorized scans on the architecture baseline (SSE4.2
//!   with an SSE2 fallback on x86, NEON on aarch64), plus the scalar
//!   `Fallback` kernels so [`dispatch!`] routes a `Fallback` level to them.
//!   Without it, the SWAR path still works.
//! - `transcode`: SIMD UTF-8 to UTF-32 transcode. Implies `simd`.
#![forbid(unsafe_code)]
#![no_std]
#![deny(missing_docs)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[cfg(test)]
extern crate std;

#[cfg(feature = "simd")]
pub use fearless_simd;

mod byte;
mod constants;
mod scanner;
#[cfg(feature = "simd")]
mod simd;
mod swar;
#[cfg(feature = "transcode")]
mod transcode;
mod utf8;

pub use byte::*;
pub use constants::{C0_C1_MASK, CAN, DEL, ESC, SEMICOLON, SPACE, SUB};
pub use scanner::Scanner;
#[cfg(feature = "simd")]
pub use simd::{decode_3byte_run, first_esc, first_non_printable_ascii};
#[cfg(feature = "transcode")]
pub use transcode::{first_control, transcode_utf8};
pub use utf8::decode_utf8_n;
