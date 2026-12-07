// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! SWAR byte scanners for the hot paths.
//!
//! Eight bytes per iteration, `no_std`, no allocation.

#[cfg(feature = "simd")]
use crate::byte::is_esc;
use crate::byte::{CAN, DEL, ESC, SEMICOLON, SUB};
use crate::byte::{is_dcs_boundary, is_non_ascii, is_non_printable, is_osc_boundary};

/// Byte-splat constants.
///
/// Byte `xx` repeated in every lane of a 64-bit word.
const SPLAT_01: u64 = 0x0101_0101_0101_0101;
const SPLAT_SPACE: u64 = 0x2020_2020_2020_2020;
const SPLAT_C0_C1: u64 = 0x6060_6060_6060_6060;
const SPLAT_7F: u64 = 0x7f7f_7f7f_7f7f_7f7f;
const SPLAT_80: u64 = 0x8080_8080_8080_8080;

/// Minimum run length that pays for the SIMD dispatch; below it the SWAR path
/// is faster, and ANSI-dense input produces runs this short.
#[cfg(feature = "simd")]
const SIMD_MIN_RUN: usize = 16;

/// Vector gate: the first `SIMD_MIN_RUN` bytes decide the path. A stop inside
/// them is the answer; no stop dispatches the vector scan. Shorter runs stay
/// on SWAR.
macro_rules! scan_or_simd {
    ($bytes:expr, $mask:expr, $scalar:expr, $vector:path) => {{
        cfg_select! {
            feature = "simd" => {
                if $bytes.len() >= SIMD_MIN_RUN {
                    if let Some(n) = first_stop_in_word::<SIMD_MIN_RUN>($bytes, $mask) {
                        return n;
                    }
                    return $vector($bytes);
                }
            }
            _ => {}
        }
        first_where($bytes, $mask, $scalar)
    }};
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

/// SWAR scan over whole words.
///
/// Index of the first byte whose `stop_mask` bit is set, or `None` when every
/// word is clear.
#[inline(always)]
fn first_stop_word(words: &[[u8; 8]], stop_mask: impl Fn(u64) -> u64) -> Option<usize> {
    for (i, &word) in words.iter().enumerate() {
        let stop = stop_mask(u64::from_le_bytes(word));
        if stop == 0 {
            continue;
        }
        return Some(i * 8 + (stop.trailing_zeros() / 8) as usize);
    }
    None
}

/// SWAR scan.
///
/// [`first_stop_word`] over the whole words of `bytes`, then the <8-byte tail
/// with the scalar `is_stop`, or `bytes.len()` when nothing hits.
#[inline(always)]
fn first_where(
    bytes: &[u8],
    stop_mask: impl Fn(u64) -> u64,
    is_stop: impl Fn(&u8) -> bool,
) -> usize {
    let whole = bytes.len() & !7;
    let (words, tail) = bytes.split_at(whole);
    if let Some(i) = first_stop_word(words.as_chunks::<8>().0, stop_mask) {
        return i;
    }
    whole + tail.iter().position(is_stop).unwrap_or(tail.len())
}

/// Index of the first ESC in the first `limit` bytes, or `limit`.
///
/// The probe that bounds a decode window. SWAR, since SIMD setup loses on a
/// short window.
#[cfg(feature = "simd")]
#[inline(always)]
pub fn first_esc_bounded(bytes: &[u8], limit: usize) -> usize {
    let n = bytes.len().min(limit);
    first_where(&bytes[..n], esc_mask, is_esc)
}

/// SWAR mask for `ESC` bytes.
#[cfg(feature = "simd")]
const fn esc_mask(w: u64) -> u64 {
    swar_byte_eq(w, ESC)
}

/// SWAR mask for non-printable bytes (`b < 0x20 || b >= DEL`).
#[inline(always)]
const fn non_printable_mask(w: u64) -> u64 {
    let lt_20 = w.wrapping_sub(SPLAT_SPACE) & !w & SPLAT_80; // b < 0x20
    let gt_del = w & SPLAT_80; // b > DEL
    let x = w ^ SPLAT_7F;
    let eq_7f = x.wrapping_sub(SPLAT_01) & !x & SPLAT_80; // b == DEL
    lt_20 | gt_del | eq_7f
}

/// SWAR mask for non-ASCII bytes (`b >= 0x80`).
#[inline(always)]
const fn non_ascii_mask(w: u64) -> u64 {
    w & SPLAT_80
}

/// SWAR probe of the first `N` bytes (a multiple of 8).
///
/// `Some(index)` of the first stop byte when the buffer holds all `N` bytes
/// and the mask hits inside them, `None` otherwise.
///
/// `N = 8` is the scalar short-run fast path; a longer window gates the vector
/// dispatch, which only pays once the run is known to reach that far.
#[inline(always)]
fn first_stop_in_word<const N: usize>(
    bytes: &[u8],
    stop_mask: impl Fn(u64) -> u64,
) -> Option<usize> {
    debug_assert!(N > 0 && N.is_multiple_of(8), "probe window is whole words");
    first_stop_word(bytes.first_chunk::<N>()?.as_chunks::<8>().0, stop_mask)
}

/// `first_stop_in_word` for the ground state's printable-run scan.
#[inline(always)]
pub fn first_non_printable_ascii_word(bytes: &[u8]) -> Option<usize> {
    first_stop_in_word::<8>(bytes, non_printable_mask)
}

/// Length of the leading printable-ASCII run (`0x20..=0x7e`); `DEL` is a C0
/// control, not printable.
#[inline(always)]
pub fn first_non_printable_ascii(bytes: &[u8]) -> usize {
    // ANSI-dense input and short lines leave 0- and 1-byte runs, where a full
    // 8-byte SWAR word is overkill.
    if matches!(bytes.first(), Some(b) if is_non_printable(b)) {
        return 0;
    }
    if matches!(bytes.get(1), Some(b) if is_non_printable(b)) {
        return 1;
    }
    // One SWAR word over the first 8 bytes catches short runs (a word then ESC
    // or CR/LF) without the SIMD dispatch; long runs fall through to it.
    if let Some(n) = first_non_printable_ascii_word(bytes) {
        return n;
    }
    scan_or_simd!(
        bytes,
        non_printable_mask,
        is_non_printable,
        crate::simd::first_non_printable_ascii
    )
}

/// Whether every byte is printable ASCII (`0x20..=0x7e`).
#[inline]
pub fn is_printable_ascii(bytes: &[u8]) -> bool {
    first_non_printable_ascii(bytes) == bytes.len()
}

/// Index of the first high-bit (`>= 0x80`) byte, or `bytes.len()`.
#[inline(always)]
pub fn first_non_ascii(bytes: &[u8]) -> usize {
    if let Some(n) = first_stop_in_word::<8>(bytes, non_ascii_mask) {
        return n;
    }
    scan_or_simd!(
        bytes,
        non_ascii_mask,
        is_non_ascii,
        crate::simd::first_non_ascii
    )
}

/// SWAR mask for OSC boundaries.
///
/// C0/C1 (`(b & 0x60) == 0`) or `;`.
#[inline(always)]
const fn osc_stop_mask(w: u64) -> u64 {
    swar_byte_eq(w & SPLAT_C0_C1, 0) | swar_byte_eq(w, SEMICOLON)
}

/// Index of the first byte that ends an OSC payload run; see
/// [`is_osc_boundary`] for the class. The rest are `OSC_PUT` bytes.
#[inline(always)]
pub fn first_osc_boundary(bytes: &[u8]) -> usize {
    if let Some(n) = first_stop_in_word::<8>(bytes, osc_stop_mask) {
        return n;
    }
    scan_or_simd!(
        bytes,
        osc_stop_mask,
        is_osc_boundary,
        crate::simd::first_osc_boundary
    )
}

/// SWAR mask for DCS boundaries.
///
/// `> DEL`, `CAN`, `SUB`, `ESC`, `DEL`.
#[inline(always)]
const fn dcs_stop_mask(w: u64) -> u64 {
    (w & SPLAT_80)
        | swar_byte_eq(w, CAN)
        | swar_byte_eq(w, SUB)
        | swar_byte_eq(w, ESC)
        | swar_byte_eq(w, DEL)
}

/// Index of the first byte that ends a DCS passthrough run; see
/// [`is_dcs_boundary`] for the class.
#[inline(always)]
pub fn first_dcs_boundary(bytes: &[u8]) -> usize {
    if let Some(n) = first_stop_in_word::<8>(bytes, dcs_stop_mask) {
        return n;
    }
    scan_or_simd!(
        bytes,
        dcs_stop_mask,
        is_dcs_boundary,
        crate::simd::first_dcs_boundary
    )
}

#[cfg(all(test, feature = "simd"))]
mod tests {
    use super::*;

    /// The SIMD scans must agree with the SWAR scans, which the parser and
    /// width fast paths both trust.
    #[test]
    fn simd_scans_match_swar() {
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
                crate::simd::first_non_printable_ascii(bytes),
                first_where(bytes, non_printable_mask, is_non_printable),
                "non-printable at len {len}"
            );
            assert_eq!(
                crate::simd::first_non_ascii(bytes),
                first_where(bytes, non_ascii_mask, is_non_ascii),
                "non-ASCII at len {len}"
            );
            assert_eq!(
                crate::simd::first_osc_boundary(bytes),
                first_where(bytes, osc_stop_mask, is_osc_boundary),
                "OSC boundary at len {len}"
            );
            assert_eq!(
                crate::simd::first_dcs_boundary(bytes),
                first_where(bytes, dcs_stop_mask, is_dcs_boundary),
                "DCS boundary at len {len}"
            );
        }
    }
}
