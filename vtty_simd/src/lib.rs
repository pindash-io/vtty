// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Adapted from simdutf (MIT/Apache-2.0, Copyright 2021 The simdutf authors):
// <https://github.com/simdutf/simdutf>.
//
// Adapted from xutf (MIT, Copyright 2026 Can Bölük):
// <https://github.com/can1357/xutf>.
//
// Adapted from ascii-validation (MIT, Copyright 2026 Guillaume Endignoux):
// <https://codeberg.org/gendx/ascii-validation>.

//! SWAR and SIMD byte scanning and UTF-8 transcoding.
//!
//! Scanners return the index of the first byte matching a class, via a SWAR
//! loop (8 bytes at a time) or a vectorized scan selected by [`dispatch!`]
//! (the `simd` feature, default). Both paths share the same byte classes.
//!
//! - The vectorized backend runs on
//!   [fearless_simd](https://docs.rs/fearless_simd), re-exported for callers
//!   that need a `Simd` token.
//! - The `simd` feature batches consecutive 2-byte ([`decode_2byte_run`]) and
//!   3-byte ([`decode_3byte_run`]) UTF-8 code points for the parser's
//!   non-ASCII decode path.
//! - The `transcode` feature adds SIMD UTF-8 to UTF-32 transcoding:
//!   - The ASCII, 2-byte, and 4-byte fast paths adapt
//!     [xutf](https://github.com/can1357/xutf)'s kernels.
//!   - The 3-byte path reimplements
//!     [simdutf](https://github.com/simdutf/simdutf)'s compile-time tables.
//! - [`Scanner::is_printable_ascii`]: the branchless OR-fold is adapted from
//!   [ascii-validation](https://codeberg.org/gendx/ascii-validation)
//!   to printable ASCII (`0x20..=0x7e`).
//!
//! ## Features
//!
//! - `simd` (default): vectorized scans selected at runtime (SSE2/SSE4.2/AVX2/AVX-512
//!   on x86, NEON on aarch64, SIMD128 on wasm32), plus scalar `Fallback` kernels.
//!   Without it, the SWAR path still works.
//! - `transcode`: SIMD UTF-8 to UTF-32 transcode. Implies `simd`.
//!
//! ## Formal verification
//!
//! The byte scanners are formalized and proved in Lean 4 under
//! [`proofs/`](https://github.com/pindash-io/vtty/tree/main/proofs)
//! (`Simd.Swar` / `Simd.Simd`): each SWAR/SIMD mask is exact, complete,
//! first-hit-sound, and high-bits-only against its scalar predicate.
#![forbid(unsafe_code)]
#![no_std]
#![deny(missing_docs)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![warn(rustdoc::unescaped_backticks)]

#[cfg(test)]
extern crate alloc;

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
#[cfg(feature = "transcode")]
mod utf8;
mod utf8_helpers;

pub use byte::*;
pub use constants::{C0_C1_MASK, CAN, DEL, ESC, SEMICOLON, SPACE, SUB};
pub use scanner::Scanner;
#[cfg(feature = "simd")]
pub use simd::{decode_2byte_run, decode_3byte_run, first_esc, first_non_printable_ascii};
#[cfg(feature = "transcode")]
pub use transcode::{first_control, transcode_utf8};
pub use utf8_helpers::decode_utf8_n;

/// Runs `f` on the native, static-baseline, and scalar-fallback dispatch
/// levels.
#[cfg(all(test, feature = "simd"))]
pub(crate) fn for_each_level(mut f: impl FnMut(&'static str, fearless_simd::Level)) {
    f("native", fearless_simd::Level::new());
    f("baseline", fearless_simd::Level::baseline());
    f("fallback", fearless_simd::Level::fallback());
}
