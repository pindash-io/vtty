// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! SIMD-accelerated byte scans for the hot paths.

use fearless_simd::{Level, Simd, mask8x16, prelude::*, u8x16, u32x4};

use crate::byte::{C0_C1_MASK, CAN, DEL, ESC, SEMICOLON, SPACE, SUB};
use crate::byte::{is_dcs_boundary, is_esc, is_non_ascii, is_non_printable, is_osc_boundary};

/// What terminates the scan run.
#[derive(Clone, Copy)]
enum ScanKind {
    /// Any byte outside `0x20..=0x7e`.
    NonPrintable,
    /// A high-bit (`>= 0x80`) byte.
    NonAscii,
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
#[macro_export]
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
                $crate::fearless_simd::Simd::vectorize(
                    token,
                    #[inline(always)]
                    || {
                        let $simd = token;
                        $op
                    },
                )
            },
            _ => {
                $crate::fearless_simd::dispatch!($level, $simd => $op)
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
pub(crate) fn first_non_printable_ascii(bytes: &[u8]) -> usize {
    scan_or_fast!(bytes, NonPrintable, is_non_printable)
}

/// Index of the first high-bit (`>= 0x80`) byte, or `bytes.len()`.
#[inline(always)]
pub(crate) fn first_non_ascii(bytes: &[u8]) -> usize {
    scan_or_fast!(bytes, NonAscii, is_non_ascii)
}

/// Index of the first `ESC` byte (`0x1b`), or `bytes.len()` if none.
#[inline(always)]
pub fn first_esc(bytes: &[u8]) -> usize {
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
        ScanKind::NonAscii => simd.simd_ge_u8x16(v, simd.splat_u8x16(0x80)),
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
        ScanKind::NonPrintable | ScanKind::NonAscii | ScanKind::Esc => {
            first_matching_16(simd, bytes, kind)
        }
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
        ScanKind::NonAscii => is_non_ascii(b),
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

/// One UTF-8 byte's seven payload bits.
///
/// The lead and continuation markers sit above them.
pub(super) const PAYLOAD_MASK: u32 = 0x7f;

/// Mask + shift + or a shuffled `u32x4` (the 3-byte `0x924` layout) into four
/// code points. Shared by [`decode_3byte`] and the 2/3-byte-mix table path.
#[inline(always)]
pub(super) fn finish_u32x4_3byte<S: Simd>(simd: S, p: u32x4<S>) -> [u32; 4] {
    let ascii = p & simd.splat_u32x4(PAYLOAD_MASK);
    let middle = simd.shr_u32x4(p & simd.splat_u32x4(0x3f00), 2);
    let high = simd.shr_u32x4(p & simd.splat_u32x4(0x0f0000), 4);
    ((ascii | middle) | high).into()
}

/// Decode four consecutive 3-byte code points from 16 bytes (the last 4 are
/// ignored). The simdutf `0x924` fast path: one fixed shuffle gathers each
/// 3-byte group into a u32 lane, then mask + shift + or.
#[inline(always)]
pub(super) fn decode_3byte<S: Simd>(simd: S, bytes: &[u8; 16]) -> [u32; 4] {
    let v = u8x16::load_array_ref(simd, bytes);
    // Gather [2,1,0] [5,4,3] [8,7,6] [11,10,9] into four little-endian u32
    // lanes. Index 0 pads the high byte of each lane; `finish_u32x4_3byte`
    // ignores that byte, so every index is in range and `swizzle_dyn` suffices.
    let sh = u8x16::load_array(simd, [2, 1, 0, 0, 5, 4, 3, 0, 8, 7, 6, 0, 11, 10, 9, 0]);
    let perm = simd.swizzle_dyn_u8x16(v, sh);
    finish_u32x4_3byte(simd, perm.bitcast())
}

/// Decode four consecutive 3-byte code points (12 bytes) into `[u32; 4]` via
/// the architecture baseline.
#[inline(always)]
pub fn decode_3byte_dispatch(bytes: &[u8; 16]) -> [u32; 4] {
    let level = Level::baseline();
    dispatch!(level, simd => decode_3byte(simd, bytes))
}

#[cfg(test)]
mod tests {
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
}
