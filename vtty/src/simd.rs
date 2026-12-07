// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! SIMD UTF-8 decode helpers for the parser's hot path. Compiled with `simd`
//! (default); the UTF-8→UTF-32 transcode additionally requires
//! `simd_transcode`.

#[cfg(feature = "simd_transcode")]
use vtty_simd::fearless_simd::u16x8;
use vtty_simd::fearless_simd::{Level, Simd, prelude::*, u8x16, u32x4};
use vtty_simd::{DEL, SPACE, dispatch};

#[cfg(feature = "simd_transcode")]
use crate::utf8::decode_utf8_n;
#[cfg(feature = "simd_transcode")]
use crate::utf8_tables::{SHUFUTF8, UTF8BIGINDEX};

/// One UTF-8 byte's seven payload bits.
///
/// The lead and continuation markers sit above them. Ungated — the 3-byte
/// decode path is built without `simd_transcode`.
const PAYLOAD_MASK: u32 = 0x7f;

/// Mask + shift + or a shuffled `u32x4` (the 3-byte `0x924` layout) into four
/// code points. Shared by [`decode_3byte`] and the 2/3-byte-mix table path.
#[inline(always)]
fn finish_u32x4_3byte<S: Simd>(simd: S, p: u32x4<S>) -> [u32; 4] {
    let ascii = p & simd.splat_u32x4(PAYLOAD_MASK);
    let middle = simd.shr_u32x4(p & simd.splat_u32x4(0x3f00), 2);
    let high = simd.shr_u32x4(p & simd.splat_u32x4(0x0f0000), 4);
    ((ascii | middle) | high).into()
}

/// Decode four consecutive 3-byte code points from 16 bytes (the last 4 are
/// ignored). The simdutf `0x924` fast path: one fixed shuffle gathers each
/// 3-byte group into a u32 lane, then mask + shift + or.
#[inline(always)]
fn decode_3byte<S: Simd>(simd: S, bytes: &[u8; 16]) -> [u32; 4] {
    let v = u8x16::load_array_ref(simd, bytes);
    // Gather [2,1,0] [5,4,3] [8,7,6] [11,10,9] into four little-endian u32
    // lanes. Index 0 pads the high byte of each lane; `finish_u32x4_3byte`
    // ignores that byte, so every index is in range and `swizzle_dyn` suffices.
    let sh = u8x16::load_array(simd, [2, 1, 0, 0, 5, 4, 3, 0, 8, 7, 6, 0, 11, 10, 9, 0]);
    let perm = simd.swizzle_dyn_u8x16(v, sh);
    finish_u32x4_3byte(simd, perm.bitcast())
}

/// Decode four consecutive 3-byte code points (12 bytes) into `[u32; 4]` via
/// the runtime-dispatched SIMD level (used by the scalar mixed loop).
#[cfg(not(feature = "simd_transcode"))]
#[inline(always)]
pub(crate) fn decode_3byte_dispatch(bytes: &[u8; 16]) -> [u32; 4] {
    let level = Level::baseline();
    dispatch!(level, simd => decode_3byte(simd, bytes))
}

/// Decode up to 12 bytes of validated UTF-8 into `out`, using the pre-shifted
/// `end_mask` (bit `i` = byte `i` ends a code point). Returns
/// `(code_points_written, bytes_consumed)`. Mirrors simdutf's
/// `convert_masked_utf8_to_utf32` (`0x924` 3-byte fast path, then the table).
#[cfg(feature = "simd_transcode")]
#[inline(always)]
fn decode_utf8_12<S: Simd>(
    simd: S,
    bytes: &[u8; 16],
    end_mask: u64,
    out: &mut [u32],
) -> (usize, usize) {
    let m12 = (end_mask & 0xfff) as usize;

    // 4 × 3-byte fast path.
    if m12 == 0x924 {
        let arr = decode_3byte(simd, bytes);
        out[..4].copy_from_slice(&arr);
        return (4, 12);
    }

    let [idx, consumed] = UTF8BIGINDEX[m12];
    let idx = idx as usize;
    let consumed = consumed as usize;
    if idx >= 209 {
        return (0, consumed);
    }

    let v = u8x16::load_array_ref(simd, bytes);
    let sh = u8x16::load_array(simd, SHUFUTF8[idx]);
    let perm = simd.swizzle_dyn_precise_u8x16(v, sh);

    match idx {
        // Six code points (1/2-byte mix): u16x8 → widen.
        ..64 => {
            let p = perm.bitcast::<u16x8<S>>();
            let ascii = p & simd.splat_u16x8(PAYLOAD_MASK as u16);
            let high = simd.shr_u16x8(p & simd.splat_u16x8(0x1f00), 2);
            let composed = ascii | high;
            let (lo, hi) = composed.widen();
            let lo: [u32; 4] = lo.into();
            let hi: [u32; 4] = hi.into();
            out[..4].copy_from_slice(&lo);
            out[4..6].copy_from_slice(&hi[..2]);
            (6, consumed)
        }
        // Four code points (2/3-byte mix).
        64..145 => {
            let arr = finish_u32x4_3byte(simd, perm.bitcast());
            out[..4].copy_from_slice(&arr);
            (4, consumed)
        }
        // Three code points (4-byte involved, 145 <= idx < 209).
        _ => {
            let p = perm.bitcast::<u32x4<S>>();
            let ascii = p & simd.splat_u32x4(PAYLOAD_MASK);
            let middle = simd.shr_u32x4(p & simd.splat_u32x4(0x3f00), 2);
            let correct = simd.shr_u32x4(p & simd.splat_u32x4(0x400000), 1);
            let middlehigh = simd.shr_u32x4(correct ^ (p & simd.splat_u32x4(0x3f0000)), 4);
            let high = simd.shr_u32x4(p & simd.splat_u32x4(0x07000000), 6);
            let composed = (ascii | middle) | (high | middlehigh);
            let arr: [u32; 4] = composed.into();
            out[..3].copy_from_slice(&arr[..3]);
            (3, consumed)
        }
    }
}

/// Transcode one 64-byte block of validated UTF-8 to UTF-32 (one end-of-code-
/// point mask per block, then a 12-byte chunk loop).
/// Returns `(code_points_written, bytes_consumed)`. A full block consumes
/// 52..=63 bytes (the trailing ≤12 overlap into the next call); a sub-76-byte
/// input falls back to scalar decode.
#[cfg(feature = "simd_transcode")]
#[inline(always)]
fn decode_block<S: Simd>(simd: S, bytes: &[u8], out: &mut [u32]) -> (usize, usize) {
    let mut written = 0;
    let mut pos = 0;

    // Sub-76-byte input: scalar decode.
    if bytes.len() < 76 {
        while let Some(&b0) = bytes.get(pos) {
            let (cp, len) = match b0 {
                0x00..=0x7f => (b0 as u32, 1),
                0xe0..=0xef if let Some(chunk) = bytes[pos..].first_chunk::<3>() => {
                    (decode_utf8_n(chunk), 3)
                }
                0xf0..=0xf4 if let Some(chunk) = bytes[pos..].first_chunk::<4>() => {
                    (decode_utf8_n(chunk), 4)
                }
                _ if let Some(chunk) = bytes[pos..].first_chunk::<2>() => (decode_utf8_n(chunk), 2),
                _ => unreachable!("validated UTF-8"),
            };
            out[written] = cp;
            written += 1;
            pos += len;
        }
        return (written, pos);
    }

    // 64-bit continuation mask from the first 64 bytes (4-way unrolled).
    // A continuation byte is `10xxxxxx`: as a signed byte it is `< -64`.
    let cont_mark = simd.splat_i8x16(-64);
    let subs = bytes[..64].as_chunks::<16>().0;
    let m0 = simd.to_bitmask_mask8x16(
        simd.simd_lt_i8x16(u8x16::load_array(simd, subs[0]).bitcast(), cont_mark),
    );
    let m1 = simd.to_bitmask_mask8x16(
        simd.simd_lt_i8x16(u8x16::load_array(simd, subs[1]).bitcast(), cont_mark),
    );
    let m2 = simd.to_bitmask_mask8x16(
        simd.simd_lt_i8x16(u8x16::load_array(simd, subs[2]).bitcast(), cont_mark),
    );
    let m3 = simd.to_bitmask_mask8x16(
        simd.simd_lt_i8x16(u8x16::load_array(simd, subs[3]).bitcast(), cont_mark),
    );

    let cont = (m0 | (m1 << 16)) | ((m2 << 32) | (m3 << 48));
    let mut end_mask = !(cont >> 1);

    // Process up to 52 bytes; the last 12 overlap into the next block.
    while pos < 52
        && let Some(chunk) = bytes[pos..].first_chunk::<16>()
    {
        let (count, consumed) = decode_utf8_12(simd, chunk, end_mask, &mut out[written..]);
        if count == 0 {
            break;
        }
        written += count;
        pos += consumed;
        end_mask >>= consumed;
    }
    (written, pos)
}

/// Runtime-dispatched wrapper for [`decode_block`].
#[cfg(feature = "simd_transcode")]
#[inline(always)]
pub(crate) fn decode_block_dispatch(bytes: &[u8], out: &mut [u32]) -> (usize, usize) {
    let level = Level::baseline();
    dispatch!(level, simd => decode_block(simd, bytes, out))
}

/// Whether any code point in `cps` is a control (`< 0x20`, `DEL`, or
/// `0x80..=0x9f`) — the ones the dispatch loop must split out via `execute`
/// instead of a single `print_codepoints` run.
#[cfg(feature = "simd_transcode")]
#[inline(always)]
pub(crate) fn any_control(cps: &[u32]) -> bool {
    let level = Level::baseline();
    dispatch!(level, simd => any_control_impl(simd, cps))
}

#[cfg(feature = "simd_transcode")]
#[inline(always)]
fn any_control_impl<S: Simd>(simd: S, cps: &[u32]) -> bool {
    let (chunks, tail) = cps.as_chunks::<4>();
    // A control is below SPACE, or DEL and the C1 range above it.
    let space_cp = SPACE as u32;
    let del_cp = DEL as u32;
    let c1_end = 0x9f;

    let space = simd.splat_u32x4(space_cp);
    let del = simd.splat_u32x4(del_cp);
    let c1_span = simd.splat_u32x4(c1_end - del_cp);

    // Return at the first chunk holding a control. Accumulating the masks and
    // branching once is slower: printable text scans every chunk either way,
    // and the accumulator adds a loop-carried dependency (2.2% on `utf8_mixed`).
    for chunk in chunks {
        let v = u32x4::load_array_ref(simd, chunk);
        let c0 = simd.simd_lt_u32x4(v, space);
        let c1 = simd.simd_le_u32x4(v - del, c1_span);
        if simd.any_true_mask32x4(c0 | c1) {
            return true;
        }
    }
    for cp in tail {
        if *cp < space_cp || (del_cp..=c1_end).contains(cp) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    #[test]
    fn decode_3byte_decodes_four_cjk() {
        // 中 (U+4E2D) 文 (U+6587) 日 (U+65E5) 本 (U+672C)
        let bytes = [
            0xe4, 0xb8, 0xad, 0xe6, 0x96, 0x87, 0xe6, 0x97, 0xa5, 0xe6, 0x9c, 0xac, 0, 0, 0, 0,
        ];
        let out = dispatch!(Level::baseline(), simd => decode_3byte(simd, &bytes));
        assert_eq!(out, [0x4e2d, 0x6587, 0x65e5, 0x672c]);
    }

    #[test]
    #[cfg(feature = "simd_transcode")]
    fn decode_block_decodes_mixed_utf8() {
        // a日🚀e日 (ASCII + 3-byte + 4-byte + ASCII + 3-byte), plus padding to
        // reach the 64-byte block threshold.
        let s = "a日🚀e日";
        let mut bytes = s.as_bytes().to_vec();
        bytes.resize(128, b' ');
        let mut out = [0_u32; 76];
        let mut cps = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            let (c, k) = decode_block_dispatch(&bytes[i..], &mut out);
            cps.extend_from_slice(&out[..c]);
            i += k;
        }
        let decoded: Vec<u32> = cps
            .into_iter()
            .take_while(|&cp| cp != b' ' as u32)
            .collect();
        let expected: [u32; 5] = ['a', '日', '🚀', 'e', '日'].map(|c| c as u32);
        assert_eq!(decoded.as_slice(), expected.as_slice());
    }
}
