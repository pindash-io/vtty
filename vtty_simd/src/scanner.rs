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
/// without `simd`).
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

    /// A scanner at an explicit SIMD dispatch level.
    #[cfg(feature = "simd")]
    #[inline]
    #[must_use]
    pub const fn with_level(level: fearless_simd::Level) -> Self {
        Self { level }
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

    /// Whether every byte is ASCII (`b < 0x80`).
    ///
    /// Evaluates the entire slice branchlessly. Prefer
    /// [`first_non_ascii`](Self::first_non_ascii) if you need the index of the
    /// first non-ASCII byte or expect an early hit.
    #[inline]
    #[must_use]
    pub fn is_ascii(self, bytes: &[u8]) -> bool {
        cfg_select! {
            feature = "simd" => {
                if bytes.len() >= SIMD_MIN_RUN {
                    if self.level.is_fallback() {
                        return crate::simd::is_ascii::<64, _>(
                            fearless_simd::Fallback::new(),
                            bytes,
                        );
                    }
                    return crate::dispatch!(
                        self.level,
                        simd => crate::simd::is_ascii::<64, _>(simd, bytes)
                    );
                }
            }
            _ => {}
        }
        crate::swar::is_ascii(bytes)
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

    /// Returns the index of the first byte outside printable ASCII
    /// (`0x20..=0x7e`), or `bytes.len()` if every byte is printable.
    ///
    /// SWAR only, no SIMD dispatch. Prefer
    /// [`first_non_printable_ascii`](Self::first_non_printable_ascii) for
    /// long runs.
    #[inline]
    #[must_use]
    pub fn first_non_printable_ascii_swar(bytes: &[u8]) -> usize {
        if let Some(n) = first_stop_01(bytes, is_non_printable) {
            return n;
        }
        first_where(bytes, non_printable_mask, is_non_printable)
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
    use crate::swar::{is_ascii, is_printable_ascii};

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

    /// `Scanner::is_ascii` and `Scanner::is_printable_ascii` agree with the
    /// SWAR folds and `str` reference across all lengths, single-byte hits,
    /// and dispatch levels.
    #[cfg(feature = "simd")]
    #[test]
    fn fold_validators_match_swar_and_reference() {
        let printable_pool: Vec<u8> = (0x20..=0x7e).collect();
        // ASCII control bytes (0x00..=0x1f, 0x7f) + non-ASCII bytes (0x80..=0xff).
        let non_printable_bytes: Vec<u8> = (0x00..=0x1f).chain(0x7f..=0xff).collect();
        let non_ascii_bytes: Vec<u8> = (0x80..=0xff).collect();

        crate::for_each_level(|label, level| {
            let scanner = Scanner::with_level(level);

            // 1. Clean buffers across lengths `0..=160` (straddling 16B, 32B, 64B, 128B).
            for len in 0..=160 {
                let buf: Vec<u8> =
                    (0..len).map(|i| printable_pool[i % printable_pool.len()]).collect();
                assert!(scanner.is_ascii(&buf), "{label}: clean is_ascii failed at len={len}");
                assert!(
                    scanner.is_printable_ascii(&buf),
                    "{label}: clean is_printable_ascii failed at len={len}"
                );
                assert!(is_ascii(&buf));
                assert!(is_printable_ascii(&buf));
            }

            // 2. Single non-printable / non-ASCII byte at every lane offset `0..=135`.
            for len in [1, 7, 8, 15, 16, 17, 31, 32, 33, 63, 64, 65, 127, 128, 136] {
                for pos in 0..len {
                    // Control byte (0x00..=0x1f, 0x7f): still ASCII, NOT printable ASCII.
                    for &ctrl in &[0x00_u8, 0x09, 0x0a, 0x1b, 0x1f, 0x7f] {
                        let mut buf = alloc::vec![b'a'; len];
                        buf[pos] = ctrl;
                        assert!(
                            scanner.is_ascii(&buf),
                            "{label}: ctrl={ctrl:#x} at {pos}/{len} must still be ASCII"
                        );
                        assert!(
                            !scanner.is_printable_ascii(&buf),
                            "{label}: ctrl={ctrl:#x} at {pos}/{len} must fail is_printable_ascii"
                        );
                    }

                    // Non-ASCII byte (0x80..=0xff): fails BOTH is_ascii and is_printable_ascii.
                    for &hi in &[0x80_u8, 0x85, 0x9f, 0xc3, 0xe6, 0xf0, 0xff] {
                        let mut buf = alloc::vec![b'a'; len];
                        buf[pos] = hi;
                        assert!(
                            !scanner.is_ascii(&buf),
                            "{label}: hi={hi:#x} at {pos}/{len} must fail is_ascii"
                        );
                        assert!(
                            !scanner.is_printable_ascii(&buf),
                            "{label}: hi={hi:#x} at {pos}/{len} must fail is_printable_ascii"
                        );
                    }
                }
            }

            // 3. Randomized differential fuzzing against scalar reference & SWAR.
            let mut seed = 0x94d0_49bb_1331_11eb_u64;
            let mut next = || {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed
            };

            for _ in 0..5_000 {
                let len = (next() as usize) % 192;
                let mode = next() % 4;
                let mut buf = Vec::with_capacity(len);
                for _ in 0..len {
                    let b = match mode {
                        // Mostly printable ASCII with rare anomalies
                        0 => {
                            if (next() & 0x3f) == 0 {
                                non_printable_bytes[(next() as usize) % non_printable_bytes.len()]
                            } else {
                                printable_pool[(next() as usize) % printable_pool.len()]
                            }
                        }
                        // Mostly 7-bit ASCII (includes controls) with rare non-ASCII
                        1 => {
                            if (next() & 0x3f) == 0 {
                                non_ascii_bytes[(next() as usize) % non_ascii_bytes.len()]
                            } else {
                                (next() as u8) & 0x7f
                            }
                        }
                        // Pure printable ASCII
                        2 => printable_pool[(next() as usize) % printable_pool.len()],
                        // Arbitrary bytes 0x00..=0xff
                        _ => next() as u8,
                    };
                    buf.push(b);
                }

                let expected_ascii = buf.iter().all(u8::is_ascii);
                let expected_printable = buf.iter().all(|&b| (0x20..=0x7e).contains(&b));

                assert_eq!(scanner.is_ascii(&buf), expected_ascii, "{label}: is_ascii len={len}");
                assert_eq!(is_ascii(&buf), expected_ascii, "swar is_ascii len={len}");
                assert_eq!(
                    scanner.is_printable_ascii(&buf),
                    expected_printable,
                    "{label}: is_printable_ascii len={len}"
                );
                assert_eq!(
                    is_printable_ascii(&buf),
                    expected_printable,
                    "swar is_printable_ascii len={len}"
                );
            }
        });
    }
}
