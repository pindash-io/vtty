// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! SIMD-accelerated first-stop scans for the width fast paths.

use fearless_simd::{Level, Simd, mask8x16, prelude::*, u8x16};

/// Dispatches a kernel to the architecture baseline.
///
/// On x86 these kernels use `u8x16` only, so one SSE2 copy covers every
/// level; other targets use `fearless_simd::dispatch!`.
macro_rules! dispatch {
    ($level:expr, $simd:pat => $op:expr) => {{
        cfg_select! {
            any(target_arch = "x86", target_arch = "x86_64") => {
                let level = $level;
                let token = match level.as_sse2() {
                    Some(token) => token,
                    None => unreachable!("`Level::baseline` returns an SSE2 level on x86"),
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

#[inline(always)]
pub(crate) fn first_non_ascii(bytes: &[u8]) -> usize {
    let level = Level::baseline();
    dispatch!(level, simd => scan(simd, bytes))
}

#[inline(always)]
pub(crate) fn first_non_printable_ascii(bytes: &[u8]) -> usize {
    let level = Level::baseline();
    dispatch!(level, simd => scan_printable(simd, bytes))
}

/// Shared SIMD scan.
///
/// 16-byte chunks via `stop_mask`, then a scalar `is_stop` tail. Returns the
/// first stop index, or `bytes.len()`.
#[inline(always)]
fn scan_first<S: Simd>(
    simd: S,
    bytes: &[u8],
    stop_mask: impl Fn(S, u8x16<S>) -> mask8x16<S>,
    is_stop: impl Fn(&u8) -> bool,
) -> usize {
    let (chunks, tail) = bytes.as_chunks::<16>();
    for (i, chunk) in chunks.iter().enumerate() {
        let v = u8x16::load_array_ref(simd, chunk);
        let m = stop_mask(simd, v);
        if simd.any_true_mask8x16(m) {
            return i * 16 + first_set(m);
        }
    }
    // Scalar tail (< 16 bytes).
    let off = bytes.len() - tail.len();
    tail.iter()
        .position(is_stop)
        .map_or(bytes.len(), |p| off + p)
}

/// Index of the first non-zero lane in a 16-lane mask (`0`/`-1`). Scalar
/// early-return — `to_bitmask`/`trailing_zeros` measured slower on aarch64.
#[inline(always)]
fn first_set<S: Simd>(mask: mask8x16<S>) -> usize {
    <[i8; 16]>::from(mask)
        .iter()
        .position(|&m| m != 0)
        .unwrap_or(16)
}

/// Non-ASCII ⇔ b >= 0x80 (the high bit is set, i.e. negative as `i8`).
#[inline(always)]
fn scan<S: Simd>(simd: S, bytes: &[u8]) -> usize {
    let zero = simd.splat_i8x16(0);
    scan_first(
        simd,
        bytes,
        |simd, v| simd.simd_lt_i8x16(v.bitcast(), zero),
        |&b| b >= 0x80,
    )
}

/// Non-printable ASCII ⇔ b < 0x20 || b >= 0x7f ⇔ (b - 0x20) > 0x5e.
#[inline(always)]
fn scan_printable<S: Simd>(simd: S, bytes: &[u8]) -> usize {
    let space = simd.splat_u8x16(0x20);
    let span = simd.splat_u8x16(0x7e - 0x20);
    scan_first(
        simd,
        bytes,
        |simd, v| simd.simd_gt_u8x16(v - space, span),
        |b| !(0x20..=0x7e).contains(b),
    )
}
