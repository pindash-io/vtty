// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! SWAR byte scanners for the hot paths.
//!
//! Eight bytes per iteration, `no_std`, no allocation.

use crate::byte::{is_non_ascii, is_non_printable};
use crate::constants::{CAN, SEMICOLON, SPLAT_01, SPLAT_80, SPLAT_C0_C1, SPLAT_SPACE, SUB};

/// SWAR scan over whole words.
///
/// Returns the index of the first byte whose `stop_mask` bit is set, or
/// `None` when every word is clear.
#[inline(always)]
pub(crate) fn first_stop_word(words: &[[u8; 8]], stop_mask: impl Fn(u64) -> u64) -> Option<usize> {
    words.iter().enumerate().find_map(|(i, &word)| {
        let stop = stop_mask(u64::from_le_bytes(word));
        debug_assert_eq!(stop & !SPLAT_80, 0, "stop_mask must only set byte high bits (0x80)");
        (stop != 0).then(|| i * 8 + (stop.trailing_zeros() >> 3) as usize)
    })
}

/// SWAR scan.
///
/// [`first_stop_word`] over the whole 8-byte words, then the scalar `is_stop`
/// over the remainder of fewer than 8 bytes; `bytes.len()` when nothing hits.
#[inline(always)]
pub(crate) fn first_where(
    bytes: &[u8],
    stop_mask: impl Fn(u64) -> u64,
    is_stop: impl Fn(u8) -> bool,
) -> usize {
    let (chunks, remainder) = bytes.as_chunks::<8>();
    if let Some(i) = first_stop_word(chunks, stop_mask) {
        return i;
    }
    chunks.len() * 8 + remainder.iter().position(|&b| is_stop(b)).unwrap_or(remainder.len())
}

/// SWAR mask for non-printable bytes (`b < 0x20 || b >= DEL`).
#[inline(always)]
pub(crate) const fn non_printable_mask(w: u64) -> u64 {
    // Clear the high bits so the arithmetic can't cross bytes.
    let low = w & !SPLAT_80;
    // `b - 0x20` underflows exactly for `b < 0x20`.
    let lt_20 = low.wrapping_sub(SPLAT_SPACE);
    // `b + 1` sets the high bit exactly for `b == 0x7f`.
    let eq_7f = low.wrapping_add(SPLAT_01);
    (w | lt_20 | eq_7f) & SPLAT_80
}

/// Whether every byte is printable ASCII (`0x20..=0x7e`).
///
/// ORs [`non_printable_mask`] across words and tests once. Adjacent borrow
/// false positives are harmless, as they only occur next to an actual hit.
#[inline(always)]
pub(crate) const fn is_printable_ascii(bytes: &[u8]) -> bool {
    let (chunks, remainder) = bytes.as_chunks::<8>();
    let mut acc = 0_u64;
    let mut i = 0;
    while i < chunks.len() {
        acc |= non_printable_mask(u64::from_le_bytes(chunks[i]));
        i += 1;
    }
    if acc != 0 {
        return false;
    }
    let mut i = 0;
    while i < remainder.len() {
        if is_non_printable(remainder[i]) {
            return false;
        }
        i += 1;
    }
    true
}

/// Whether every byte is ASCII (`b < 0x80`).
///
/// ORs the raw words and tests the high bit once; cheaper than
/// [`is_printable_ascii`] because ASCII needs no range check.
#[inline(always)]
pub(crate) const fn is_ascii(bytes: &[u8]) -> bool {
    let (chunks, remainder) = bytes.as_chunks::<8>();
    let mut acc = 0_u64;
    let mut i = 0;
    while i < chunks.len() {
        acc |= u64::from_le_bytes(chunks[i]);
        i += 1;
    }
    if acc & SPLAT_80 != 0 {
        return false;
    }
    let mut i = 0;
    while i < remainder.len() {
        if is_non_ascii(remainder[i]) {
            return false;
        }
        i += 1;
    }
    true
}

/// SWAR mask for non-ASCII bytes (`b >= 0x80`).
#[inline(always)]
pub(crate) const fn non_ascii_mask(w: u64) -> u64 {
    w & SPLAT_80
}

/// SWAR mask for bytes outside the printable-ASCII width fast path:
/// non-printable, or a keycap base (`0-9`, `#`, `*`).
#[inline(always)]
pub(crate) const fn non_plain_ascii_mask(w: u64) -> u64 {
    non_printable_mask(w) | keycap_base_mask(w)
}

/// SWAR mask for bytes `>= K`.
///
/// Forces high bits so the subtraction never borrows; low bytes then read
/// `>= K` from the high bit of `(0x80 | b) - K`, and native high-bit bytes
/// (`b >= 0x80`) are already `>= K` for `K < 0x80`.
#[inline(always)]
const fn ge_mask(w: u64, k: u8) -> u64 {
    (w & SPLAT_80) | ((w | SPLAT_80).wrapping_sub(SPLAT_01 * (k as u64)) & SPLAT_80)
}

/// SWAR mask for keycap bases: digits `0-9`, `#`, `*`.
#[inline(always)]
const fn keycap_base_mask(w: u64) -> u64 {
    let digits = ge_mask(w, b'0') & !ge_mask(w, b'9' + 1);
    digits | swar_byte_eq(w, b'#') | swar_byte_eq(w, b'*')
}

/// SWAR probe of the first `N` bytes (a multiple of 8).
///
/// `Some(index)` of the first stop byte when the buffer holds all `N` bytes
/// and the mask hits inside them, `None` otherwise.
///
/// `N = 8` is the scalar short-run fast path; a longer window gates the vector
/// dispatch, which only pays once the run is known to reach that far.
#[inline(always)]
pub(crate) fn first_stop_in_word<const N: usize>(
    bytes: &[u8],
    stop_mask: impl Fn(u64) -> u64,
) -> Option<usize> {
    const {
        assert!(N > 0 && N.is_multiple_of(8), "probe window is whole words");
    }
    first_stop_word(bytes.first_chunk::<N>()?.as_chunks::<8>().0, stop_mask)
}

/// `first_stop_in_word` for the ground state's printable-run scan.
#[inline(always)]
pub(crate) fn first_non_printable_ascii_word(bytes: &[u8]) -> Option<usize> {
    first_stop_in_word::<8>(bytes, non_printable_mask)
}

/// SWAR mask for OSC boundaries.
///
/// C0/C1 (`(b & 0x60) == 0`) or `;`.
#[inline(always)]
pub(crate) const fn osc_stop_mask(w: u64) -> u64 {
    swar_byte_eq(w & SPLAT_C0_C1, 0) | swar_byte_eq(w, SEMICOLON)
}

/// SWAR mask for DCS boundaries.
///
/// `b >= DEL`, or `CAN`/`SUB`/`ESC`.
#[inline(always)]
pub(crate) const fn dcs_stop_mask(w: u64) -> u64 {
    // `b >= DEL` splits into `b >= 0x80` (w's high bit) and `b == 0x7f`
    // (`low + 1` sets the high bit exactly for 0x7f).
    let low = w & !SPLAT_80;
    let eq_7f = low.wrapping_add(SPLAT_01);
    ((w | eq_7f) & SPLAT_80)
        | swar_byte_eq(w, CAN)
        // SUB (0x1a) and ESC (0x1b) differ only in the low bit.
        | swar_byte_eq(w & !SPLAT_01, SUB)
}

/// SWAR byte-equality mask.
///
/// Bits set where the little-endian word `w` holds `b`. The classic zero-byte
/// detector (`x.wrapping_sub(SPLAT_01) & !x & SPLAT_80`) applied to the
/// byte's splat.
///
/// A set bit always lands on a byte's high bit, i.e. position `8*n + 7`, so
/// `trailing_zeros() / 8` recovers the byte index `n` exactly (the `/8`
/// truncates the `+7`).
#[inline(always)]
const fn swar_byte_eq(w: u64, b: u8) -> u64 {
    let x = w ^ (SPLAT_01 * (b as u64));
    x.wrapping_sub(SPLAT_01) & !x & SPLAT_80
}

#[cfg(all(test, feature = "simd"))]
mod tests {
    use super::*;
    use crate::byte::{
        is_dcs_boundary, is_non_ascii, is_non_plain_ascii, is_non_printable, is_osc_boundary,
    };

    /// The SIMD scans must agree with the SWAR scans, which the parser and
    /// width fast paths both trust.
    #[test]
    fn simd_scans_match_swar() {
        crate::for_each_level(|label, level| {
            let mut seed = 0x0123_4567_89ab_cdef_u64;
            let mut next = || {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed
            };
            for _ in 0..10_000 {
                let len = (next() % 96) as usize;
                let mut bytes = [0_u8; 96];
                for b in bytes.iter_mut().take(len) {
                    *b = next() as u8;
                }
                let bytes = &bytes[..len];
                assert_eq!(
                    crate::dispatch!(level, simd => crate::simd::first_non_printable_ascii(simd, bytes)),
                    first_where(bytes, non_printable_mask, is_non_printable),
                    "{label}: non-printable at len {len}"
                );
                assert_eq!(
                    crate::dispatch!(level, simd => crate::simd::first_non_ascii(simd, bytes)),
                    first_where(bytes, non_ascii_mask, is_non_ascii),
                    "{label}: non-ASCII at len {len}"
                );
                assert_eq!(
                    crate::dispatch!(level, simd => crate::simd::first_non_plain_ascii(simd, bytes)),
                    first_where(bytes, non_plain_ascii_mask, is_non_plain_ascii),
                    "{label}: non-plain-ASCII at len {len}"
                );
                assert_eq!(
                    crate::dispatch!(level, simd => crate::simd::first_osc_boundary(simd, bytes)),
                    first_where(bytes, osc_stop_mask, is_osc_boundary),
                    "{label}: OSC boundary at len {len}"
                );
                assert_eq!(
                    crate::dispatch!(level, simd => crate::simd::first_dcs_boundary(simd, bytes)),
                    first_where(bytes, dcs_stop_mask, is_dcs_boundary),
                    "{label}: DCS boundary at len {len}"
                );
            }
        });
    }

    /// `EM` (0x19) then `CAN` (0x18); the fuzz-crash pattern. `swar_byte_eq`'s
    /// borrow false-positives must not cancel the CAN match.
    #[test]
    fn dcs_stop_mask_flags_can_after_em() {
        let word = [0x19, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x13];
        let stop = dcs_stop_mask(u64::from_le_bytes(word));
        assert_eq!(stop.trailing_zeros() / 8, 1, "CAN after EM is a boundary");
    }

    /// The `non_plain_ascii_mask` must agree with `is_non_plain_ascii`
    /// byte-for-byte on every boundary (digit range, `#`/`*`, controls, and
    /// high-bit bytes).
    #[test]
    fn non_plain_ascii_mask_matches_scalar() {
        for b in 0_u16..=255 {
            let byte = b as u8;
            let got = first_where(&[byte], non_plain_ascii_mask, is_non_plain_ascii);
            let want = if is_non_plain_ascii(byte) { 0 } else { 1 };
            assert_eq!(got, want, "byte {byte:#04x}");
        }
        // A mixed run: ASCII, keycap bases, a control, and a multibyte lead.
        let s = b"ab1#*c\x1f\x80z";
        assert_eq!(
            first_where(s, non_plain_ascii_mask, is_non_plain_ascii),
            2,
            "stops at the digit `1`"
        );
    }

    /// Every byte value at every lane must agree with the scalar predicate;
    /// the neighboring `a`s catch cross-byte borrows in the SWAR subtraction.
    #[test]
    fn non_plain_ascii_mask_matches_scalar_per_lane() {
        for byte in 0_u8..=255 {
            for lane in 0..8 {
                let mut bytes = [b'a'; 8];
                bytes[lane] = byte;
                let mask = non_plain_ascii_mask(u64::from_le_bytes(bytes));
                for (i, &b) in bytes.iter().enumerate() {
                    let want = if is_non_plain_ascii(b) { 0x80_u64 << (i * 8) } else { 0 };
                    let got = mask & (0x80_u64 << (i * 8));
                    assert_eq!(got, want, "byte {b:#04x} at lane {i}");
                }
            }
        }
    }
}
