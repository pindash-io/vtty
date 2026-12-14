// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Adapted from simdutf (MIT/Apache-2.0, Copyright 2021 The simdutf authors):
// <https://github.com/simdutf/simdutf>.
//
// Adapted from xutf (MIT, Copyright 2026 Can Bölük):
// <https://github.com/can1357/xutf>.

//! SIMD UTF-8 to UTF-32 transcode: per-width streak and block fast paths plus
//! a scalar fallback.
//!
//! The ASCII, 2-byte, and 4-byte fast paths adapt [xutf]'s kernels; the
//! 3-byte path and shuffle/big-index tables reimplement [simdutf]'s `0x924`
//! fast path and `shufutf8`/`utf8bigindex` tables as `const fn`, so no table
//! data is checked in.
//!
//! [simdutf]: <https://github.com/simdutf/simdutf>
//! [xutf]: <https://github.com/can1357/xutf>

use fearless_simd::prelude::*;
use fearless_simd::{Simd, u8x16, u16x8, u32x4};

use crate::constants::simd::SHUF_3BYTE;
use crate::constants::transcode::{
    BLOCK_DECODE_LEN, BLOCK_MAX_CONSUMED, BLOCK_MAX_OUTPUT, BLOCK_WINDOW_LEN, END_MASK_2BYTE,
    END_MASK_4BYTE, LEAD_IDX, TAIL_IDX, WINDOW_LEN,
};
use crate::constants::{CONT_PAYLOAD, DEL, LEAD2_PAYLOAD, LEAD4_PAYLOAD, PAYLOAD_MASK, SPACE};
use crate::simd::{decode_3byte, finish_u32x4_3byte};
use crate::utf8::decode_utf8_n;

/// 209 × 16-byte shuffle patterns, 16-byte aligned so a load never crosses a
/// cache line.
#[repr(align(16))]
struct ShufTable([[u8; 16]; 209]);

/// The 209 shuffle patterns.
static SHUFUTF8: ShufTable = ShufTable(build_shufutf8());

/// 4096 × (shuffle index, consumed bytes).
static UTF8BIGINDEX: [[u8; 2]; 4096] = build_utf8bigindex();

/// Lexicographic rank of a 6-tuple of 1..=2 (indices 0..=63).
const fn rank6(s: [u8; 6]) -> u8 {
    ((s[0] - 1) << 5)
        + ((s[1] - 1) << 4)
        + ((s[2] - 1) << 3)
        + ((s[3] - 1) << 2)
        + ((s[4] - 1) << 1)
        + (s[5] - 1)
}

/// Lexicographic rank of a 4-tuple of 1..=3 (indices 64..=144).
const fn rank4(s: [u8; 4]) -> u8 {
    64 + (s[0] - 1) * 27 + (s[1] - 1) * 9 + (s[2] - 1) * 3 + (s[3] - 1)
}

/// Lexicographic rank of a 3-tuple of 1..=4 (indices 145..=208).
const fn rank3(s: [u8; 3]) -> u8 {
    145 + (s[0] - 1) * 16 + (s[1] - 1) * 4 + (s[2] - 1)
}

/// Byte size of each code point, as the gaps between the set bits of the
/// 12-bit `mask` (each bit marks a code point's end); the unused tail stays
/// zero.
const fn codepoint_sizes(mask: u32) -> [u8; 6] {
    let mut sizes = [0; 6];
    let mut n = 0;
    // `-1` makes the first code point's size its end index plus one.
    let mut prev = -1_i32;
    let mut i = 0_i32;
    while i < 12 && n < 6 {
        if mask & (1 << i) != 0 {
            sizes[n] = (i - prev) as u8;
            prev = i;
            n += 1;
        }
        i += 1;
    }
    sizes
}

/// Number of set bits in the 12-bit mask.
const fn codepoint_count(mask: u32) -> u8 {
    (mask & 0xfff).count_ones() as u8
}

/// Classifies a 12-bit mask into `(shuffle index, consumed bytes)`.
const fn classify(mask: u32) -> (u8, u8) {
    match (codepoint_count(mask), codepoint_sizes(mask)) {
        (6.., [a @ ..=2, b @ ..=2, c @ ..=2, d @ ..=2, e @ ..=2, f @ ..=2, ..]) => {
            (rank6([a, b, c, d, e, f]), a + b + c + d + e + f)
        }
        (4.., [a @ ..=3, b @ ..=3, c @ ..=3, d @ ..=3, ..]) => (rank4([a, b, c, d]), a + b + c + d),
        (3.., [a @ ..=4, b @ ..=4, c @ ..=4, ..]) => (rank3([a, b, c]), a + b + c),
        _ => (209, 12),
    }
}

/// Writes one code point's `n` bytes reversed into `out` at `o`, then
/// advances `pos` by `n`. The lane tail is pre-filled with `0xff`.
const fn put(out: &mut [u8; 16], o: usize, n: u8, pos: &mut u8) {
    let size = n as usize;
    let mut j = 0_usize;
    while j < size {
        out[o + j] = *pos + (size - 1 - j) as u8;
        j += 1;
    }
    *pos += n;
}

/// One code point per `lane`-byte lane, its bytes reversed, the tail `0xff`.
const fn shuf<const N: usize>(s: [u8; N], lane: usize) -> [u8; 16] {
    let mut out = [0xff_u8; 16];
    let mut pos: u8 = 0;
    let mut i = 0_usize;
    while i < N {
        put(&mut out, lane * i, s[i], &mut pos);
        i += 1;
    }
    out
}

/// The 1-based digit at `place` (0 = least significant) of `code` in the
/// given `radix`; enumerates tuples lexicographically in a single loop.
const fn digit(code: usize, radix: usize, place: usize) -> u8 {
    let mut v = code;
    let mut p = 0_usize;
    while p < place {
        v /= radix;
        p += 1;
    }
    (v % radix) as u8 + 1
}

/// Builds `SHUFUTF8`.
///
/// 64 case12 + 81 case123 + 64 case1234 patterns, each in lexicographic
/// order.
const fn build_shufutf8() -> [[u8; 16]; 209] {
    let mut table = [[0_u8; 16]; 209];
    let mut idx = 0_usize;

    // case12 handles 6-tuples of 1..=2 (2^6).
    let mut code = 0_usize;
    while code < 64 {
        table[idx] = shuf::<6>(
            [
                digit(code, 2, 5),
                digit(code, 2, 4),
                digit(code, 2, 3),
                digit(code, 2, 2),
                digit(code, 2, 1),
                digit(code, 2, 0),
            ],
            2,
        );
        idx += 1;
        code += 1;
    }

    // case123 handles 4-tuples of 1..=3 (3^4).
    let mut code = 0_usize;
    while code < 81 {
        table[idx] = shuf::<4>(
            [digit(code, 3, 3), digit(code, 3, 2), digit(code, 3, 1), digit(code, 3, 0)],
            4,
        );
        idx += 1;
        code += 1;
    }

    // case1234 handles 3-tuples of 1..=4 (4^3).
    let mut code = 0_usize;
    while code < 64 {
        table[idx] = shuf::<3>([digit(code, 4, 2), digit(code, 4, 1), digit(code, 4, 0)], 4);
        idx += 1;
        code += 1;
    }

    table
}

/// Builds `UTF8BIGINDEX`.
///
/// Classify every 12-bit mask.
const fn build_utf8bigindex() -> [[u8; 2]; 4096] {
    let mut table = [[0_u8; 2]; 4096];
    let mut mask = 0_u32;
    while mask < 4096 {
        let (idx, consumed) = classify(mask);
        table[mask as usize] = [idx, consumed];
        mask += 1;
    }
    table
}

/// Transcodes validated UTF-8 to UTF-32 in 64-byte blocks (one end-of-code-
/// point mask per block, then a 12-byte chunk loop). A full block consumes
/// 52..=63 bytes (the trailing ≤12 overlap into the next block); the scalar
/// tail finishes once fewer than 76 input bytes or 54 output slots remain.
///
/// Returns `(code_points_written, bytes_consumed)`; the caller advances by the
/// byte count and passes the unconsumed remainder (plus any further input) to
/// the next call.
///
/// # Examples
///
/// ```
/// use vtty_simd::transcode_utf8;
///
/// let mut out = [0_u32; 16];
/// let (written, consumed) = vtty_simd::dispatch!(
///     vtty_simd::fearless_simd::Level::baseline(),
///     simd => transcode_utf8(simd, "hi泳".as_bytes(), &mut out)
/// );
/// assert_eq!((written, consumed), (3, 5));
/// assert_eq!(&out[..written], &['h' as u32, 'i' as u32, '泳' as u32]);
/// ```
#[inline(always)]
#[must_use]
pub fn transcode_utf8<S: Simd>(simd: S, bytes: &[u8], out: &mut [u32]) -> (usize, usize) {
    let mut written = 0;
    let mut pos = 0;

    // Dispatch the streak for the leading run; the block loop then handles the
    // mixed remainder.
    match bytes.first() {
        Some(0x00..=0x7f) => ascii_streak(simd, bytes, out, &mut pos, &mut written),
        Some(0xc2..=0xdf) => two_byte_streak(simd, bytes, out, &mut pos, &mut written),
        Some(0xe0..=0xef) => three_byte_streak(simd, bytes, out, &mut pos, &mut written),
        Some(0xf0..=0xf4) => four_byte_streak(simd, bytes, out, &mut pos, &mut written),
        _ => {}
    }

    // 76-byte lookahead vector loop, then the scalar tail.
    while out.len().saturating_sub(written) >= BLOCK_MAX_OUTPUT
        && let Some(block) = bytes.get(pos..).and_then(|s| s.first_chunk::<BLOCK_WINDOW_LEN>())
        && let Some(window) = block.first_chunk::<WINDOW_LEN>()
        && let Some(rem_out) = out.get_mut(written..)
    {
        let (cps, step) = transcode_block(simd, block, window, rem_out);
        if cps == 0 {
            break;
        }
        written += cps;
        pos += step;
    }

    if let Some(rem_bytes) = bytes.get(pos..)
        && let Some(rem_out) = out.get_mut(written..)
    {
        let (w, c) = ascii_tail(simd, rem_bytes, rem_out);
        written += w;
        pos += c;
        let (tail_written, tail_consumed) = transcode_scalar(&rem_bytes[c..], &mut rem_out[w..]);
        written += tail_written;
        pos += tail_consumed;
    }

    (written, pos)
}

/// Transcodes a leading run of pure ASCII, widening 64 bytes to 64 code
/// points per step, advancing `pos` and `written`.
#[inline(always)]
fn ascii_streak<S: Simd>(
    simd: S,
    bytes: &[u8],
    out: &mut [u32],
    pos: &mut usize,
    written: &mut usize,
) {
    let seven_f = simd.splat_u8x16(0x7f);
    while out.len().saturating_sub(*written) >= BLOCK_DECODE_LEN
        && let Some(chunk) = bytes.get(*pos..).and_then(|s| s.first_chunk::<BLOCK_DECODE_LEN>())
    {
        let chunks = chunk.as_chunks::<16>().0;
        let a = u8x16::load_array(simd, chunks[0]);
        let b = u8x16::load_array(simd, chunks[1]);
        let c = u8x16::load_array(simd, chunks[2]);
        let d = u8x16::load_array(simd, chunks[3]);
        if simd.any_true_mask8x16(simd.simd_gt_u8x16((a | b) | (c | d), seven_f)) {
            break;
        }
        let Some(dst) =
            out.get_mut(*written..).and_then(|s| s.first_chunk_mut::<BLOCK_DECODE_LEN>())
        else {
            break;
        };

        let dchunks = dst.as_chunks_mut::<16>().0;
        widen_ascii16(a, &mut dchunks[0]);
        widen_ascii16(b, &mut dchunks[1]);
        widen_ascii16(c, &mut dchunks[2]);
        widen_ascii16(d, &mut dchunks[3]);
        *written += BLOCK_DECODE_LEN;
        *pos += BLOCK_DECODE_LEN;
    }
}

/// Transcodes a leading run of pure 2-byte code points, deinterleaving and
/// decoding 64 bytes to 32 code points per step, advancing `pos` and `written`.
#[inline(always)]
fn two_byte_streak<S: Simd>(
    simd: S,
    bytes: &[u8],
    out: &mut [u32],
    pos: &mut usize,
    written: &mut usize,
) {
    let lead_sh = u8x16::load_array(simd, LEAD_IDX);
    let tail_sh = u8x16::load_array(simd, TAIL_IDX);
    let eighty = simd.splat_u8x16(0x80);
    let five_f = simd.splat_u8x16(0x5f);
    while out.len().saturating_sub(*written) >= 32
        && let Some(chunk) = bytes.get(*pos..).and_then(|s| s.first_chunk::<BLOCK_DECODE_LEN>())
    {
        let chunks = chunk.as_chunks::<16>().0;
        let a = u8x16::load_array(simd, chunks[0]);
        let b = u8x16::load_array(simd, chunks[1]);
        let c = u8x16::load_array(simd, chunks[2]);
        let d = u8x16::load_array(simd, chunks[3]);
        let leads0 = simd.concat_swizzle_dyn_u8x16(a, b, lead_sh);
        let leads1 = simd.concat_swizzle_dyn_u8x16(c, d, lead_sh);
        // Every lead in `0xc2..=0xdf` (`lead - 0x80 <= 0x5f`); on validated
        // UTF-8 that is exactly 32 consecutive 2-byte code points.
        let range = simd.sub_u8x16(leads0, eighty) | simd.sub_u8x16(leads1, eighty);
        if simd.any_true_mask8x16(simd.simd_gt_u8x16(range, five_f)) {
            break;
        }
        let tails0 = simd.concat_swizzle_dyn_u8x16(a, b, tail_sh);
        let tails1 = simd.concat_swizzle_dyn_u8x16(c, d, tail_sh);
        let Some(dst) = out.get_mut(*written..).and_then(|s| s.first_chunk_mut::<32>()) else {
            break;
        };
        let dchunks = dst.as_chunks_mut::<16>().0;
        decode_2byte16(simd, leads0, tails0, &mut dchunks[0]);
        decode_2byte16(simd, leads1, tails1, &mut dchunks[1]);
        *written += 32;
        *pos += BLOCK_DECODE_LEN;
    }
}

/// Transcodes a leading run of pure 3-byte code points, four per 12 bytes,
/// advancing `pos` and `written`.
#[inline(always)]
fn three_byte_streak<S: Simd>(
    simd: S,
    bytes: &[u8],
    out: &mut [u32],
    pos: &mut usize,
    written: &mut usize,
) {
    let sh = u8x16::load_array(simd, SHUF_3BYTE);
    let lead_hi = simd.splat_u32x4(0x00f0_0000);
    let lead_e = simd.splat_u32x4(0x00e0_0000);
    while out.len().saturating_sub(*written) >= 4
        && let Some(chunk) = bytes.get(*pos..).and_then(|s| s.first_chunk::<16>())
    {
        let v = u8x16::load_array_ref(simd, chunk);
        let perm = simd.swizzle_dyn_u8x16(v, sh).bitcast();
        // `SHUF_3BYTE` puts each lead at byte 2; its top nibble must be `0xe`.
        if simd.any_true_mask32x4(simd.simd_ne_u32x4(perm & lead_hi, lead_e)) {
            break;
        }
        let Some(dst) = out.get_mut(*written..).and_then(|s| s.first_chunk_mut::<4>()) else {
            break;
        };
        *dst = finish_u32x4_3byte(simd, perm);
        *written += 4;
        *pos += 12;
    }
}

/// Transcodes a leading run of pure 4-byte code points, sixteen per 64 bytes,
/// via the little-endian u32 word layout, advancing `pos` and `written`.
#[inline(always)]
fn four_byte_streak<S: Simd>(
    simd: S,
    bytes: &[u8],
    out: &mut [u32],
    pos: &mut usize,
    written: &mut usize,
) {
    let f0 = simd.splat_u32x4(0xf0);
    while out.len().saturating_sub(*written) >= 16
        && let Some(chunk) = bytes.get(*pos..).and_then(|s| s.first_chunk::<BLOCK_DECODE_LEN>())
    {
        let chunks = chunk.as_chunks::<16>().0;
        let a = u8x16::load_array(simd, chunks[0]).bitcast();
        let b = u8x16::load_array(simd, chunks[1]).bitcast();
        let c = u8x16::load_array(simd, chunks[2]).bitcast();
        let d = u8x16::load_array(simd, chunks[3]).bitcast();
        // Every lead (the low byte of each word) has top nibble `0xf`.
        let bad = simd.simd_ne_u32x4(a & f0, f0)
            | simd.simd_ne_u32x4(b & f0, f0)
            | simd.simd_ne_u32x4(c & f0, f0)
            | simd.simd_ne_u32x4(d & f0, f0);
        if simd.any_true_mask32x4(bad) {
            break;
        }
        let Some(dst) = out.get_mut(*written..).and_then(|s| s.first_chunk_mut::<16>()) else {
            break;
        };
        decode_4byte16(simd, [a, b, c, d], dst);
        *written += 16;
        *pos += BLOCK_DECODE_LEN;
    }
}

/// Returns the index of the first control code point in `cps` (`< 0x20`,
/// `DEL`, or `0x80..=0x9f`), or `None` when the run is control-free.
#[inline(always)]
#[must_use]
pub fn first_control<S: Simd>(simd: S, cps: &[u32]) -> Option<usize> {
    let (chunks, remainder) = cps.as_chunks::<4>();
    // A control is below SPACE, or DEL and the C1 range above it.
    let space_cp = SPACE as u32;
    let del_cp = DEL as u32;
    let c1_end = 0x9f;

    let space = simd.splat_u32x4(space_cp);
    let del = simd.splat_u32x4(del_cp);
    let c1_span = simd.splat_u32x4(c1_end - del_cp);

    // Return at the first chunk holding a control. Accumulating the masks and
    // branching once is slower; printable text scans every chunk either way,
    // and the accumulator adds a loop-carried dependency (2.2% on `utf8_mixed`).
    for (i, chunk) in chunks.iter().enumerate() {
        let v = u32x4::load_array_ref(simd, chunk);
        let c0 = simd.simd_lt_u32x4(v, space);
        let c1 = simd.simd_le_u32x4(v - del, c1_span);
        let m = c0 | c1;
        if simd.any_true_mask32x4(m) {
            let lane = m.to_bitmask().trailing_zeros() as usize;
            return Some(i * 4 + lane);
        }
    }

    remainder
        .iter()
        .position(|cp| *cp < space_cp || (del_cp..=c1_end).contains(cp))
        .map(|j| chunks.len() * 4 + j)
}

/// Decodes one 76-byte lookahead window into `out`, emitting at most
/// [`BLOCK_MAX_OUTPUT`] code points and returning
/// `(code_points_written, bytes_consumed)`.
#[inline(always)]
fn transcode_block<S: Simd>(
    simd: S,
    block: &[u8; BLOCK_WINDOW_LEN],
    window: &[u8; WINDOW_LEN],
    out: &mut [u32],
) -> (usize, usize) {
    // `window` is `block[0..WINDOW_LEN]`: `block[0..BLOCK_DECODE_LEN]` is the
    // decode window and `block[BLOCK_DECODE_LEN]` resolves the last end bit.
    // `end_mask` bit `i` marks `block[i]` as a code point end (its lookahead
    // byte is not `10xxxxxx`).
    let chunks = window[1..WINDOW_LEN].as_chunks::<16>().0;

    // A byte ends a code point unless it is a continuation (`10xxxxxx`).
    // Signed, continuations are `-128..=-65`, so `>= -64` is the whole
    // non-continuation test in one compare — no mask-and.
    let not_cont_tag = simd.splat_i8x16(-64);
    let not_cont = |arr: [u8; 16]| {
        let v = u8x16::load_array(simd, arr);
        simd.simd_ge_i8x16(v.bitcast(), not_cont_tag)
    };

    let m0 = simd.to_bitmask_mask8x16(not_cont(chunks[0]));
    let m1 = simd.to_bitmask_mask8x16(not_cont(chunks[1]));
    let m2 = simd.to_bitmask_mask8x16(not_cont(chunks[2]));
    let m3 = simd.to_bitmask_mask8x16(not_cont(chunks[3]));
    let mut end_mask = m0 | (m1 << 16) | (m2 << 32) | (m3 << 48);

    // Sixteen consecutive 4-byte code points (64 bytes) decode via word-based
    // masks/shifts: a 4-byte code point is a little-endian u32 word, the same
    // arithmetic as `decode_utf8_n`.
    if end_mask == END_MASK_4BYTE
        && let Some(dst) = out.first_chunk_mut::<16>()
    {
        let chunks = window[..BLOCK_DECODE_LEN].as_chunks::<16>().0;
        let ws = [
            u8x16::load_array(simd, chunks[0]).bitcast(),
            u8x16::load_array(simd, chunks[1]).bitcast(),
            u8x16::load_array(simd, chunks[2]).bitcast(),
            u8x16::load_array(simd, chunks[3]).bitcast(),
        ];
        decode_4byte16(simd, ws, dst);
        return (16, 64);
    }

    // Thirty-two consecutive 2-byte code points (64 bytes) decode via lead/
    // tail deinterleave, the same masks/shifts as `decode_utf8_n`.
    if end_mask == END_MASK_2BYTE
        && let Some(dst) = out.first_chunk_mut::<32>()
    {
        let chunks = window[..BLOCK_DECODE_LEN].as_chunks::<16>().0;
        let a = u8x16::load_array(simd, chunks[0]);
        let b = u8x16::load_array(simd, chunks[1]);
        let c = u8x16::load_array(simd, chunks[2]);
        let d = u8x16::load_array(simd, chunks[3]);
        let lead_sh = u8x16::load_array(simd, LEAD_IDX);
        let tail_sh = u8x16::load_array(simd, TAIL_IDX);
        let leads0 = simd.concat_swizzle_dyn_u8x16(a, b, lead_sh);
        let tails0 = simd.concat_swizzle_dyn_u8x16(a, b, tail_sh);
        let leads1 = simd.concat_swizzle_dyn_u8x16(c, d, lead_sh);
        let tails1 = simd.concat_swizzle_dyn_u8x16(c, d, tail_sh);
        let dchunks = dst.as_chunks_mut::<16>().0;
        decode_2byte16(simd, leads0, tails0, &mut dchunks[0]);
        decode_2byte16(simd, leads1, tails1, &mut dchunks[1]);
        return (32, 64);
    }

    let mut written = 0;
    let mut consumed = 0;

    // Up to `BLOCK_MAX_CONSUMED` bytes per window, so `consumed + 16 <= 68 <
    // 76` and the 12-byte tail overlap stays inside `end_mask`.
    while consumed <= BLOCK_MAX_CONSUMED
        && let Some(win16) = block.get(consumed..).and_then(|s| s.first_chunk::<16>())
    {
        // Fewer than eight ASCII bytes: go straight to the table and skip
        // the `cttz` + widen dispatch. Short runs dominate mixed text, so
        // this gate keeps the common case to one AND plus one compare.
        if (end_mask & 0xff) != 0xff {
            let Some(rem_out) = out.get_mut(written..) else { break };
            let (cps, step) = decode_utf8_12(simd, win16, end_mask, rem_out);
            if cps == 0 {
                break;
            }
            written += cps;
            consumed += step;
            end_mask >>= step;
            continue;
        }

        // A leading run of eight or more ASCII bytes widens directly.
        match end_mask.trailing_ones() {
            // Eight to eleven ASCII bytes widen to eight code points.
            8..=11
                if let Some(dst8) =
                    out.get_mut(written..).and_then(|s| s.first_chunk_mut::<8>()) =>
            {
                widen_ascii8(u8x16::load_array_ref(simd, win16), dst8);
                written += 8;
                consumed += 8;
                end_mask >>= 8;
            }
            // Twelve to fifteen ASCII bytes widen to twelve code points.
            12..=15
                if let Some(dst12) =
                    out.get_mut(written..).and_then(|s| s.first_chunk_mut::<12>()) =>
            {
                widen_ascii12(u8x16::load_array_ref(simd, win16), dst12);
                written += 12;
                consumed += 12;
                end_mask >>= 12;
            }
            // Sixteen or more ASCII bytes widen to sixteen code points.
            16.. if let Some(dst16) =
                out.get_mut(written..).and_then(|s| s.first_chunk_mut::<16>()) =>
            {
                widen_ascii16(u8x16::load_array_ref(simd, win16), dst16);
                written += 16;
                consumed += 16;
                end_mask >>= 16;
            }
            // Eight-plus ASCII bytes but too few free slots to widen: the
            // table still decodes a 6-code-point window, or breaks below six.
            _ if let Some(rem_out) = out.get_mut(written..) => {
                let (cps, step) = decode_utf8_12(simd, win16, end_mask, rem_out);
                if cps == 0 {
                    break;
                }
                written += cps;
                consumed += step;
                end_mask >>= step;
            }
            // No output slots left.
            _ => break,
        }
    }

    (written, consumed)
}

/// Decodes up to 12 bytes of validated UTF-8 into `out`, using the
/// pre-shifted `end_mask` (bit `i` = byte `i` ends a code point). Returns
/// `(code_points_written, bytes_consumed)`. Mirrors simdutf's
/// `convert_masked_utf8_to_utf32` (`0x924` 3-byte fast path, then the table).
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
        return match out.first_chunk_mut::<4>() {
            Some(dst) => {
                *dst = decode_3byte(simd, bytes);
                (4, 12)
            }
            None => (0, 0),
        };
    }

    let [idx, consumed] = UTF8BIGINDEX[m12];
    let idx = idx as usize;
    let consumed = consumed as usize;
    if idx >= 209 {
        return (0, consumed);
    }

    let v = u8x16::load_array_ref(simd, bytes);
    let sh = u8x16::load_array(simd, SHUFUTF8.0[idx]);
    // SHUFUTF8's `0xff` padding must zero; the plain SSE2 swizzle wraps it to
    // `v[15]`, corrupting the 4-byte code point unpack.
    let perm = simd.swizzle_dyn_precise_u8x16(v, sh);

    match idx {
        // Six code points (1/2-byte mix); u16x8 widens to u32x4.
        ..64 if let Some(dst) = out.first_chunk_mut::<6>() => {
            let p = perm.bitcast::<u16x8<S>>();
            let ascii = p & simd.splat_u16x8(PAYLOAD_MASK as u16);
            let high = simd.shr_u16x8(p & simd.splat_u16x8(0x1f00), 2);
            let composed = ascii | high;
            let (lo, hi) = composed.widen();
            let [l0, l1, l2, l3]: [u32; 4] = lo.into();
            let [h0, h1, _, _]: [u32; 4] = hi.into();
            *dst = [l0, l1, l2, l3, h0, h1];
            (6, consumed)
        }
        // Four code points (2/3-byte mix).
        64..145 if let Some(dst) = out.first_chunk_mut::<4>() => {
            *dst = finish_u32x4_3byte(simd, perm.bitcast());
            (4, consumed)
        }
        // Three code points (4-byte involved, 145 <= idx < 209).
        145.. if let Some(dst) = out.first_chunk_mut::<3>() => {
            let p = perm.bitcast::<u32x4<S>>();
            let ascii = p & simd.splat_u32x4(PAYLOAD_MASK);
            let middle = simd.shr_u32x4(p & simd.splat_u32x4(0x3f00), 2);
            let correct = simd.shr_u32x4(p & simd.splat_u32x4(0x400000), 1);
            let middlehigh = simd.shr_u32x4(correct ^ (p & simd.splat_u32x4(0x3f0000)), 4);
            let high = simd.shr_u32x4(p & simd.splat_u32x4(0x07000000), 6);
            let composed = (ascii | middle) | (high | middlehigh);
            let [c0, c1, c2, _]: [u32; 4] = composed.into();
            *dst = [c0, c1, c2];
            (3, consumed)
        }
        _ => (0, 0),
    }
}

/// Decodes 16 consecutive two-byte code points from deinterleaved lead and
/// tail bytes; each code point fits in `u16`, so the u8 arithmetic widens
/// once to `u16` and once more to `u32`.
#[inline(always)]
fn decode_2byte16<S: Simd>(simd: S, leads: u8x16<S>, tails: u8x16<S>, out: &mut [u32; 16]) {
    let lead = leads & simd.splat_u8x16(LEAD2_PAYLOAD as u8);
    let tail = tails & simd.splat_u8x16(CONT_PAYLOAD as u8);
    let (l0, l1) = lead.widen();
    let (t0, t1) = tail.widen();
    let c0 = simd.shl_u16x8(l0, 6) | t0;
    let c1 = simd.shl_u16x8(l1, 6) | t1;
    let (w0, w1) = c0.widen();
    let (w2, w3) = c1.widen();
    let chunks = out.as_chunks_mut::<4>().0;
    chunks[0] = w0.into();
    chunks[1] = w1.into();
    chunks[2] = w2.into();
    chunks[3] = w3.into();
}

/// Decodes 16 consecutive four-byte code points from four little-endian u32
/// word vectors, the same masks/shifts as `decode_utf8_n`.
#[inline(always)]
fn decode_4byte16<S: Simd>(simd: S, ws: [u32x4<S>; 4], out: &mut [u32; 16]) {
    let f7 = simd.splat_u32x4(LEAD4_PAYLOAD);
    let f3f = simd.splat_u32x4(CONT_PAYLOAD);
    let chunks = out.as_chunks_mut::<4>().0;
    for (i, w) in ws.into_iter().enumerate() {
        let a = simd.shl_u32x4(w & f7, 18);
        let b = simd.shl_u32x4(simd.shr_u32x4(w, 8) & f3f, 12);
        let c = simd.shl_u32x4(simd.shr_u32x4(w, 16) & f3f, 6);
        let d = simd.shr_u32x4(w, 24) & f3f;
        chunks[i] = ((a | b) | (c | d)).into();
    }
}

/// Widens 8 ASCII bytes to 8 `u32` code points.
#[inline(always)]
fn widen_ascii8<S: Simd>(v: u8x16<S>, out: &mut [u32; 8]) {
    let (lo, _) = v.widen();
    let (q0, q1) = lo.widen();
    let chunks = out.as_chunks_mut::<4>().0;
    chunks[0] = q0.into();
    chunks[1] = q1.into();
}

/// Widens 12 ASCII bytes to 12 `u32` code points.
#[inline(always)]
fn widen_ascii12<S: Simd>(v: u8x16<S>, out: &mut [u32; 12]) {
    let (lo, hi) = v.widen();
    let (q0, q1) = lo.widen();
    let (q2, _) = hi.widen();
    let chunks = out.as_chunks_mut::<4>().0;
    chunks[0] = q0.into();
    chunks[1] = q1.into();
    chunks[2] = q2.into();
}

/// Widens 16 ASCII bytes to 16 `u32` code points.
#[inline(always)]
fn widen_ascii16<S: Simd>(v: u8x16<S>, out: &mut [u32; 16]) {
    let (lo, hi) = v.widen();
    let (q0, q1) = lo.widen();
    let (q2, q3) = hi.widen();
    let chunks = out.as_chunks_mut::<4>().0;
    chunks[0] = q0.into();
    chunks[1] = q1.into();
    chunks[2] = q2.into();
    chunks[3] = q3.into();
}

/// Widens the leading run of ASCII bytes in the final tail with SIMD
/// (16-byte chunks), so `transcode_scalar` only handles the non-ASCII and
/// sub-16-byte remainder. Returns `(code_points_written, bytes_consumed)`.
#[inline(always)]
fn ascii_tail<S: Simd>(simd: S, bytes: &[u8], out: &mut [u32]) -> (usize, usize) {
    let seven_f = simd.splat_u8x16(0x7f);
    let mut written = 0;
    let mut pos = 0;
    while out.len().saturating_sub(written) >= 16
        && let Some(chunk) = bytes.get(pos..).and_then(|s| s.first_chunk::<16>())
    {
        let v = u8x16::load_array_ref(simd, chunk);
        if simd.any_true_mask8x16(simd.simd_gt_u8x16(v, seven_f)) {
            break;
        }
        let Some(dst) = out.get_mut(written..).and_then(|s| s.first_chunk_mut::<16>()) else {
            break;
        };
        widen_ascii16(v, dst);
        written += 16;
        pos += 16;
    }
    (written, pos)
}

/// Transcodes validated UTF-8 to UTF-32 one code point at a time, returning
/// `(code_points_written, bytes_consumed)`.
fn transcode_scalar(bytes: &[u8], out: &mut [u32]) -> (usize, usize) {
    let mut written = 0;
    let mut pos = 0;

    while let Some(dst) = out.get_mut(written)
        && let Some(rem) = bytes.get(pos..)
        && let Some(&b0) = rem.first()
    {
        let (cp, len) = match b0 {
            0x00..=0x7f => (b0 as u32, 1),
            0xc2..=0xdf if let Some(chunk) = rem.first_chunk::<2>() => (decode_utf8_n(chunk), 2),
            0xe0..=0xef if let Some(chunk) = rem.first_chunk::<3>() => (decode_utf8_n(chunk), 3),
            0xf0..=0xf4 if let Some(chunk) = rem.first_chunk::<4>() => (decode_utf8_n(chunk), 4),
            // A truncated multi-byte sequence or invalid lead byte stops
            // cleanly so the caller can carry the leftover bytes across chunks.
            _ => break,
        };
        *dst = cp;
        written += 1;
        pos += len;
    }

    (written, pos)
}

#[cfg(test)]
mod tests {
    use std::vec::Vec;

    use super::*;

    /// Independent reference.
    ///
    /// The Python generator's algorithm with the dedup + sort done by a
    /// `BTreeSet` instead of const-fn ranking.
    fn ref_sizes(mask: u32) -> Vec<usize> {
        let mut sizes = Vec::new();
        let mut prev: Option<i32> = None;
        for i in 0..12 {
            if (mask >> i) & 1 == 1 {
                sizes.push((i - prev.unwrap_or(-1)) as usize);
                prev = Some(i);
            }
        }
        sizes
    }

    /// Reference shuffle.
    ///
    /// `sizes` code points into `lane`-byte lanes (reversed bytes,
    /// `0xff`-padded).
    fn ref_shuf(sizes: &[usize], lane: usize) -> [u8; 16] {
        let mut out = [0xff_u8; 16];
        let mut pos: u8 = 0;
        for (i, &s) in sizes.iter().enumerate() {
            for j in 0..s {
                out[lane * i + j] = pos + (s - 1 - j) as u8;
            }
            pos += s as u8;
        }
        out
    }

    #[test]
    fn tables_match_simdutf_reference() {
        use std::collections::{BTreeSet, HashMap};

        let mut c12: BTreeSet<Vec<usize>> = BTreeSet::new();
        let mut c123: BTreeSet<Vec<usize>> = BTreeSet::new();
        let mut c1234: BTreeSet<Vec<usize>> = BTreeSet::new();
        for x in 0..4096_u32 {
            let s = ref_sizes(x);
            if s.len() >= 6 && s[..6].iter().all(|&v| v <= 2) {
                c12.insert(s[..6].to_vec());
            } else if s.len() >= 4 && s[..4].iter().all(|&v| v <= 3) {
                c123.insert(s[..4].to_vec());
            } else if s.len() >= 3 && s[..3].iter().all(|&v| v <= 4) {
                c1234.insert(s[..3].to_vec());
            }
        }

        let patterns: Vec<Vec<usize>> =
            c12.iter().chain(c123.iter()).chain(c1234.iter()).cloned().collect();
        assert_eq!(patterns.len(), 209, "three cases must total 209 patterns");
        let index: HashMap<Vec<usize>, usize> =
            patterns.iter().enumerate().map(|(i, p)| (p.clone(), i)).collect();

        for (i, p) in patterns.iter().enumerate() {
            let expected = ref_shuf(p, if p.len() == 6 { 2 } else { 4 });
            assert_eq!(SHUFUTF8.0[i], expected, "shufutf8[{i}] for {p:?}");
        }

        for x in 0..4096_u32 {
            let s = ref_sizes(x);
            let (idx, consumed) = if s.len() >= 6 && s[..6].iter().all(|&v| v <= 2) {
                (index[&s[..6].to_vec()], s[..6].iter().sum())
            } else if s.len() >= 4 && s[..4].iter().all(|&v| v <= 3) {
                (index[&s[..4].to_vec()], s[..4].iter().sum())
            } else if s.len() >= 3 && s[..3].iter().all(|&v| v <= 4) {
                (index[&s[..3].to_vec()], s[..3].iter().sum())
            } else {
                (209, 12)
            };
            assert_eq!(
                UTF8BIGINDEX[x as usize],
                [idx as u8, consumed as u8],
                "utf8bigindex[0x{x:03x}]"
            );
        }
    }

    /// Runs the const builders at runtime so their arms are covered, and compares them
    /// with the compile-time tables.
    #[test]
    fn builders_reproduce_the_const_tables() {
        assert_eq!(build_shufutf8(), SHUFUTF8.0);
        assert_eq!(build_utf8bigindex(), UTF8BIGINDEX);
    }

    #[test]
    fn transcode_decodes_mixed_utf8() {
        // a水🚀e水 (ASCII + 3-byte + 4-byte + ASCII + 3-byte), plus padding to
        // reach the 64-byte block threshold.
        let s = "a水🚀e水";
        let mut bytes = s.as_bytes().to_vec();
        bytes.resize(128, b' ');
        let mut out = [0_u32; 76];
        let mut cps = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            let (c, k) = crate::dispatch!(
                fearless_simd::Level::baseline(),
                simd => transcode_utf8(simd, &bytes[i..], &mut out)
            );
            cps.extend_from_slice(&out[..c]);
            i += k;
        }
        let decoded: Vec<u32> = cps.into_iter().take_while(|&cp| cp != b' ' as u32).collect();
        let expected: [u32; 5] = ['a', '水', '🚀', 'e', '水'].map(|c| c as u32);
        assert_eq!(decoded.as_slice(), expected.as_slice());
    }

    /// Simulates `transcode_block`'s decision logic on the cyrillic-2b corpus
    /// and reports where every code point is decoded, without running the
    /// SIMD kernels. Validates the simulation by summing to the real code
    /// point count.
    struct PathStats {
        cps: u64,
        blocks: u64,
        decode12: u64,
        early_breaks: u64,
        widen8: u64,
        widen16: u64,
        case12: u64,
        case123: u64,
        case1234: u64,
        fast924: u64,
        fast4: u64,
        fast2: u64,
        scalar: u64,
    }

    /// Simulates `transcode_block`'s decision logic (no SIMD kernels), valid
    /// for inputs that reach the block loop rather than a 64-byte pure streak.
    fn simulate_block_loop(bytes: &[u8]) -> PathStats {
        let cp_start = |b: u8| !(0x80..0xc0).contains(&b);
        let mut s = PathStats {
            cps: bytes.iter().filter(|&&b| cp_start(b)).count() as u64,
            blocks: 0,
            decode12: 0,
            early_breaks: 0,
            widen8: 0,
            widen16: 0,
            case12: 0,
            case123: 0,
            case1234: 0,
            fast924: 0,
            fast4: 0,
            fast2: 0,
            scalar: 0,
        };
        let mut pos = 0_usize;
        while pos + BLOCK_WINDOW_LEN <= bytes.len() {
            let block = &bytes[pos..pos + BLOCK_WINDOW_LEN];
            s.blocks += 1;
            // `end_mask` bit `i` is set when `block[i + 1]` is not a continuation.
            let mut end_mask = 0_u64;
            for i in 0..BLOCK_DECODE_LEN {
                if cp_start(block[i + 1]) {
                    end_mask |= 1 << i;
                }
            }
            if end_mask == END_MASK_4BYTE {
                s.fast4 += 16;
                pos += 64;
                continue;
            }
            if end_mask == END_MASK_2BYTE {
                s.fast2 += 32;
                pos += 64;
                continue;
            }
            let mut consumed = 0_usize;
            loop {
                if consumed > BLOCK_MAX_CONSUMED {
                    break;
                }
                let t = end_mask.trailing_ones() as usize;
                if t >= 16 {
                    s.widen16 += 16;
                    consumed += 16;
                    end_mask >>= 16;
                } else if t >= 8 {
                    s.widen8 += 8;
                    consumed += 8;
                    end_mask >>= 8;
                } else {
                    s.decode12 += 1;
                    let m12 = (end_mask & 0xfff) as u32;
                    if m12 == 0x924 {
                        s.fast924 += 4;
                        consumed += 12;
                        end_mask >>= 12;
                        continue;
                    }
                    let (idx, step) = classify(m12);
                    let idx = idx as usize;
                    let step = step as usize;
                    if idx >= 209 {
                        s.early_breaks += 1;
                        break;
                    }
                    if idx < 64 {
                        s.case12 += 6;
                    } else if idx < 145 {
                        s.case123 += 4;
                    } else {
                        s.case1234 += 3;
                    }
                    consumed += step;
                    end_mask >>= step;
                }
            }
            pos += consumed;
        }
        s.scalar += bytes[pos..].iter().filter(|&&b| cp_start(b)).count() as u64;
        s
    }

    /// Prints the block-loop path distribution for the gap corpora. Run with
    /// `cargo test -p vtty_simd --all-features -- profile_block_loop_paths -- --nocapture`.
    #[test]
    fn profile_block_loop_paths() {
        let seeds: &[(&str, &str)] = &[
            ("cyrillic-2b", "Съешь же ещё этих мягких французских булок да выпей чаю. "),
            ("syn-m12", "aaaaaaaaaaaaaaaé"),
            ("syn-m3", "aaaaaaaaaaaaaaa—"),
            ("syn-alt", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaé"),
            ("mixed", "Cafe patrons enjoy a naïve résumé of 42 items — mostly plain text. "),
        ];
        for &(name, seed) in seeds {
            let mut bytes = Vec::new();
            while bytes.len() < 256 * 1024 {
                bytes.extend_from_slice(seed.as_bytes());
            }
            bytes.truncate(256 * 1024);
            let s = simulate_block_loop(&bytes);
            let accounted = s.widen8
                + s.widen16
                + s.case12
                + s.case123
                + s.case1234
                + s.fast924
                + s.fast4
                + s.fast2
                + s.scalar;
            std::println!("=== {name}: {} bytes, {} cps ===", bytes.len(), s.cps);
            std::println!(
                "  blocks: {}, decode_utf8_12 calls: {}, early breaks: {}",
                s.blocks,
                s.decode12,
                s.early_breaks
            );
            std::println!("  widen8: {}, widen16: {}", s.widen8, s.widen16);
            std::println!(
                "  case12: {}, case123: {}, case1234: {}",
                s.case12,
                s.case123,
                s.case1234
            );
            std::println!("  fast 0x924: {}, fast4: {}, fast2: {}", s.fast924, s.fast4, s.fast2);
            std::println!("  scalar: {}", s.scalar);
            assert_eq!(accounted, s.cps, "{name}: simulation must account for every code point");
        }
    }

    #[test]
    fn transcode_widens_short_ascii_runs() {
        // A run of 8..=15 ASCII bytes followed by a multi-byte code point
        // exercises the widened ASCII path in the block loop.
        for s in ["aaaaaaaaaaaaaaaé", "aaaaaaaaaaaaaaa—", "aaaaaaaé"] {
            let mut bytes = s.as_bytes().to_vec();
            bytes.resize(128, b' ');
            let mut out = [0_u32; 96];
            let (c, _k) = crate::dispatch!(
                fearless_simd::Level::baseline(),
                simd => transcode_utf8(simd, &bytes, &mut out)
            );
            let decoded: Vec<u32> =
                out[..c].iter().copied().take_while(|&cp| cp != b' ' as u32).collect();
            let expected: Vec<u32> = s.chars().map(|c| c as u32).collect();
            assert_eq!(decoded, expected, "round-trip for {s:?}");
        }
    }

    // Regression: `decode_utf8_12` must not fall through to the 3-code-point
    // arm when a 6-code-point window meets fewer than six free output slots.
    // The old catch-all `_` arm decoded it with the 4-byte arithmetic and
    // reported three code points, silently corrupting the buffer.
    #[test]
    fn decode_utf8_12_refuses_a_partial_six_cp_window() {
        // Six ASCII code points: `end_mask` bits 0..=5 set, `classify` ranks it
        // into the 6-cp (idx < 64) case.
        let bytes = *b"abcdefghijklmnop";
        let mut out = [0_u32; 5];
        let (cps, consumed) = crate::dispatch!(
            fearless_simd::Level::baseline(),
            simd => decode_utf8_12(simd, &bytes, 0b111_111, &mut out)
        );
        assert_eq!((cps, consumed), (0, 0), "must not emit partial output");
        assert_eq!(out, [0; 5], "buffer must stay untouched");
    }
}
