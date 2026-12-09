// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Byte scanners bound to a SIMD dispatch level.

use crate::byte::{
    first_stop_01, is_dcs_boundary, is_non_ascii, is_non_printable, is_osc_boundary,
};
#[cfg(feature = "simd")]
use crate::simd::SIMD_MIN_RUN;
use crate::swar::{
    dcs_stop_mask, first_stop_in_word, first_where, non_ascii_mask, non_printable_mask,
    osc_stop_mask,
};

/// The mixed scan gate: 0/1-byte fast path, SWAR probe, then SIMD dispatch or
/// the scalar tail.
macro_rules! scan_with_level {
    ($level:expr, $bytes:expr, $byte_pred:expr, $swar_mask:expr, $simd_fn:path) => {{
        if let Some(n) = first_stop_01($bytes, $byte_pred) {
            return n;
        }
        cfg_select! {
            feature = "simd" => {
                if $bytes.len() >= SIMD_MIN_RUN {
                    if let Some(n) = first_stop_in_word::<SIMD_MIN_RUN>($bytes, $swar_mask) {
                        return n;
                    }
                    return crate::dispatch!($level, simd => $simd_fn(simd, $bytes));
                }
            }
            _ => {}
        }
        first_where($bytes, $swar_mask, $byte_pred)
    }};
}

/// Byte scanners bound to one SIMD dispatch level.
///
/// Holds the architecture baseline once; each method dispatches to it (or
/// falls back to SWAR without `simd`), so callers never thread `S: Simd` or
/// call [`dispatch!`](crate::dispatch) themselves.
#[derive(Clone, Copy, Debug)]
pub struct Scanner {
    /// The SIMD dispatch level.
    #[cfg(feature = "simd")]
    pub level: fearless_simd::Level,
}

impl Default for Scanner {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Scanner {
    /// A scanner at the architecture baseline.
    pub const DEFAULT: Self = Self {
        #[cfg(feature = "simd")]
        level: fearless_simd::Level::baseline(),
    };

    /// Creates a scanner at the architecture baseline.
    #[inline]
    pub const fn new() -> Self {
        Self::DEFAULT
    }

    /// Creates a scanner detecting the highest available runtime SIMD level
    /// (e.g. AVX2 / SSE4.2 on `x86_64`, NEON on aarch64).
    #[inline]
    pub fn detect() -> Self {
        Self {
            #[cfg(feature = "simd")]
            level: fearless_simd::Level::new(),
        }
    }

    /// Index of the first byte outside printable ASCII (`0x20..=0x7e`), or
    /// `bytes.len()` if every byte is printable.
    #[inline]
    pub fn first_non_printable_ascii(self, bytes: &[u8]) -> usize {
        scan_with_level!(
            self.level,
            bytes,
            is_non_printable,
            non_printable_mask,
            crate::simd::first_non_printable_ascii
        )
    }

    /// Whether every byte is printable ASCII (`0x20..=0x7e`).
    #[inline]
    pub fn is_printable_ascii(self, bytes: &[u8]) -> bool {
        self.first_non_printable_ascii(bytes) == bytes.len()
    }

    /// Index of the first high-bit (`>= 0x80`) byte, or `bytes.len()`.
    #[inline]
    pub fn first_non_ascii(self, bytes: &[u8]) -> usize {
        scan_with_level!(
            self.level,
            bytes,
            is_non_ascii,
            non_ascii_mask,
            crate::simd::first_non_ascii
        )
    }

    /// Index of the first byte that ends an OSC payload run.
    #[inline]
    pub fn first_osc_boundary(self, bytes: &[u8]) -> usize {
        scan_with_level!(
            self.level,
            bytes,
            is_osc_boundary,
            osc_stop_mask,
            crate::simd::first_osc_boundary
        )
    }

    /// Index of the first byte that ends a DCS passthrough run.
    #[inline]
    pub fn first_dcs_boundary(self, bytes: &[u8]) -> usize {
        scan_with_level!(
            self.level,
            bytes,
            is_dcs_boundary,
            dcs_stop_mask,
            crate::simd::first_dcs_boundary
        )
    }

    /// Index of the first non-printable byte within one 8-byte word, or
    /// `None` when no full word is printable.
    #[inline]
    pub fn first_non_printable_ascii_word(bytes: &[u8]) -> Option<usize> {
        crate::swar::first_non_printable_ascii_word(bytes)
    }

    /// Index of the first `ESC` byte (`0x1b`), or `bytes.len()` if none.
    #[cfg(feature = "simd")]
    #[inline]
    pub fn first_esc(self, bytes: &[u8]) -> usize {
        crate::dispatch!(self.level, simd => crate::simd::first_esc(simd, bytes))
    }

    /// Batch-decodes consecutive runs of four 3-byte UTF-8 code points (12
    /// bytes each) into `out`, returning `(code_points_written, bytes_consumed)`.
    #[cfg(feature = "simd")]
    #[inline]
    pub fn decode_3byte_run(self, bytes: &[u8], out: &mut [u32]) -> (usize, usize) {
        crate::dispatch!(self.level, simd => crate::simd::decode_3byte_run(simd, bytes, out))
    }

    /// Index of the first control code point (`< 0x20`, `DEL`, or
    /// `0x80..=0x9f`), or `None` when the run is control-free.
    #[cfg(feature = "transcode")]
    #[inline]
    pub fn first_control(self, cps: &[u32]) -> Option<usize> {
        if cps.len() < 4 {
            return cps
                .iter()
                .position(|&cp| cp < 0x20 || (0x7f..=0x9f).contains(&cp));
        }
        crate::dispatch!(self.level, simd => crate::transcode::first_control(simd, cps))
    }

    /// Transcodes validated UTF-8 to UTF-32, returning
    /// `(code_points_written, bytes_consumed)`.
    #[cfg(feature = "transcode")]
    #[inline]
    pub fn transcode_utf8(self, bytes: &[u8], out: &mut [u32]) -> (usize, usize) {
        crate::dispatch!(self.level, simd => crate::transcode::transcode_utf8(simd, bytes, out))
    }
}
