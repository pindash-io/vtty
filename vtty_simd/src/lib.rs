// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! SWAR and SIMD byte scanning and UTF-8 transcoding.
//!
//! Byte scanners answer one question: the index of the first byte matching a
//! class, via one of two backends:
//!
//! - a SWAR loop scanning 8 bytes per iteration, always available.
//! - a vectorized scan selected by the [`dispatch!`] macro, enabled by the
//!   `simd` feature (default).
//!
//! Byte classes live in `byte` so the two paths cannot drift.
//!
//! The vectorized backend runs on
//! [fearless_simd](https://docs.rs/fearless_simd), re-exported for callers that
//! need a `Simd` token.
//!
//! The `transcode` feature adds the SIMD UTF-8 to UTF-32 transcode with its
//! compile-time lookup tables, adapted from
//! [simdutf](https://github.com/simdutf/simdutf).
//!
//! ## Features
//!
//! - `simd` (default): vectorized scans on the architecture baseline (SSE4.2
//!   with an SSE2 fallback on x86, NEON on aarch64). Without it, the SWAR
//!   path still works.
//! - `transcode`: SIMD UTF-8 to UTF-32 transcode. Implies `simd`.

#![forbid(unsafe_code)]
#![no_std]
#![deny(missing_docs)]

#[cfg(test)]
extern crate std;

#[cfg(feature = "simd")]
pub use fearless_simd;

mod byte;
mod scanner;
#[cfg(feature = "simd")]
mod simd;
mod swar;
#[cfg(feature = "transcode")]
mod transcode;
mod utf8;

pub use byte::*;
pub use scanner::Scanner;
#[cfg(feature = "simd")]
pub use simd::{decode_3byte_run, first_esc, first_non_printable_ascii};
#[cfg(feature = "transcode")]
pub use transcode::{first_control, transcode_utf8};
pub use utf8::decode_utf8_n;
