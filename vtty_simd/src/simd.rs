// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! SIMD-accelerated byte scans for the hot paths.

use fearless_simd::prelude::*;
use fearless_simd::{Simd, mask8x16, u8x16, u32x4};

use crate::byte::{
    is_dcs_boundary, is_esc, is_non_ascii, is_non_plain_ascii, is_non_printable, is_osc_boundary,
};
use crate::constants::simd::{LEAD_IDX_16, SHUF_3BYTE, TAIL_IDX_16};
use crate::constants::{
    C0_C1_MASK, CAN, CONT_PAYLOAD, DEL, ESC, LEAD2_PAYLOAD, PAYLOAD_MASK, SEMICOLON, SPACE, SUB,
};

/// What terminates the scan run.
#[derive(Clone, Copy)]
enum ScanKind {
    /// Any byte outside `0x20..=0x7e`.
    NonPrintable,
    /// A high-bit (`>= 0x80`) byte.
    NonAscii,
    /// Outside the printable-ASCII width fast path: non-printable, or a
    /// keycap base (`0-9`, `#`, `*`).
    NonPlainAscii,
    /// The `ESC` byte.
    Esc,
    /// OSC payload boundary.
    OscBoundary,
    /// DCS passthrough boundary.
    DcsBoundary,
}

impl ScanKind {
    /// Whether `b` matches this scan kind.
    #[inline(always)]
    #[must_use]
    const fn matches_byte(self, b: u8) -> bool {
        match self {
            Self::NonPrintable => is_non_printable(b),
            Self::NonAscii => is_non_ascii(b),
            Self::NonPlainAscii => is_non_plain_ascii(b),
            Self::Esc => is_esc(b),
            Self::OscBoundary => is_osc_boundary(b),
            Self::DcsBoundary => is_dcs_boundary(b),
        }
    }
}

/// Dispatches a kernel to the target's SIMD level.
///
/// NEON on aarch64, WASM SIMD on wasm32, SSE4.2 (with an SSE2 fallback) on
/// x86, selected at runtime from the level; the kernels use 128-bit lanes, so
/// AVX2/AVX-512 downgrade to SSE4.2; a `Fallback` level — and any other
/// target — runs the scalar kernels.
#[macro_export]
macro_rules! dispatch {
    ($level:expr, $simd:pat => $op:expr) => {{
        let level = $level;
        cfg_select! {
            all(target_arch = "aarch64", target_feature = "neon") => {
                $crate::__dispatch_with_token!(level.as_neon(), $simd => $op)
            }
            all(target_arch = "wasm32", target_feature = "simd128") => {
                $crate::__dispatch_with_token!(level.as_wasm_simd128(), $simd => $op)
            }
            all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2") => {
                // Sse4_2 (pshufb) downgrades Avx2/Avx-512 to 128-bit lanes;
                // Sse2 is the ambient baseline below it.
                if let Some(token) = level.as_sse4_2() {
                    $crate::__dispatch_with_token!(Some(token), $simd => $op)
                } else {
                    $crate::__dispatch_with_token!(level.as_sse2(), $simd => $op)
                }
            }
            _ => $crate::__dispatch_with_token!($simd => $op),
        }
    }};
}

/// Vectorizes `$op` for the token in `$option`, or the scalar `Fallback`
/// backend when `None` (or when no option is given).
#[macro_export]
#[doc(hidden)]
macro_rules! __dispatch_with_token {
    ($option:expr, $simd:pat => $op:expr) => {{
        match $option {
            Some(token) => $crate::fearless_simd::Simd::vectorize(
                token,
                #[inline(always)]
                || {
                    let $simd = token;
                    $op
                },
            ),
            None => $crate::__dispatch_with_token!($simd => $op),
        }
    }};
    ($simd:pat => $op:expr) => {{
        let token = $crate::fearless_simd::Fallback::new();
        $crate::fearless_simd::Simd::vectorize(
            token,
            #[inline(always)]
            || {
                let $simd = token;
                $op
            },
        )
    }};
}

/// Returns the index of the first byte outside printable ASCII
/// (`0x20..=0x7e`), or `bytes.len()` if every byte is printable.
#[inline(always)]
#[must_use]
pub fn first_non_printable_ascii<S: Simd>(simd: S, bytes: &[u8]) -> usize {
    first_matching(simd, bytes, ScanKind::NonPrintable)
}

/// Whether no byte in `bytes` matches `kind` ([`ScanKind::NonAscii`] or
/// [`ScanKind::NonPrintable`]).
///
/// ORs the [`classify_scan`] masks across `N`-byte chunks and 16-byte tail
/// vectors, then runs a single `any_true` at the end. `N` is the unroll width
/// (`32`, `64`, or `128`).
#[inline(always)]
#[must_use]
fn all_clear<const N: usize, S: Simd>(simd: S, bytes: &[u8], kind: ScanKind) -> bool {
    const {
        assert!(matches!(N, 32 | 64 | 128), "chunk size must be 32, 64, or 128");
    }
    let fold_16 = |slice: &[u8]| {
        slice
            .as_chunks::<16>()
            .0
            .iter()
            .map(|&sub| classify_scan(simd, u8x16::load_array(simd, sub), kind))
            .reduce(|a, b| a | b)
    };
    let (chunks, remainder) = bytes.as_chunks::<N>();
    let mut acc = simd.splat_mask8x16(false);
    for chunk in chunks {
        if let Some(m) = fold_16(chunk) {
            acc |= m;
        }
    }
    if let Some(m) = fold_16(remainder) {
        acc |= m;
    }
    let tail = remainder.as_chunks::<16>().1;
    !simd.any_true_mask8x16(acc) && tail.iter().all(|&b| !kind.matches_byte(b))
}

/// Whether every byte is printable ASCII (`0x20..=0x7e`).
#[inline(always)]
#[must_use]
pub(crate) fn is_printable_ascii<const N: usize, S: Simd>(simd: S, bytes: &[u8]) -> bool {
    all_clear::<N, S>(simd, bytes, ScanKind::NonPrintable)
}

/// Whether every byte is ASCII (`b < 0x80`).
#[inline(always)]
#[must_use]
pub(crate) fn is_ascii<const N: usize, S: Simd>(simd: S, bytes: &[u8]) -> bool {
    all_clear::<N, S>(simd, bytes, ScanKind::NonAscii)
}

/// Returns the index of the first `ESC` byte (`0x1b`), or `bytes.len()` if
/// none.
#[inline(always)]
#[must_use]
pub fn first_esc<S: Simd>(simd: S, bytes: &[u8]) -> usize {
    first_matching(simd, bytes, ScanKind::Esc)
}

/// Returns the index of the first high-bit (`>= 0x80`) byte, or
/// `bytes.len()`.
#[inline(always)]
pub(crate) fn first_non_ascii<S: Simd>(simd: S, bytes: &[u8]) -> usize {
    first_matching(simd, bytes, ScanKind::NonAscii)
}

/// Returns the index of the first byte outside the printable-ASCII width fast
/// path (non-printable, or a keycap base), or `bytes.len()`.
#[inline(always)]
pub(crate) fn first_non_plain_ascii<S: Simd>(simd: S, bytes: &[u8]) -> usize {
    first_matching(simd, bytes, ScanKind::NonPlainAscii)
}

/// Returns the index of the first byte that ends an OSC payload run; see
/// [`is_osc_boundary`].
#[inline(always)]
pub(crate) fn first_osc_boundary<S: Simd>(simd: S, bytes: &[u8]) -> usize {
    first_matching(simd, bytes, ScanKind::OscBoundary)
}

/// Returns the index of the first byte that ends a DCS passthrough run; see
/// [`is_dcs_boundary`].
#[inline(always)]
pub(crate) fn first_dcs_boundary<S: Simd>(simd: S, bytes: &[u8]) -> usize {
    first_matching(simd, bytes, ScanKind::DcsBoundary)
}

/// Runs a scan kernel on the scalar `Fallback` backend, outlined so it never
/// inlines into a SIMD dispatch site.
#[cold]
#[inline(never)]
pub(crate) fn fallback_scan<S: Simd>(
    simd: S,
    bytes: &[u8],
    f: impl Fn(S, &[u8]) -> usize,
) -> usize {
    f(simd, bytes)
}

/// Returns the mask of lanes where `kind`'s scan terminator appears.
#[inline(always)]
fn classify_scan<S: Simd>(simd: S, v: u8x16<S>, kind: ScanKind) -> mask8x16<S> {
    match kind {
        ScanKind::NonPrintable => {
            // Outside `0x20..=0x7e`: one wrapping (not saturating) subtract and
            // one compare, `(b - SPACE) > DEL - SPACE - 1`.
            simd.simd_gt_u8x16(
                simd.sub_u8x16(v, simd.splat_u8x16(SPACE)),
                simd.splat_u8x16(DEL - SPACE - 1),
            )
        }
        // High bit set is non-ASCII; signed `< 0` is one compare (NEON `cmlt #0`)
        // with no mask-and or 0x80 splat.
        ScanKind::NonAscii => simd.simd_lt_i8x16(v.bitcast(), simd.splat_i8x16(0)),
        ScanKind::NonPlainAscii => {
            // Inlined (not a `classify_scan` call): self-recursion would stop the
            // inliner and regress every scan kind.
            let non_printable = simd.simd_gt_u8x16(
                simd.sub_u8x16(v, simd.splat_u8x16(SPACE)),
                simd.splat_u8x16(DEL - SPACE - 1),
            );
            // A digit is `b - b'0' < 10`.
            let digits =
                simd.simd_lt_u8x16(simd.sub_u8x16(v, simd.splat_u8x16(b'0')), simd.splat_u8x16(10));
            let punct = simd.simd_eq_u8x16(v, simd.splat_u8x16(b'#'))
                | simd.simd_eq_u8x16(v, simd.splat_u8x16(b'*'));
            (non_printable | digits) | punct
        }
        ScanKind::Esc => simd.simd_eq_u8x16(v, simd.splat_u8x16(ESC)),
        ScanKind::OscBoundary => {
            // (b & C0_C1_MASK) == 0 means C0 or C1; or b == ';'.
            simd.simd_eq_u8x16(v & simd.splat_u8x16(C0_C1_MASK), simd.splat_u8x16(0))
                | simd.simd_eq_u8x16(v, simd.splat_u8x16(SEMICOLON))
        }
        ScanKind::DcsBoundary => {
            // b >= DEL (0x7f..=0xff), CAN (0x18), or SUB/ESC (0x1a..=0x1b,
            // `(b & 0xfe) == 0x1a`).
            simd.simd_ge_u8x16(v, simd.splat_u8x16(DEL))
                | simd.simd_eq_u8x16(v, simd.splat_u8x16(CAN))
                | simd.simd_eq_u8x16(v & simd.splat_u8x16(0xfe), simd.splat_u8x16(SUB))
        }
    }
}

/// Returns the index of the first byte matching `kind`, or `bytes.len()` if
/// none. Scans 64-byte chunks for the DCS passthrough (Sixel raster is long),
/// 32-byte for the printable and OSC runs, and 16-byte for the short
/// non-ASCII/ESC runs.
#[inline(always)]
fn first_matching<S: Simd>(simd: S, bytes: &[u8], kind: ScanKind) -> usize {
    match kind {
        ScanKind::NonAscii | ScanKind::Esc => first_matching_16(simd, bytes, kind),
        ScanKind::NonPrintable | ScanKind::NonPlainAscii | ScanKind::OscBoundary => {
            first_matching_32(simd, bytes, kind)
        }
        ScanKind::DcsBoundary => first_matching_64(simd, bytes, kind),
    }
}

/// 16-byte chunks, one vector per iteration. Also the tail for the wider scans.
#[inline(always)]
fn first_matching_16<S: Simd>(simd: S, bytes: &[u8], kind: ScanKind) -> usize {
    let (chunks, remainder) = bytes.as_chunks::<16>();
    for (i, &chunk) in chunks.iter().enumerate() {
        let m = classify_scan(simd, u8x16::load_array(simd, chunk), kind);
        if simd.any_true_mask8x16(m) {
            return i * 16 + first_set(m);
        }
    }
    remainder
        .iter()
        .position(|&b| kind.matches_byte(b))
        .map_or(bytes.len(), |j| chunks.len() * 16 + j)
}

/// 32-byte chunks, two vectors per iteration.
#[inline(always)]
fn first_matching_32<S: Simd>(simd: S, bytes: &[u8], kind: ScanKind) -> usize {
    let (chunks, remainder) = bytes.as_chunks::<32>();
    for (i, chunk) in chunks.iter().enumerate() {
        let subs = chunk.as_chunks::<16>().0;
        let m0 = classify_scan(simd, u8x16::load_array(simd, subs[0]), kind);
        let m1 = classify_scan(simd, u8x16::load_array(simd, subs[1]), kind);
        if simd.any_true_mask8x16(m0 | m1) {
            if simd.any_true_mask8x16(m0) {
                return i * 32 + first_set(m0);
            }
            return i * 32 + 16 + first_set(m1);
        }
    }
    chunks.len() * 32 + first_matching_16(simd, remainder, kind)
}

/// 64-byte chunks, four vectors per iteration. The DCS passthrough (Sixel
/// raster) is long enough to pay for the wide scan.
#[inline(always)]
fn first_matching_64<S: Simd>(simd: S, bytes: &[u8], kind: ScanKind) -> usize {
    let (chunks, remainder) = bytes.as_chunks::<64>();
    for (i, chunk) in chunks.iter().enumerate() {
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
                    return i * 64 + first_set(m0);
                }
                return i * 64 + 16 + first_set(m1);
            }
            if simd.any_true_mask8x16(m2) {
                return i * 64 + 32 + first_set(m2);
            }
            return i * 64 + 48 + first_set(m3);
        }
    }
    chunks.len() * 64 + first_matching_32(simd, remainder, kind)
}

/// Returns the index of the first non-zero lane in a 16-lane mask (`0`/`-1`).
/// Scalar early-return; `to_bitmask`/`from_le_bytes` + `trailing_zeros`
/// measured slower here.
#[inline(always)]
fn first_set<S: Simd>(mask: mask8x16<S>) -> usize {
    <[i8; 16]>::from(mask).iter().position(|&m| m != 0).unwrap_or(16)
}

/// Batch-decodes consecutive runs of eight 2-byte UTF-8 code points (16 bytes
/// per run) into `out`, returning `(code_points_written, bytes_consumed)`.
///
/// Stops cleanly as soon as any of the eight lead bytes is outside `0xc2..=0xdf`,
/// any code point is a C1 control (dispatched through `execute`, not
/// `print_codepoints`), fewer than 16 input bytes remain, or fewer than 8
/// output slots remain in `out`.
#[inline(always)]
#[must_use]
pub fn decode_2byte_run<S: Simd>(simd: S, bytes: &[u8], out: &mut [u32]) -> (usize, usize) {
    let mut written = 0;
    let mut pos = 0;

    // Hoist the splats and shuffles so LLVM keeps them in vector registers;
    // 2-byte runs are long enough that per-iteration re-splatting matters.
    let lead_sh = u8x16::load_array(simd, LEAD_IDX_16);
    let tail_sh = u8x16::load_array(simd, TAIL_IDX_16);
    let lead_lo = simd.splat_u8x16(0xc2);
    let lead_span = simd.splat_u8x16(0xdf - 0xc2);
    let lead_mask = simd.splat_u8x16(LEAD2_PAYLOAD as u8);
    let tail_mask = simd.splat_u8x16(CONT_PAYLOAD as u8);
    let c1_end = simd.splat_u16x8(0x9f);

    while let Some(dst) = out.get_mut(written..).and_then(|s| s.first_chunk_mut::<8>())
        && let Some(&chunk) = bytes.get(pos..).and_then(|rem| rem.first_chunk::<16>())
    {
        let v = u8x16::load_array(simd, chunk);
        let leads = simd.swizzle_dyn_u8x16(v, lead_sh);
        // Every lead must be `0xc2..=0xdf`: one wrapping subtract + compare.
        if simd.any_true_mask8x16(simd.simd_gt_u8x16(simd.sub_u8x16(leads, lead_lo), lead_span)) {
            break;
        }
        let tails = simd.swizzle_dyn_u8x16(v, tail_sh);
        let (lead, _) = (leads & lead_mask).widen();
        let (tail, _) = (tails & tail_mask).widen();
        let cps = simd.shl_u16x8(lead, 6) | tail;
        // C1 controls dispatch through `execute`, not `print_codepoints`; leave
        // them for the scalar fallback.
        if simd.any_true_mask16x8(simd.simd_le_u16x8(cps, c1_end)) {
            break;
        }
        let (lo, hi) = cps.widen();
        let dchunks = dst.as_chunks_mut::<4>().0;
        dchunks[0] = lo.into();
        dchunks[1] = hi.into();
        written += 8;
        pos += 16;
    }

    (written, pos)
}

/// Batch-decodes consecutive runs of four 3-byte UTF-8 code points (12 bytes
/// per run) into `out`, returning `(code_points_written, bytes_consumed)`.
///
/// Stops cleanly as soon as any of the four lead bytes is outside `0xe0..=0xef`,
/// fewer than 16 input bytes remain (needed for the 16-byte SIMD load), or
/// fewer than 4 output slots remain in `out`.
#[inline(always)]
#[must_use]
pub fn decode_3byte_run<S: Simd>(simd: S, bytes: &[u8], out: &mut [u32]) -> (usize, usize) {
    let mut written = 0;
    let mut pos = 0;

    // Hoist the splats so LLVM keeps them in vector registers; the parser's
    // CJK runs are long enough that per-iteration re-splatting matters here.
    let sh = u8x16::load_array(simd, SHUF_3BYTE);
    let lead_hi = simd.splat_u32x4(0x00f0_0000);
    let lead_e = simd.splat_u32x4(0x00e0_0000);
    let low = simd.splat_u32x4(PAYLOAD_MASK);
    let mid = simd.splat_u32x4(0x3f00);
    let high = simd.splat_u32x4(0x0f0000);

    while let Some(dst) = out.get_mut(written..).and_then(|s| s.first_chunk_mut::<4>())
        && let Some(&chunk) = bytes.get(pos..).and_then(|rem| rem.first_chunk::<16>())
    {
        let v = u8x16::load_array(simd, chunk);
        let perm = simd.swizzle_dyn_u8x16(v, sh).bitcast();
        // `SHUF_3BYTE` puts each lead at byte 2; its top nibble must be `0xe`.
        if simd.any_true_mask32x4(simd.simd_ne_u32x4(perm & lead_hi, lead_e)) {
            break;
        }
        *dst = finish_3byte(simd, perm, low, mid, high);
        written += 4;
        pos += 12;
    }

    (written, pos)
}

/// Decodes four consecutive 3-byte code points from 16 bytes (the last 4 are
/// ignored). The simdutf `0x924` fast path used by the block kernel.
#[cfg(feature = "transcode")]
#[inline(always)]
pub(crate) fn decode_3byte<S: Simd>(simd: S, bytes: [u8; 16]) -> [u32; 4] {
    let v = u8x16::load_array(simd, bytes);
    let sh = u8x16::load_array(simd, SHUF_3BYTE);
    let perm = simd.swizzle_dyn_u8x16(v, sh);
    finish_u32x4_3byte(simd, perm.bitcast())
}

/// Mask + shift + or a shuffled `u32x4` into four code points, using the
/// caller's hoisted masks.
#[inline(always)]
fn finish_3byte<S: Simd>(
    simd: S,
    p: u32x4<S>,
    low: u32x4<S>,
    mid: u32x4<S>,
    high: u32x4<S>,
) -> [u32; 4] {
    let lo = p & low;
    let m = simd.shr_u32x4(p & mid, 2);
    let h = simd.shr_u32x4(p & high, 4);
    ((lo | m) | h).into()
}

/// Mask + shift + or a shuffled `u32x4` (the 3-byte `0x924` layout) into four
/// code points, with fresh mask splats. Used by the `transcode` block kernel
/// and `decode_3byte`.
#[cfg(feature = "transcode")]
#[inline(always)]
pub(super) fn finish_u32x4_3byte<S: Simd>(simd: S, p: u32x4<S>) -> [u32; 4] {
    finish_3byte(
        simd,
        p,
        simd.splat_u32x4(PAYLOAD_MASK),
        simd.splat_u32x4(0x3f00),
        simd.splat_u32x4(0x0f0000),
    )
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    #[test]
    fn decode_3byte_run_decodes_four_cjk() {
        // 中 (U+4E2D) 文 (U+6587) 泳 (U+6CF3) 咏 (U+548F)
        let bytes =
            [0xe4, 0xb8, 0xad, 0xe6, 0x96, 0x87, 0xe6, 0xb3, 0xb3, 0xe5, 0x92, 0x8f, 0, 0, 0, 0];
        let mut out = [0_u32; 4];
        let (written, consumed) = dispatch!(fearless_simd::Level::baseline(), simd => decode_3byte_run(simd, &bytes, &mut out));
        assert_eq!(written, 4);
        assert_eq!(consumed, 12);
        assert_eq!(out, [0x4e2d, 0x6587, 0x6cf3, 0x548f]);
    }

    /// A `Fallback` level must decode identically to the SIMD path.
    #[test]
    fn fallback_dispatch_decodes_the_same_cjk() {
        let bytes =
            [0xe4, 0xb8, 0xad, 0xe6, 0x96, 0x87, 0xe6, 0xb3, 0xb3, 0xe5, 0x92, 0x8f, 0, 0, 0, 0];
        let mut out = [0_u32; 4];
        let (written, consumed) = dispatch!(
            fearless_simd::Level::fallback(),
            simd => decode_3byte_run(simd, &bytes, &mut out)
        );
        assert_eq!(written, 4);
        assert_eq!(consumed, 12);
        assert_eq!(out, [0x4e2d, 0x6587, 0x6cf3, 0x548f]);
    }

    /// The 3-byte UTF-8 encoding of a code point (U+0800..=U+FFFF).
    fn encode3(cp: u32) -> [u8; 3] {
        [
            0xe0 | ((cp >> 12) & 0x0f) as u8,
            0x80 | ((cp >> 6) & 0x3f) as u8,
            0x80 | (cp & 0x3f) as u8,
        ]
    }

    /// Every lead byte `0xe0..=0xef` decodes, and the run honors the 16-byte
    /// lookahead and 4-slot output alignment.
    #[test]
    fn decode_3byte_run_covers_all_leads_and_lookahead() {
        // One code point per lead block; the surrogate block `0xed` decodes as
        // its raw value, since `decode_3byte_run` only extracts bits.
        let cps: Vec<u32> = (0xe0..=0xef_u32).map(|lead| (lead - 0xe0) * 0x1000 + 0x0800).collect();
        let mut bytes = Vec::new();
        for &cp in &cps {
            bytes.extend_from_slice(&encode3(cp));
        }
        crate::for_each_level(|label, level| {
            // 48 bytes: the run consumes 12 * ((48 - 4) / 12) = 36 bytes, i.e.
            // 12 code points, leaving the last 12-byte group as the lookahead.
            let mut out = alloc::vec![0_u32; 16];
            let (written, consumed) =
                crate::dispatch!(level, simd => decode_3byte_run(simd, &bytes, &mut out));
            assert_eq!((written, consumed), (12, 36), "{label}: lookahead");
            assert_eq!(&out[..written], &cps[..written], "{label}: lead coverage");

            // Four output slots stop the run after exactly one group.
            let mut small = [0_u32; 4];
            let (w, c) =
                crate::dispatch!(level, simd => decode_3byte_run(simd, &bytes, &mut small));
            assert_eq!((w, c), (4, 12), "{label}: output alignment");
            assert_eq!(&small[..], &cps[..4], "{label}: first group");
        });
    }

    /// A 1-, 2-, or 4-byte lead in any of the four lead positions stops the
    /// run before that group.
    #[test]
    fn decode_3byte_run_stops_at_non_3byte_leads() {
        let base = [encode3(0x0800), encode3(0x0801), encode3(0x0802), encode3(0x0803)].concat();
        let non_3byte: [u8; 3] = [b'a', 0xc3, 0xf0];
        crate::for_each_level(|label, level| {
            for &lead in &non_3byte {
                for &lane in &[0, 3, 6, 9] {
                    let mut input = base.clone();
                    input[lane] = lead;
                    input.extend_from_slice(&[b'a'; 4]); // 16-byte load window
                    let mut out = [0_u32; 4];
                    let (written, consumed) =
                        crate::dispatch!(level, simd => decode_3byte_run(simd, &input, &mut out));
                    assert_eq!((written, consumed), (0, 0), "{label}: {lead:#x} at lane {lane}");
                }
            }
        });
    }

    /// `first_non_plain_ascii` stops at every control, DEL, non-ASCII, and
    /// keycap base (`0-9`, `#`, `*`) across all SIMD levels and offsets.
    #[test]
    fn non_plain_ascii_stops_at_keycap_bases_and_controls() {
        let stop_bytes: Vec<u8> =
            (0x00..=0x1f).chain(0x7f..=0xff).chain(b'0'..=b'9').chain(*b"#*").collect();

        // Safe plain ASCII bytes (printable excluding `0-9`, `#`, `*`).
        let plain_bytes: Vec<u8> =
            (0x20..=0x7e).filter(|&b| !matches!(b, b'0'..=b'9' | b'#' | b'*')).collect();

        crate::for_each_level(|label, level| {
            // Clean buffers across lengths `0..=68` scan to the end.
            for len in 0..=68 {
                let buf: Vec<u8> = (0..len).map(|i| plain_bytes[i % plain_bytes.len()]).collect();
                assert_eq!(
                    crate::dispatch!(level, simd => first_non_plain_ascii(simd, &buf)),
                    len,
                    "{label}: false positive on plain ASCII len={len}"
                );
            }

            // Every stop byte at every offset `0..=67`, straddling the 16-byte
            // and 32-byte chunk boundaries.
            for &stop in &stop_bytes {
                for offset in 0..=67 {
                    let len = offset + 5;
                    let mut buf = alloc::vec![b'a'; len];
                    buf[offset] = stop;
                    assert_eq!(
                        crate::dispatch!(level, simd => first_non_plain_ascii(simd, &buf)),
                        offset,
                        "{label}: stop={stop:#x} at offset={offset}"
                    );
                }
            }
        });
    }

    /// `decode_2byte_run` batches eight 2-byte code points per 16-byte load.
    #[test]
    fn decode_2byte_run_batches_two_byte_text() {
        // Cyrillic "ПриветПривет": 12 code points, 24 bytes.
        let text = "ПриветПривет";
        let cps: Vec<u32> = text.chars().map(|c| c as u32).collect();
        crate::for_each_level(|label, level| {
            let mut out = [0_u32; 16];
            let (written, consumed) =
                crate::dispatch!(level, simd => decode_2byte_run(simd, text.as_bytes(), &mut out));
            assert_eq!((written, consumed), (8, 16), "{label}: one 16-byte batch");
            assert_eq!(&out[..8], &cps[..8], "{label}: cyrillic decoded");
        });
    }

    /// A 1-, 3-, or 4-byte lead in any of the eight lead positions stops the
    /// run before that group.
    #[test]
    fn decode_2byte_run_stops_at_non_2byte_leads() {
        let base: Vec<u8> = "ПриветПривет".as_bytes().to_vec();
        let non_2byte: [u8; 3] = [b'a', 0xe4, 0xf0];
        crate::for_each_level(|label, level| {
            for &lead in &non_2byte {
                for &lane in &[0, 2, 4, 6, 8, 10, 12, 14] {
                    let mut input = base.clone();
                    input[lane] = lead;
                    let mut out = [0_u32; 8];
                    let (written, consumed) =
                        crate::dispatch!(level, simd => decode_2byte_run(simd, &input, &mut out));
                    assert_eq!((written, consumed), (0, 0), "{label}: {lead:#x} at lane {lane}");
                }
            }
        });
    }

    /// A C1 control (`U+0080..=U+009F`) in a batch is not batched: it must
    /// dispatch through `execute`, not `print_codepoints`.
    #[test]
    fn decode_2byte_run_stops_at_c1_controls() {
        // U+0085 (NEL) is a C1 control, encoded as `0xc2 0x85`.
        let mut input: Vec<u8> = "ПриветПривет".as_bytes().to_vec();
        input[0] = 0xc2;
        input[1] = 0x85;
        crate::for_each_level(|label, level| {
            let mut out = [0_u32; 8];
            let (written, consumed) =
                crate::dispatch!(level, simd => decode_2byte_run(simd, &input, &mut out));
            assert_eq!((written, consumed), (0, 0), "{label}: C1 not batched");
        });
    }
}
