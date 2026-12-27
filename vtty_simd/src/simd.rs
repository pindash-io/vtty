// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! SIMD-accelerated byte scans for the hot paths.

use fearless_simd::Simd;
use fearless_simd::prelude::*;
#[cfg(feature = "transcode")]
use fearless_simd::{u8x16, u32x4};

use crate::byte::{
    is_dcs_boundary, is_esc, is_non_ascii, is_non_plain_ascii, is_non_printable, is_osc_boundary,
};
#[cfg(feature = "transcode")]
use crate::constants::simd::SHUF_3BYTE;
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
                // Avx2 (256-bit lanes) beats Sse4_2 for the byte scans; the
                // kernels use the native width, so Avx-512 also routes here.
                // Sse4_2 (pshufb) is the fallback below Avx2, Sse2 the baseline.
                if let Some(token) = level.as_avx2() {
                    $crate::__dispatch_with_token!(Some(token), $simd => $op)
                } else if let Some(token) = level.as_sse4_2() {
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
/// ORs the [`classify_scan`] masks across native-width vectors, then runs a
/// single `any_true` at the end.
#[inline(always)]
#[must_use]
fn all_clear<S: Simd>(simd: S, bytes: &[u8], kind: ScanKind) -> bool {
    let lane = S::u8s::LEN;
    let mut acc = S::mask8s::splat(simd, false);
    let mut i = 0;
    while i + lane <= bytes.len() {
        acc |= classify_scan(simd, S::u8s::from_slice(simd, &bytes[i..i + lane]), kind);
        i += lane;
    }
    !acc.any_true() && bytes[i..].iter().all(|&b| !kind.matches_byte(b))
}

/// Whether every byte is printable ASCII (`0x20..=0x7e`).
#[inline(always)]
#[must_use]
pub(crate) fn is_printable_ascii<S: Simd>(simd: S, bytes: &[u8]) -> bool {
    all_clear(simd, bytes, ScanKind::NonPrintable)
}

/// Whether every byte is ASCII (`b < 0x80`).
#[inline(always)]
#[must_use]
pub(crate) fn is_ascii<S: Simd>(simd: S, bytes: &[u8]) -> bool {
    all_clear(simd, bytes, ScanKind::NonAscii)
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
fn classify_scan<S: Simd>(simd: S, v: S::u8s, kind: ScanKind) -> S::mask8s {
    match kind {
        ScanKind::NonPrintable => {
            // Outside `0x20..=0x7e`: one wrapping (not saturating) subtract and
            // one compare, `(b - SPACE) > DEL - SPACE - 1`.
            (v - S::u8s::splat(simd, SPACE)).simd_gt(S::u8s::splat(simd, DEL - SPACE - 1))
        }
        // High bit set is non-ASCII; signed `< 0` is one compare (NEON `cmlt #0`)
        // with no mask-and or 0x80 splat.
        ScanKind::NonAscii => v.bitcast::<S::i8s>().simd_lt(S::i8s::splat(simd, 0)),
        ScanKind::NonPlainAscii => {
            // Inlined (not a `classify_scan` call): self-recursion would stop the
            // inliner and regress every scan kind.
            let non_printable =
                (v - S::u8s::splat(simd, SPACE)).simd_gt(S::u8s::splat(simd, DEL - SPACE - 1));
            // A digit is `b - b'0' < 10`.
            let digits = (v - S::u8s::splat(simd, b'0')).simd_lt(S::u8s::splat(simd, 10));
            let punct = v.simd_eq(S::u8s::splat(simd, b'#')) | v.simd_eq(S::u8s::splat(simd, b'*'));
            (non_printable | digits) | punct
        }
        ScanKind::Esc => v.simd_eq(S::u8s::splat(simd, ESC)),
        ScanKind::OscBoundary => {
            // (b & C0_C1_MASK) == 0 means C0 or C1; or b == ';'.
            (v & S::u8s::splat(simd, C0_C1_MASK)).simd_eq(S::u8s::splat(simd, 0))
                | v.simd_eq(S::u8s::splat(simd, SEMICOLON))
        }
        ScanKind::DcsBoundary => {
            // b >= DEL (0x7f..=0xff), CAN (0x18), or SUB/ESC (0x1a..=0x1b,
            // `(b & 0xfe) == 0x1a`).
            v.simd_ge(S::u8s::splat(simd, DEL))
                | v.simd_eq(S::u8s::splat(simd, CAN))
                | (v & S::u8s::splat(simd, 0xfe)).simd_eq(S::u8s::splat(simd, SUB))
        }
    }
}

/// Returns the index of the first byte matching `kind`, or `bytes.len()` if
/// none. `UNROLL` native-width vectors are scanned per iteration; the wider
/// runs (printable, OSC, DCS) pay for the higher unroll.
#[inline(always)]
fn first_matching<S: Simd>(simd: S, bytes: &[u8], kind: ScanKind) -> usize {
    match kind {
        ScanKind::NonAscii | ScanKind::Esc => first_matching_n::<1, S>(simd, bytes, kind),
        ScanKind::NonPrintable | ScanKind::NonPlainAscii | ScanKind::OscBoundary => {
            first_matching_n::<2, S>(simd, bytes, kind)
        }
        ScanKind::DcsBoundary => first_matching_n::<4, S>(simd, bytes, kind),
    }
}

/// Scans `UNROLL` native-width vectors (one `S::u8s` each) per iteration.
#[inline(always)]
fn first_matching_n<const UNROLL: usize, S: Simd>(simd: S, bytes: &[u8], kind: ScanKind) -> usize {
    let lane = S::u8s::LEN;
    let stride = lane * UNROLL;
    let mut i = 0;
    while i + stride <= bytes.len() {
        for j in 0..UNROLL {
            let base = i + j * lane;
            let v = S::u8s::from_slice(simd, &bytes[base..base + lane]);
            let m = classify_scan(simd, v, kind);
            if m.any_true() {
                return base + first_set::<S>(m);
            }
        }
        i += stride;
    }
    bytes[i..].iter().position(|&b| kind.matches_byte(b)).map_or(bytes.len(), |j| i + j)
}

/// Returns the index of the first set lane in a native-width mask.
#[inline(always)]
fn first_set<S: Simd>(mask: S::mask8s) -> usize {
    (0..S::mask8s::LEN).find(|&i| mask.test(i)).unwrap_or(S::mask8s::LEN)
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
    let lane = S::u8s::LEN;
    let half = lane / 2;
    let lead_sh = S::u8s::from_fn(simd, |i| (i % half * 2) as u8);
    let tail_sh = S::u8s::from_fn(simd, |i| (i % half * 2 + 1) as u8);
    let lead_lo = S::u8s::splat(simd, 0xc2);
    let lead_span = S::u8s::splat(simd, 0xdf - 0xc2);
    let lead_mask = S::u8s::splat(simd, LEAD2_PAYLOAD as u8);
    let tail_mask = S::u8s::splat(simd, CONT_PAYLOAD as u8);
    let c1_end = S::u16s::splat(simd, 0x9f);

    while pos + lane <= bytes.len() && written + half <= out.len() {
        let chunk = &bytes[pos..pos + lane];
        let v = S::u8s::from_slice(simd, chunk);
        let leads = v.swizzle_dyn(lead_sh);
        // Every lead must be `0xc2..=0xdf`: one wrapping subtract + compare.
        if (leads - lead_lo).simd_gt(lead_span).any_true() {
            break;
        }
        let tails = v.swizzle_dyn(tail_sh);
        let (lead, _) = (leads & lead_mask).widen();
        let (tail, _) = (tails & tail_mask).widen();
        let cps = (lead << 6) | tail;
        // C1 controls dispatch through `execute`, not `print_codepoints`; leave
        // them for the scalar fallback.
        if cps.simd_le(c1_end).any_true() {
            break;
        }
        let (lo, hi) = cps.widen();
        let dst = &mut out[written..written + half];
        dst[..half / 2].copy_from_slice(lo.as_slice());
        dst[half / 2..].copy_from_slice(hi.as_slice());
        written += half;
        pos += lane;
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
    let lane = S::u8s::LEN;
    let quarter = lane / 4;
    let sh = S::u8s::from_fn(simd, |i| {
        (match i % 4 {
            0 => (i / 4) * 3 + 2,
            1 => (i / 4) * 3 + 1,
            2 => (i / 4) * 3,
            _ => 0,
        }) as u8
    });
    let lead_hi = S::u32s::splat(simd, 0x00f0_0000);
    let lead_e = S::u32s::splat(simd, 0x00e0_0000);
    let low = S::u32s::splat(simd, PAYLOAD_MASK);
    let mid = S::u32s::splat(simd, 0x3f00);
    let high = S::u32s::splat(simd, 0x0f0000);

    while pos + lane <= bytes.len() && written + quarter <= out.len() {
        let chunk = &bytes[pos..pos + lane];
        let v = S::u8s::from_slice(simd, chunk);
        let perm = v.swizzle_dyn(sh).bitcast::<S::u32s>();
        // `SHUF_3BYTE` puts each lead at byte 2; its top nibble must be `0xe`.
        if (perm & lead_hi).simd_ne(lead_e).any_true() {
            break;
        }
        let lo = perm & low;
        let m = (perm & mid) >> 2;
        let h = (perm & high) >> 4;
        let cps = (lo | m) | h;
        out[written..written + quarter].copy_from_slice(cps.as_slice());
        written += quarter;
        pos += 3 * quarter;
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
#[cfg(feature = "transcode")]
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
