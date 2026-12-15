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
use crate::utf8::{SHUFUTF8, UTF8BIGINDEX};
use crate::utf8_helpers::decode_utf8_n;

/// Transcodes validated UTF-8 to UTF-32 in 64-byte blocks.
///
/// One end-of-code-point mask per block, then a 12-byte chunk loop. A full
/// block consumes up to 64 bytes (the trailing ≤12 overlap into the next
/// block); the scalar tail finishes once fewer than 76 input bytes or 64
/// output slots remain.
///
/// Returns `(code_points_written, bytes_consumed)`; the caller advances by the
/// byte count and passes the unconsumed remainder (plus any further input) to
/// the next call.
///
/// # Validated-UTF-8 Contract
///
/// The caller must guarantee that `bytes` is valid UTF-8, optionally ending with
/// an incomplete (truncated) multi-byte code point prefix (1–3 trailing bytes),
/// which is left unconsumed for the next chunk.
///
/// Because the SIMD kernels omit continuation-byte and overlong checks for
/// throughput, passing malformed UTF-8 is completely memory-safe
/// (`#![forbid(unsafe_code)]`) and will never panic, but produces unspecified
/// code point values.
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
    while let Some(rem_out) =
        out.get_mut(written..).and_then(|s| s.first_chunk_mut::<BLOCK_MAX_OUTPUT>())
        && let Some(block) = bytes.get(pos..).and_then(|s| s.first_chunk::<BLOCK_WINDOW_LEN>())
    {
        let (cps, step) = transcode_block(simd, block, rem_out);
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
    let zero = simd.splat_i8x16(0);
    while let Some(dst) =
        out.get_mut(*written..).and_then(|s| s.first_chunk_mut::<BLOCK_DECODE_LEN>())
        && let Some(chunk) = bytes.get(*pos..).and_then(|s| s.first_chunk::<BLOCK_DECODE_LEN>())
    {
        let chunks = chunk.as_chunks::<16>().0;
        let a = u8x16::load_array(simd, chunks[0]);
        let b = u8x16::load_array(simd, chunks[1]);
        let c = u8x16::load_array(simd, chunks[2]);
        let d = u8x16::load_array(simd, chunks[3]);
        if simd.any_true_mask8x16(simd.simd_lt_i8x16(((a | b) | (c | d)).bitcast(), zero)) {
            break;
        }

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
    while let Some(dst) = out.get_mut(*written..).and_then(|s| s.first_chunk_mut::<32>())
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
    while let Some(dst) = out.get_mut(*written..).and_then(|s| s.first_chunk_mut::<4>())
        && let Some(&chunk) = bytes.get(*pos..).and_then(|s| s.first_chunk::<16>())
    {
        let v = u8x16::load_array(simd, chunk);
        let perm = simd.swizzle_dyn_u8x16(v, sh).bitcast();
        // `SHUF_3BYTE` puts each lead at byte 2; its top nibble must be `0xe`.
        if simd.any_true_mask32x4(simd.simd_ne_u32x4(perm & lead_hi, lead_e)) {
            break;
        }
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
    while let Some(dst) = out.get_mut(*written..).and_then(|s| s.first_chunk_mut::<16>())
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
    for (i, &chunk) in chunks.iter().enumerate() {
        let v = u32x4::load_array(simd, chunk);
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

/// Decodes the 64-byte decode window of a 76-byte lookahead block, emitting
/// at most [`BLOCK_MAX_OUTPUT`] code points and returning
/// `(code_points_written, bytes_consumed)`.
#[inline(always)]
fn transcode_block<S: Simd>(
    simd: S,
    block: &[u8; BLOCK_WINDOW_LEN],
    out: &mut [u32; BLOCK_MAX_OUTPUT],
) -> (usize, usize) {
    // `block[0..BLOCK_DECODE_LEN]` is the decode window and
    // `block[BLOCK_DECODE_LEN]` resolves the last end bit. `end_mask` bit `i`
    // marks `block[i]` as a code point end (its lookahead byte is not
    // `10xxxxxx`).
    let chunks = block[1..WINDOW_LEN].as_chunks::<16>().0;

    // A byte ends a code point unless it is a continuation (`10xxxxxx`).
    // Signed, continuations are `-128..=-65`, so `>= -64` is the whole
    // non-continuation test in one compare — no mask-and.
    let not_cont_tag = simd.splat_i8x16(-64);
    let mut end_mask = 0_u64;
    for (i, &chunk) in chunks.iter().enumerate() {
        let v = u8x16::load_array(simd, chunk);
        let m = simd.to_bitmask_mask8x16(simd.simd_ge_i8x16(v.bitcast(), not_cont_tag));
        end_mask |= m << (i * 16);
    }

    // Sixteen consecutive 4-byte code points (64 bytes) decode via word-based
    // masks/shifts: a 4-byte code point is a little-endian u32 word, the same
    // arithmetic as `decode_utf8_n`.
    if end_mask == END_MASK_4BYTE {
        let chunks = block[..BLOCK_DECODE_LEN].as_chunks::<16>().0;
        let ws = [
            u8x16::load_array(simd, chunks[0]).bitcast(),
            u8x16::load_array(simd, chunks[1]).bitcast(),
            u8x16::load_array(simd, chunks[2]).bitcast(),
            u8x16::load_array(simd, chunks[3]).bitcast(),
        ];
        let dchunks = out.as_chunks_mut::<16>().0;
        decode_4byte16(simd, ws, &mut dchunks[0]);
        return (16, 64);
    }

    // Thirty-two consecutive 2-byte code points (64 bytes) decode via lead/
    // tail deinterleave, the same masks/shifts as `decode_utf8_n`.
    if end_mask == END_MASK_2BYTE {
        let chunks = block[..BLOCK_DECODE_LEN].as_chunks::<16>().0;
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
        let dchunks = out.as_chunks_mut::<16>().0;
        decode_2byte16(simd, leads0, tails0, &mut dchunks[0]);
        decode_2byte16(simd, leads1, tails1, &mut dchunks[1]);
        return (32, 64);
    }

    let mut written = 0;
    let mut consumed = 0;

    // Up to `BLOCK_MAX_CONSUMED` bytes per window, so `consumed + 16 <= 68 <
    // 76` and the 12-byte tail overlap stays inside `end_mask`.
    while consumed <= BLOCK_MAX_CONSUMED
        && let Some(&win16) = block.get(consumed..).and_then(|s| s.first_chunk::<16>())
        && let Some(rem_out) = out.get_mut(written..)
    {
        // Fewer than eight ASCII bytes: go straight to the table and skip
        // the `cttz` + widen dispatch. Short runs dominate mixed text, so
        // this gate keeps the common case to one AND plus one compare.
        if (end_mask & 0xff) != 0xff {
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
            8..=11 if let Some(dst8) = rem_out.first_chunk_mut::<8>() => {
                widen_ascii8(u8x16::load_array(simd, win16), dst8);
                written += 8;
                consumed += 8;
                end_mask >>= 8;
            }
            // Twelve to fifteen ASCII bytes widen to twelve code points.
            12..=15 if let Some(dst12) = rem_out.first_chunk_mut::<12>() => {
                widen_ascii12(u8x16::load_array(simd, win16), dst12);
                written += 12;
                consumed += 12;
                end_mask >>= 12;
            }
            // Sixteen or more ASCII bytes widen to sixteen code points.
            16.. if let Some(dst16) = rem_out.first_chunk_mut::<16>() => {
                widen_ascii16(u8x16::load_array(simd, win16), dst16);
                written += 16;
                consumed += 16;
                end_mask >>= 16;
            }
            // Unreachable: `trailing_ones() < 8` is gated above, and the widen
            // guards always have enough free output slots.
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
    bytes: [u8; 16],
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

    let v = u8x16::load_array(simd, bytes);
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
    for (i, &w) in ws.iter().enumerate() {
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
    let mut written = 0;
    let mut pos = 0;

    while let Some(dst) = out.get_mut(written..).and_then(|s| s.first_chunk_mut::<16>())
        && let Some(&chunk) = bytes.get(pos..).and_then(|s| s.first_chunk::<16>())
    {
        let v = u8x16::load_array(simd, chunk);
        // Non-ASCII is bit 7 set: signed `< 0` tests it in one compare.
        if simd.any_true_mask8x16(simd.simd_lt_i8x16(v.bitcast(), simd.splat_i8x16(0))) {
            break;
        }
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
    use alloc::vec::Vec;

    use super::*;
    use crate::utf8::classify;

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

    /// Where the simulated block loop decodes each code point, without running
    /// the SIMD kernels; summing every path must equal the code point count.
    struct PathStats {
        cps: u64,
        blocks: u64,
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

    /// The block-loop simulation accounts for every code point in the gap
    /// corpora, and the block loop runs.
    #[test]
    fn block_loop_simulation_accounts_for_every_code_point() {
        let seeds: &[&str] = &[
            "Съешь же ещё этих мягких французских булок да выпей чаю. ",
            "aaaaaaaaaaaaaaaé",
            "aaaaaaaaaaaaaaa—",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaé",
            "Cafe patrons enjoy a naïve résumé of 42 items — mostly plain text. ",
        ];
        for &seed in seeds {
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
            assert!(s.blocks > 0, "{seed:?}: the block loop must run");
            assert_eq!(accounted, s.cps, "{seed:?}: every code point must be accounted for");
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
            simd => decode_utf8_12(simd, bytes, 0b111_111, &mut out)
        );
        assert_eq!((cps, consumed), (0, 0), "must not emit partial output");
        assert_eq!(out, [0; 5], "buffer must stay untouched");
    }

    /// Every C0, DEL, and C1 control at every offset and tail alignment, plus
    /// the control-free boundary case.
    #[test]
    fn first_control_finds_every_control_at_every_offset() {
        // Control-free code points at the control-range edges: `0x20` just
        // above C0, `0x7e` just below DEL, `0xa0` just above C1, plus a CJK
        // and an emoji for the non-ASCII lanes.
        let safe_cps: [u32; 5] = [0x20, 0x7e, 0xa0, 0x4e2d, 0x1f680];
        crate::for_each_level(|label, level| {
            for control in (0x00..=0x1f).chain(0x7f..=0x9f) {
                for offset in 0..=67 {
                    for len in (offset + 1)..=(offset + 5).min(68) {
                        let mut cps = alloc::vec![0x41_u32; len];
                        cps[offset] = control;
                        assert_eq!(
                            crate::dispatch!(level, simd => first_control(simd, &cps)),
                            Some(offset),
                            "{label}: {control:#x} at {offset}/{len}"
                        );
                    }
                }
            }
            for len in 0..=68 {
                let cps: Vec<u32> = (0..len).map(|i| safe_cps[i % safe_cps.len()]).collect();
                assert_eq!(
                    crate::dispatch!(level, simd => first_control(simd, &cps)),
                    None,
                    "{label}: control-free len {len}"
                );
            }
        });
    }

    /// Random buffers with several controls: the earliest one wins.
    #[test]
    fn first_control_finds_the_earliest_control() {
        let mut seed = 0xc0de_c0de_c0de_c0de_u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        crate::for_each_level(|label, level| {
            for _ in 0..2000 {
                let len = 1 + (next() as usize % 68);
                let mut cps = alloc::vec![0_u32; len];
                for cp in &mut cps {
                    let r = next();
                    *cp = match r % 4 {
                        0 => (r >> 2) as u32 % 0x20,
                        1 => 0x7f + (r >> 2) as u32 % 0x21,
                        _ => b'a' as u32 + (r >> 2) as u32 % 26,
                    };
                }
                let expected = cps.iter().position(|&cp| cp < 0x20 || (0x7f..=0x9f).contains(&cp));
                assert_eq!(
                    crate::dispatch!(level, simd => first_control(simd, &cps)),
                    expected,
                    "{label}: {cps:?}"
                );
            }
        });
    }
}

/// Streaming and backend coverage: every dispatch level, every output-buffer
/// size, straddling and truncated tails, and randomized round-trips.
#[cfg(test)]
mod streaming_tests {
    use alloc::vec::Vec;

    use super::*;

    /// The reference decoder for every round-trip.
    fn reference(bytes: &[u8]) -> Vec<u32> {
        let Ok(s) = core::str::from_utf8(bytes) else {
            return Vec::new(); // unreachable: every test input is valid UTF-8
        };
        s.chars().map(|c| c as u32).collect()
    }

    /// Streams `bytes` through `transcode_utf8` with an `out_len`-slot output
    /// buffer, asserting forward progress on every call and returning the
    /// decoded code points.
    fn stream(level: fearless_simd::Level, bytes: &[u8], out_len: usize) -> Vec<u32> {
        let mut out = alloc::vec![0_u32; out_len];
        let mut cps = Vec::new();
        let mut pos = 0;
        while pos < bytes.len() {
            let (written, consumed) =
                crate::dispatch!(level, simd => transcode_utf8(simd, &bytes[pos..], &mut out));
            assert!(consumed > 0, "no progress at pos {pos} (out_len {out_len})");
            assert!(written <= out_len, "wrote past the {out_len}-slot buffer");
            cps.extend_from_slice(&out[..written]);
            pos += consumed;
        }
        cps
    }

    #[test]
    fn streams_round_trip_on_all_levels() {
        // Every code point width, so each streak and the block/scalar paths
        // all run.
        let corpus = "aZ0- 水中€ 🚀👍 éüñø — … naïve résumé 42";
        let bytes = corpus.as_bytes();
        let expected = reference(bytes);
        crate::for_each_level(|label, level| {
            assert_eq!(stream(level, bytes, 4096), expected, "{label}");
        });
    }

    #[test]
    fn streams_with_every_output_buffer_size() {
        let corpus = "a水🚀e水 naïve résumé 42 — …";
        let bytes = corpus.as_bytes();
        let expected = reference(bytes);
        crate::for_each_level(|label, level| {
            // Generous, exact-fit, and every small chunk size 1..=65, so a code
            // point is never split or dropped when the buffer runs out.
            let mut sizes = alloc::vec![expected.len() * 4, expected.len()];
            sizes.extend(1..=65);
            for &out_len in &sizes {
                assert_eq!(stream(level, bytes, out_len), expected, "{label}, out_len {out_len}");
            }
        });
    }

    #[test]
    fn code_points_slide_across_every_boundary() {
        // A 2-, 3-, and 4-byte code point starting at every byte offset
        // 0..=80, so each straddles the 16-byte ascii-tail, the 64-byte block
        // decode, and the 76-byte block-window boundaries in turn.
        for &s in &["é", "水", "🚀"] {
            for offset in 0..=80 {
                let mut bytes = alloc::vec![b'a'; 160];
                bytes.splice(offset..offset, s.as_bytes().iter().copied());
                bytes.truncate(160);
                let expected = reference(&bytes);
                crate::for_each_level(|label, level| {
                    // A whole-buffer pass exercises the block loop; a tiny
                    // buffer forces chunking, so the code point is also split
                    // across output-buffer boundaries.
                    assert_eq!(
                        stream(level, &bytes, 256),
                        expected,
                        "{label} (block): {s:?} at {offset}"
                    );
                    assert_eq!(
                        stream(level, &bytes, 3),
                        expected,
                        "{label} (small): {s:?} at {offset}"
                    );
                });
            }
        }
    }

    #[test]
    fn truncated_multibyte_tails_stop_cleanly() {
        // A 2/3/4-byte lead with its continuation bytes dropped, at every
        // block-boundary-adjacent offset, must decode the ASCII prefix and
        // stop cleanly before the truncated tail (no partial write, no panic).
        let tails: &[&[u8]] = &[&[0xc3], &[0xe6, 0xb0], &[0xf0, 0x9f, 0x9a]];
        for prefix_len in [0, 15, 16, 52, 63, 64, 75, 76] {
            for &tail in tails {
                let mut input = alloc::vec![b'a'; prefix_len];
                input.extend_from_slice(tail);
                let expected = reference(&input[..prefix_len]);
                crate::for_each_level(|label, level| {
                    let mut out = alloc::vec![0_u32; prefix_len + 8];
                    let (written, consumed) =
                        crate::dispatch!(level, simd => transcode_utf8(simd, &input, &mut out));
                    assert_eq!(
                        (written, consumed),
                        (prefix_len, prefix_len),
                        "{label}: prefix={prefix_len}, tail={tail:?}"
                    );
                    assert_eq!(&out[..written], expected.as_slice());
                });
            }
        }
    }

    #[test]
    fn randomized_sequences_round_trip() {
        // A pool spanning all four widths. Long same-width bursts exercise the
        // `*_streak` paths; mixed segments exercise transcode_block,
        // decode_utf8_12 (all 209 SHUFUTF8 entries), ascii_tail, and
        // transcode_scalar.
        let widths: &[&str] = &[
            "a", "Z", " ", "\n", "0", "#", "*", // 1-byte
            "é", "ñ", "ü", "Я", "ж", "α", "Ω", // 2-byte
            "中", "文", "泳", "咏", "あ", "한", "—", "…", // 3-byte
            "🚀", "🦀", "🎉", "🔥", "😀", "🏳", "🌈", // 4-byte
        ];
        let mut seed = 0xdead_beef_cafe_f00d_u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        crate::for_each_level(|label, level| {
            for _ in 0..3000 {
                let mut bytes = Vec::new();
                while bytes.len() < 160 {
                    if next() & 1 == 0 {
                        // A 64..=96-byte run of one width, long enough to enter
                        // the streak paths.
                        let s = widths[(next() as usize) % widths.len()];
                        let target = bytes.len() + 64 + (next() as usize % 33);
                        while bytes.len() < target {
                            bytes.extend_from_slice(s.as_bytes());
                        }
                    } else {
                        // A short mixed segment.
                        let n = 8 + (next() as usize % 24);
                        for _ in 0..n {
                            let s = widths[(next() as usize) % widths.len()];
                            bytes.extend_from_slice(s.as_bytes());
                        }
                    }
                }
                let expected = reference(&bytes);
                assert_eq!(stream(level, &bytes, 512), expected, "{label}");
                assert_eq!(stream(level, &bytes, 5), expected, "{label} (chunked)");
            }
        });
    }
}
