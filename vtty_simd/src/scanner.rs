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

    /// Index of the first byte outside printable ASCII (`0x20..=0x7e`), or
    /// `bytes.len()` if every byte is printable.
    #[inline]
    pub fn first_non_printable_ascii(self, bytes: &[u8]) -> usize {
        if let Some(n) = first_stop_01(bytes, is_non_printable) {
            return n;
        }
        cfg_select! {
            feature = "simd" => {
                if bytes.len() >= SIMD_MIN_RUN {
                    if let Some(n) = first_stop_in_word::<SIMD_MIN_RUN>(bytes, non_printable_mask) {
                        return n;
                    }
                    return crate::dispatch!(self.level, simd => crate::simd::first_non_printable_ascii(simd, bytes));
                }
            }
            _ => {}
        }
        first_where(bytes, non_printable_mask, is_non_printable)
    }

    /// Whether every byte is printable ASCII (`0x20..=0x7e`).
    #[inline]
    pub fn is_printable_ascii(self, bytes: &[u8]) -> bool {
        self.first_non_printable_ascii(bytes) == bytes.len()
    }

    /// Index of the first high-bit (`>= 0x80`) byte, or `bytes.len()`.
    #[inline]
    pub fn first_non_ascii(self, bytes: &[u8]) -> usize {
        if let Some(n) = first_stop_01(bytes, is_non_ascii) {
            return n;
        }
        cfg_select! {
            feature = "simd" => {
                if bytes.len() >= SIMD_MIN_RUN {
                    if let Some(n) = first_stop_in_word::<SIMD_MIN_RUN>(bytes, non_ascii_mask) {
                        return n;
                    }
                    return crate::dispatch!(self.level, simd => crate::simd::first_non_ascii(simd, bytes));
                }
            }
            _ => {}
        }
        first_where(bytes, non_ascii_mask, is_non_ascii)
    }

    /// Index of the first byte that ends an OSC payload run.
    #[inline]
    pub fn first_osc_boundary(self, bytes: &[u8]) -> usize {
        if let Some(n) = first_stop_01(bytes, is_osc_boundary) {
            return n;
        }
        cfg_select! {
            feature = "simd" => {
                if bytes.len() >= SIMD_MIN_RUN {
                    if let Some(n) = first_stop_in_word::<SIMD_MIN_RUN>(bytes, osc_stop_mask) {
                        return n;
                    }
                    return crate::dispatch!(self.level, simd => crate::simd::first_osc_boundary(simd, bytes));
                }
            }
            _ => {}
        }
        first_where(bytes, osc_stop_mask, is_osc_boundary)
    }

    /// Index of the first byte that ends a DCS passthrough run.
    #[inline]
    pub fn first_dcs_boundary(self, bytes: &[u8]) -> usize {
        if let Some(n) = first_stop_01(bytes, is_dcs_boundary) {
            return n;
        }
        cfg_select! {
            feature = "simd" => {
                if bytes.len() >= SIMD_MIN_RUN {
                    if let Some(n) = first_stop_in_word::<SIMD_MIN_RUN>(bytes, dcs_stop_mask) {
                        return n;
                    }
                    return crate::dispatch!(self.level, simd => crate::simd::first_dcs_boundary(simd, bytes));
                }
            }
            _ => {}
        }
        first_where(bytes, dcs_stop_mask, is_dcs_boundary)
    }

    /// Index of the first non-printable byte within one 8-byte word, or
    /// `None` when no full word is printable.
    #[inline]
    pub fn first_non_printable_ascii_word(bytes: &[u8]) -> Option<usize> {
        crate::swar::first_non_printable_ascii_word(bytes)
    }
}
