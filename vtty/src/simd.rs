// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! SIMD-accelerated byte-scan and UTF-8 decode helpers for the parser's hot
//! path. Compiled with `simd` (default); the UTF-8→UTF-32 transcode
//! additionally requires `simd_transcode`.

#[cfg(feature = "simd_transcode")]
use fearless_simd::u16x8;
use fearless_simd::{Level, Simd, mask8x16, prelude::*, u8x16, u32x4};

#[cfg(feature = "simd_transcode")]
use crate::utf8::decode_utf8_n;
#[cfg(feature = "simd_transcode")]
use crate::utf8_tables::{SHUFUTF8, UTF8BIGINDEX};
use crate::utils::{C0_C1_MASK, CAN, DEL, ESC, SEMICOLON, SPACE, SUB};
use crate::utils::{is_dcs_boundary, is_esc, is_non_printable, is_osc_boundary};

/// One UTF-8 byte's seven payload bits.
///
/// The lead and continuation markers sit above them. Ungated — the 3-byte
/// decode path is built without `simd_transcode`.
const PAYLOAD_MASK: u32 = 0x7f;

/// What terminates the scan run.
#[derive(Clone, Copy)]
enum ScanKind {
    /// Any byte outside `0x20..=0x7e`.
    NonPrintable,
    /// The `ESC` byte.
    Esc,
    /// OSC payload boundary.
    OscBoundary,
    /// DCS passthrough boundary.
    DcsBoundary,
}

/// Dispatches a kernel to the architecture baseline.
///
/// On x86 with the SSE2 baseline (x86-64, i686) these kernels use only
/// `u8x16`/`u32x4`/`u16x8`, so one SSE2 copy covers every level;
/// `fearless_simd::dispatch!` would compile redundant AVX2/AVX-512 copies.
/// Targets without SSE2 (and non-x86) fall back to the library's dispatch.
macro_rules! dispatch {
    ($level:expr, $simd:pat => $op:expr) => {{
        cfg_select! {
            all(
                any(target_arch = "x86", target_arch = "x86_64"),
                target_feature = "sse2"
            ) => {
                let level = $level;
                let token = match level.as_sse2() {
                    Some(token) => token,
                    None => unreachable!("SSE2 is the target baseline"),
                };
                token.vectorize(|| {
                    let $simd = token;
                    $op
                })
            },
            _ => {
                fearless_simd::dispatch!($level, $simd => $op)
            },
        }
    }};
}

/// Two explicit byte checks, then the vector scan.
///
/// 0- and 1-byte runs are the common shape (ANSI-dense input, `word\r\n`
/// lines, a `;` right after an OSC separator), where dispatch and chunk setup
/// cost more than the scan.
macro_rules! scan_or_fast {
    ($bytes:expr, $kind:ident, $is_stop:expr) => {{
        if matches!($bytes.first(), Some(b) if $is_stop(b)) {
            return 0;
        }
        if matches!($bytes.get(1), Some(b) if $is_stop(b)) {
            return 1;
        }
        let level = Level::baseline();
        dispatch!(level, simd => first_matching(simd, $bytes, ScanKind::$kind))
    }};
}

/// Returns the index of the first byte outside printable ASCII (`0x20..=0x7e`;
/// `0x7f` DEL is dispatched via `execute`), or `bytes.len()` if every byte is
/// printable.
#[inline(always)]
pub(crate) fn first_non_printable(bytes: &[u8]) -> usize {
    scan_or_fast!(bytes, NonPrintable, is_non_printable)
}

/// Index of the first `ESC` byte (`0x1b`), or `bytes.len()` if none. Caps the
/// SIMD UTF-8 decode window at the next sequence introducer, which must
/// reach the escape state rather than be dispatched as `execute`.
#[inline(always)]
pub(crate) fn first_esc(bytes: &[u8]) -> usize {
    let level = Level::baseline();
    dispatch!(level, simd => first_matching(simd, bytes, ScanKind::Esc))
}

/// Index of the first OSC payload boundary — see [`is_osc_boundary`].
#[inline(always)]
pub(crate) fn first_osc_boundary(bytes: &[u8]) -> usize {
    scan_or_fast!(bytes, OscBoundary, is_osc_boundary)
}

/// Index of the first DCS passthrough boundary — see [`is_dcs_boundary`].
#[inline(always)]
pub(crate) fn first_dcs_boundary(bytes: &[u8]) -> usize {
    scan_or_fast!(bytes, DcsBoundary, is_dcs_boundary)
}

/// Classifies a 16-byte chunk.
///
/// The lanes where `kind`'s scan terminator appears.
#[inline(always)]
fn classify_scan<S: Simd>(simd: S, v: u8x16<S>, kind: ScanKind) -> mask8x16<S> {
    match kind {
        ScanKind::NonPrintable => {
            // b < SPACE (C0) or b >= DEL (DEL + high-bit).
            simd.simd_lt_u8x16(v, simd.splat_u8x16(SPACE))
                | simd.simd_ge_u8x16(v, simd.splat_u8x16(DEL))
        }
        ScanKind::Esc => simd.simd_eq_u8x16(v, simd.splat_u8x16(ESC)),
        ScanKind::OscBoundary => {
            // (b & C0_C1_MASK) == 0 → C0 or C1; or b == ';'.
            simd.simd_eq_u8x16(v & simd.splat_u8x16(C0_C1_MASK), simd.splat_u8x16(0))
                | simd.simd_eq_u8x16(v, simd.splat_u8x16(SEMICOLON))
        }
        ScanKind::DcsBoundary => {
            // b >= DEL (DEL itself and every high-bit byte), or CAN/SUB/ESC.
            simd.simd_ge_u8x16(v, simd.splat_u8x16(DEL))
                | simd.simd_eq_u8x16(v, simd.splat_u8x16(CAN))
                | simd.simd_eq_u8x16(v, simd.splat_u8x16(SUB))
                | simd.simd_eq_u8x16(v, simd.splat_u8x16(ESC))
        }
    }
}

/// Index of the first byte matching `kind`, or `bytes.len()` if none. Scans
/// 64-byte chunks for the DCS passthrough (Sixel raster is long), 32-byte for
/// the OSC payload, and 16-byte for the short printable/ESC runs.
#[inline(always)]
fn first_matching<S: Simd>(simd: S, bytes: &[u8], kind: ScanKind) -> usize {
    match kind {
        ScanKind::NonPrintable | ScanKind::Esc => first_matching_16(simd, bytes, kind),
        ScanKind::OscBoundary => first_matching_32(simd, bytes, kind),
        ScanKind::DcsBoundary => first_matching_64(simd, bytes, kind),
    }
}

/// 16-byte chunks, one vector per iteration. Also the tail for the wider scans.
#[inline(always)]
fn first_matching_16<S: Simd>(simd: S, bytes: &[u8], kind: ScanKind) -> usize {
    let (chunks, remainder) = bytes.as_chunks::<16>();
    let mut offset = 0;
    for chunk in chunks {
        let m = classify_scan(simd, u8x16::load_array_ref(simd, chunk), kind);
        if simd.any_true_mask8x16(m) {
            return offset + first_set(m);
        }
        offset += 16;
    }
    match remainder.iter().position(|b| matches_kind(b, kind)) {
        Some(j) => offset + j,
        None => bytes.len(),
    }
}

/// 32-byte chunks, two vectors per iteration.
#[inline(always)]
fn first_matching_32<S: Simd>(simd: S, bytes: &[u8], kind: ScanKind) -> usize {
    let (chunks, remainder) = bytes.as_chunks::<32>();
    let mut offset = 0;
    for chunk in chunks {
        let subs = chunk.as_chunks::<16>().0;
        let m0 = classify_scan(simd, u8x16::load_array(simd, subs[0]), kind);
        let m1 = classify_scan(simd, u8x16::load_array(simd, subs[1]), kind);
        if simd.any_true_mask8x16(m0 | m1) {
            if simd.any_true_mask8x16(m0) {
                return offset + first_set(m0);
            }
            return offset + 16 + first_set(m1);
        }
        offset += 32;
    }
    offset + first_matching_16(simd, remainder, kind)
}

/// 64-byte chunks, four vectors per iteration. The DCS passthrough (Sixel
/// raster) is long enough to pay for the wide scan.
#[inline(always)]
fn first_matching_64<S: Simd>(simd: S, bytes: &[u8], kind: ScanKind) -> usize {
    let (chunks, remainder) = bytes.as_chunks::<64>();
    let mut offset = 0;
    for chunk in chunks {
        let subs = chunk.as_chunks::<16>().0;
        let m0 = classify_scan(simd, u8x16::load_array(simd, subs[0]), kind);
        let m1 = classify_scan(simd, u8x16::load_array(simd, subs[1]), kind);
        let m2 = classify_scan(simd, u8x16::load_array(simd, subs[2]), kind);
        let m3 = classify_scan(simd, u8x16::load_array(simd, subs[3]), kind);
        let any01 = m0 | m1;
        let any23 = m2 | m3;
        if simd.any_true_mask8x16(any01 | any23) {
            if simd.any_true_mask8x16(any01) {
                if simd.any_true_mask8x16(m0) {
                    return offset + first_set(m0);
                }
                return offset + 16 + first_set(m1);
            }
            if simd.any_true_mask8x16(m2) {
                return offset + 32 + first_set(m2);
            }
            return offset + 48 + first_set(m3);
        }
        offset += 64;
    }
    offset + first_matching_32(simd, remainder, kind)
}

/// The scalar predicate for one byte.
#[inline(always)]
const fn matches_kind(b: &u8, kind: ScanKind) -> bool {
    match kind {
        ScanKind::NonPrintable => is_non_printable(b),
        ScanKind::Esc => is_esc(b),
        ScanKind::OscBoundary => is_osc_boundary(b),
        ScanKind::DcsBoundary => is_dcs_boundary(b),
    }
}

/// Index of the first non-zero lane in a 16-lane mask (`0`/`-1`). Scalar
/// early-return — `to_bitmask`/`from_le_bytes` + `trailing_zeros` measured
/// slower here.
#[inline(always)]
fn first_set<S: Simd>(mask: mask8x16<S>) -> usize {
    <[i8; 16]>::from(mask)
        .iter()
        .position(|&m| m != 0)
        .unwrap_or(16)
}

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

    if idx < 64 {
        // Six code points (1/2-byte mix): u16x8 → widen.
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
    } else if idx < 145 {
        // Four code points (2/3-byte mix).
        let arr = finish_u32x4_3byte(simd, perm.bitcast());
        out[..4].copy_from_slice(&arr);
        (4, consumed)
    } else {
        // Three code points (4-byte involved, 145 <= idx < 209).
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

/// Transcode one 64-byte block of validated UTF-8 to UTF-32 (one end-of-code-
/// point mask per block, then a 12-byte chunk loop).
/// Returns `(code_points_written, bytes_consumed)`. A full block consumes
/// 52..=63 bytes (the trailing ≤12 overlap into the next call); a sub-76-byte
/// input falls back to scalar decode.
#[cfg(feature = "simd_transcode")]
#[inline(always)]
fn decode_block<S: Simd>(simd: S, bytes: &[u8], out: &mut [u32]) -> (usize, usize) {
    let n = bytes.len();
    let mut written = 0;
    let mut pos = 0;
    if n >= 76 {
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
        return (written, pos);
    }
    // Sub-64-byte tail: scalar decode.
    while pos < n {
        let b0 = bytes[pos];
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

    #[test]
    fn first_set_finds_first_lane() {
        let level = Level::new();
        dispatch!(level, simd => {
            for j in 0..16 {
                assert_eq!(first_set(mask8x16::from_bitmask(simd, 1 << j)), j, "lane {j}");
            }
            // Several set lanes: the first wins.
            let mask = mask8x16::from_bitmask(simd, (1 << 3) | (1 << 11));
            assert_eq!(first_set(mask), 3);
        });
    }
}
