// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! SWAR and SIMD primitives shared by the vtty crates.
//!
//! Byte scanners answer one question: the index of the first byte matching a
//! class. Two backends — an 8-bytes-per-iteration SWAR loop, and, with the
//! `simd` feature (default), a vectorized scan selected by the [`dispatch!`]
//! macro. Byte classes live in `byte` so the two paths cannot drift.
//!
//! The `transcode` feature adds the SIMD UTF-8→UTF-32 transcode with its
//! compile-time lookup tables.
//!
//! ## Features
//!
//! - `simd` (default): vectorized scans on the architecture baseline (SSE2 on
//!   x86, NEON on aarch64). Without it, the SWAR path still works.
//! - `transcode`: SIMD UTF-8→UTF-32 transcode. Implies `simd`.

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
pub use simd::{
    decode_3byte, first_dcs_boundary, first_esc, first_non_ascii, first_non_printable_ascii,
    first_osc_boundary,
};
#[cfg(feature = "transcode")]
pub use transcode::{first_control, transcode_utf8};
pub use utf8::decode_utf8_n;
