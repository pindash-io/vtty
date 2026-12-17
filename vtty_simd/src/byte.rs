// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Byte-class predicates shared by the SWAR scanners in [`crate::swar`] and
//! the vector ones in [`crate::simd`]; the byte constants live in
//! [`crate::constants`].

use crate::constants::{C0_C1_MASK, CAN, DEL, ESC, SEMICOLON, SPACE, SUB};

/// Whether the byte is `ESC`.
#[cfg(feature = "simd")]
#[inline(always)]
#[must_use]
pub const fn is_esc(b: u8) -> bool {
    b == ESC
}

/// Whether the byte is outside printable ASCII.
///
/// A C0/C1 control, `DEL`, or a high-bit (UTF-8 lead) byte. The ground
/// state's scan terminator.
#[inline(always)]
#[must_use]
pub const fn is_non_printable(b: u8) -> bool {
    !matches!(b, SPACE..DEL)
}

/// Whether the byte has its high bit set (`b >= 0x80`).
///
/// The width fast path's first-non-ASCII terminator.
#[inline(always)]
#[must_use]
pub const fn is_non_ascii(b: u8) -> bool {
    b >= 0x80
}

/// Whether the byte is a plain base in the printable-ASCII width fast path.
///
/// Printable ASCII minus a keycap base (`0-9`, `#`, `*`), which a following
/// VS16 may turn into a keycap emoji.
#[inline(always)]
#[must_use]
pub const fn is_plain_ascii(b: u8) -> bool {
    matches!(b, SPACE..DEL) && !matches!(b, b'0'..=b'9' | b'#' | b'*')
}

/// Whether the byte is outside the printable-ASCII width fast path.
///
/// Non-printable, or a keycap base (`0-9`, `#`, `*`).
#[inline(always)]
#[must_use]
pub const fn is_non_plain_ascii(b: u8) -> bool {
    !is_plain_ascii(b)
}

/// Whether the byte is C0 (`0x00..=0x1f`) or C1 (`0x80..=0x9f`).
///
/// Exactly the bytes with bits 5 and 6 both clear, so one mask covers both
/// ranges.
#[inline(always)]
#[must_use]
pub const fn is_c0_or_c1(b: u8) -> bool {
    b & C0_C1_MASK == 0
}

/// Whether the byte ends an OSC payload run.
///
/// A C0/C1 control (which includes `BEL` and `ESC`) or the `;` separator.
/// Every other byte is an `OSC_PUT` byte.
#[inline(always)]
#[must_use]
pub const fn is_osc_boundary(b: u8) -> bool {
    is_c0_or_c1(b) || b == SEMICOLON
}

/// Whether the byte ends a DCS passthrough run.
///
/// `DEL` and above (DEL plus every high-bit byte), or `CAN`/`SUB`/`ESC`. The
/// put class is `0x00..=0x17 | 0x19 | 0x1c..=0x7e`.
#[inline(always)]
#[must_use]
pub const fn is_dcs_boundary(b: u8) -> bool {
    b >= DEL || matches!(b, CAN | SUB | ESC)
}

/// The 0/1-byte fast path: `Some(index)` when the first or second byte stops
/// the scan, `None` otherwise. ANSI-dense input leaves runs this short, where
/// a SWAR/SIMD probe is overkill.
#[inline(always)]
pub(crate) fn first_stop_01(bytes: &[u8], is_stop: impl Fn(u8) -> bool) -> Option<usize> {
    match bytes {
        [b0, ..] if is_stop(*b0) => Some(0),
        [_, b1, ..] if is_stop(*b1) => Some(1),
        _ => None,
    }
}
