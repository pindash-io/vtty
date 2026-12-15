// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Scalar UTF-8 decode helpers.

use crate::constants::{CONT_PAYLOAD, LEAD2_PAYLOAD, LEAD3_PAYLOAD, LEAD4_PAYLOAD};

/// Decodes `N` validated UTF-8 bytes (lead plus `N-1` continuations).
///
/// `N` must be 2, 3, or 4; the `match N` folds to per-length shifts at compile
/// time.
///
/// # Examples
///
/// ```
/// use vtty_simd::decode_utf8_n;
///
/// assert_eq!(decode_utf8_n(b"\xc2\xa2"), 0xa2); // U+00A2 ¢
/// ```
#[inline(always)]
#[must_use]
pub const fn decode_utf8_n<const N: usize>(b: &[u8; N]) -> u32 {
    const {
        assert!(matches!(N, 2..=4), "decode length must be 2..=4");
    }
    match N {
        2 => ((b[0] as u32 & LEAD2_PAYLOAD) << 6) | (b[1] as u32 & CONT_PAYLOAD),
        3 => {
            ((b[0] as u32 & LEAD3_PAYLOAD) << 12)
                | ((b[1] as u32 & CONT_PAYLOAD) << 6)
                | (b[2] as u32 & CONT_PAYLOAD)
        }
        _ => {
            ((b[0] as u32 & LEAD4_PAYLOAD) << 18)
                | ((b[1] as u32 & CONT_PAYLOAD) << 12)
                | ((b[2] as u32 & CONT_PAYLOAD) << 6)
                | (b[3] as u32 & CONT_PAYLOAD)
        }
    }
}
