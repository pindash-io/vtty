// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! SWAR and SIMD byte-scanning primitives shared by the vtty crates.
//!
//! Each scanner answers one question: the index of the first byte matching a
//! class. Two backends — an 8-bytes-per-iteration SWAR loop, and, with the
//! `simd` feature (default), a vectorized scan selected by the [`dispatch!`]
//! macro. Byte classes live in `byte` so the two paths cannot drift.
//!
//! ## Features
//!
//! - `simd` (default): vectorized scans on the architecture baseline (SSE2 on
//!   x86, NEON on aarch64). Without it, the SWAR path still works.

#![forbid(unsafe_code)]
#![no_std]
#![deny(missing_docs)]

#[cfg(test)]
extern crate std;

#[cfg(feature = "simd")]
pub use fearless_simd;

mod byte;
#[cfg(feature = "simd")]
mod simd;
mod swar;

pub use byte::*;
#[cfg(feature = "simd")]
pub use simd::first_esc;
pub use swar::*;
