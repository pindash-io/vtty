// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Byte scanners bound to a SIMD dispatch level.

use crate::byte::{
    first_stop_01, is_dcs_boundary, is_non_ascii, is_non_plain_ascii, is_non_printable,
    is_osc_boundary,
};
#[cfg(feature = "simd")]
use crate::constants::simd::SIMD_MIN_RUN;
#[cfg(feature = "simd")]
use crate::swar::first_stop_in_word;
use crate::swar::{
    dcs_stop_mask, first_where, non_ascii_mask, non_plain_ascii_mask, non_printable_mask,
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
                    if $level.is_fallback() {
                        return crate::simd::fallback_scan(
                            crate::fearless_simd::Fallback::new(),
                            $bytes,
                            $simd_fn,
                        );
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
/// Holds the level once; each method dispatches to it (or falls back to SWAR
/// without `simd`), so callers never thread `S: Simd` or call
/// [`dispatch!`](crate::dispatch) themselves.
#[derive(Clone, Copy, Debug)]
pub struct Scanner {
    /// The SIMD dispatch level.
    #[cfg(feature = "simd")]
    pub level: fearless_simd::Level,
}

impl Default for Scanner {
    fn default() -> Self {
        Self::new()
    }
}

impl Scanner {
    /// A scanner at the strongest statically supported SIMD level.
    pub const DEFAULT: Self = Self {
        #[cfg(feature = "simd")]
        level: fearless_simd::Level::baseline(),
    };

    /// Creates a scanner at the best SIMD level available on the CPU.
    ///
    /// On `x86`/`x86_64`, this detects the available CPU features on the
    /// first call and caches the result; other targets return their strongest
    /// statically supported level. [`DEFAULT`](Self::DEFAULT) is always that
    /// static level.
    ///
    /// # Examples
    ///
    /// ```
    /// use vtty_simd::Scanner;
    ///
    /// let scanner = Scanner::new();
    /// assert_eq!(scanner.first_non_printable_ascii(b"abc\nxyz"), 3);
    /// assert_eq!(scanner.first_non_ascii(b"abc\xc3"), 3);
    /// assert!(scanner.is_printable_ascii(b"hello"));
    /// ```
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self {
            #[cfg(feature = "simd")]
            level: fearless_simd::Level::new(),
        }
    }

    /// Returns the index of the first byte outside printable ASCII
    /// (`0x20..=0x7e`), or `bytes.len()` if every byte is printable.
    #[inline]
    #[must_use]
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
    ///
    /// Evaluates the entire slice branchlessly. Prefer
    /// [`first_non_printable_ascii`](Self::first_non_printable_ascii) if you
    /// need the index of the first non-printable byte or expect an early hit.
    #[inline]
    #[must_use]
    pub fn is_printable_ascii(self, bytes: &[u8]) -> bool {
        cfg_select! {
            feature = "simd" => {
                if bytes.len() >= SIMD_MIN_RUN {
                    if self.level.is_fallback() {
                        return crate::simd::is_printable_ascii::<64, _>(
                            fearless_simd::Fallback::new(),
                            bytes,
                        );
                    }
                    return crate::dispatch!(
                        self.level,
                        simd => crate::simd::is_printable_ascii::<64, _>(simd, bytes)
                    );
                }
            }
            _ => {}
        }
        crate::swar::is_printable_ascii(bytes)
    }

    /// Returns the index of the first high-bit (`>= 0x80`) byte, or
    /// `bytes.len()`.
    #[inline]
    #[must_use]
    pub fn first_non_ascii(self, bytes: &[u8]) -> usize {
        scan_with_level!(
            self.level,
            bytes,
            is_non_ascii,
            non_ascii_mask,
            crate::simd::first_non_ascii
        )
    }

    /// Returns the index of the first byte outside the printable-ASCII width
    /// fast path (non-printable, or a keycap base `0-9`, `#`, `*`),
    /// or `bytes.len()`.
    #[inline]
    #[must_use]
    pub fn first_non_plain_ascii(self, bytes: &[u8]) -> usize {
        scan_with_level!(
            self.level,
            bytes,
            is_non_plain_ascii,
            non_plain_ascii_mask,
            crate::simd::first_non_plain_ascii
        )
    }

    /// Returns the index of the first byte that ends an OSC payload run.
    #[inline]
    #[must_use]
    pub fn first_osc_boundary(self, bytes: &[u8]) -> usize {
        scan_with_level!(
            self.level,
            bytes,
            is_osc_boundary,
            osc_stop_mask,
            crate::simd::first_osc_boundary
        )
    }

    /// Returns the index of the first byte that ends a DCS passthrough run.
    #[inline]
    #[must_use]
    pub fn first_dcs_boundary(self, bytes: &[u8]) -> usize {
        scan_with_level!(
            self.level,
            bytes,
            is_dcs_boundary,
            dcs_stop_mask,
            crate::simd::first_dcs_boundary
        )
    }

    /// Returns the index of the first non-printable byte within the first
    /// 8-byte word, or `None` when fewer than 8 bytes remain or the word is
    /// printable.
    #[inline]
    #[must_use]
    pub fn first_non_printable_ascii_word(bytes: &[u8]) -> Option<usize> {
        crate::swar::first_non_printable_ascii_word(bytes)
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    /// A scanner over a byte slice.
    type Scan = fn(Scanner, &[u8]) -> usize;

    /// A byte class: its label, the byte that stops it, and the scan itself.
    type Probe = (&'static str, u8, Scan);

    /// A buffer of `len` printable ASCII bytes with the class's stop byte at
    /// `stop`, or none.
    fn probe(len: usize, stop: Option<usize>, byte: u8) -> Vec<u8> {
        let mut bytes = alloc::vec![b'a'; len];
        if let Some(at) = stop {
            bytes[at] = byte;
        }
        bytes
    }

    /// Every scanner must find a stop byte at any offset, and report `len` when
    /// there is none, across the SWAR word, the SIMD run gate and the block
    /// sizes.
    #[test]
    fn scanners_find_the_first_stop_at_every_offset() {
        let scanner = Scanner::DEFAULT;
        let probes: [Probe; 5] = [
            ("non-printable", 0x01, Scanner::first_non_printable_ascii),
            ("non-ASCII", 0xc3, Scanner::first_non_ascii),
            ("non-plain-ASCII", b'1', Scanner::first_non_plain_ascii),
            ("OSC boundary", b';', Scanner::first_osc_boundary),
            ("DCS boundary", 0x18, Scanner::first_dcs_boundary),
        ];
        for (label, byte, scan) in probes {
            for len in 0..=200 {
                for stop in 0..len {
                    let bytes = probe(len, Some(stop), byte);
                    assert_eq!(scan(scanner, &bytes), stop, "{label} at len {len}");
                }
                let clean = probe(len, None, byte);
                assert_eq!(scan(scanner, &clean), len, "{label} with no stop, len {len}");
            }
        }
    }

    /// `first_esc` is the one scan with no `Scanner` method, so it is dispatched
    /// here; it must agree with the others at every offset.
    #[cfg(feature = "simd")]
    #[test]
    fn esc_scan_finds_the_first_escape_at_every_offset() {
        let scan: Scan = |_, bytes| {
            crate::dispatch!(
                fearless_simd::Level::baseline(),
                simd => crate::simd::first_esc(simd, bytes)
            )
        };
        for len in 0..=200 {
            for stop in 0..len {
                assert_eq!(scan(Scanner::DEFAULT, &probe(len, Some(stop), 0x1b)), stop);
            }
            assert_eq!(scan(Scanner::DEFAULT, &probe(len, None, 0x1b)), len);
        }
    }

    /// The class predicates and the mask-based scans must agree: a byte the
    /// predicate rejects is exactly one the scan stops on.
    #[test]
    fn stop_predicates_agree_with_the_scans() {
        let scanner = Scanner::DEFAULT;
        let (pred, scan): (fn(u8) -> bool, Scan) = (is_osc_boundary, Scanner::first_osc_boundary);
        for byte in 0..=u8::MAX {
            let bytes = [b'a', byte, b'a'];
            let expected = if pred(byte) { 1 } else { 3 };
            assert_eq!(scan(scanner, &bytes), expected, "byte {byte:#04x}");
        }
        let (pred, scan): (fn(u8) -> bool, Scan) = (is_dcs_boundary, Scanner::first_dcs_boundary);
        for byte in 0..=u8::MAX {
            let bytes = [b'a', byte, b'a'];
            let expected = if pred(byte) { 1 } else { 3 };
            assert_eq!(scan(scanner, &bytes), expected, "byte {byte:#04x}");
        }
        let (pred, scan): (fn(u8) -> bool, Scan) =
            (is_non_plain_ascii, Scanner::first_non_plain_ascii);
        for byte in 0..=u8::MAX {
            let bytes = [b'a', byte, b'a'];
            let expected = if pred(byte) { 1 } else { 3 };
            assert_eq!(scan(scanner, &bytes), expected, "byte {byte:#04x}");
        }
    }
}
