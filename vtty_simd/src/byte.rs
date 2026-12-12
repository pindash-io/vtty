// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Byte classes shared by the SWAR scanners in [`crate::swar`] and the vector
//! ones in [`crate::simd`]. Each class is defined once here so the two paths
//! cannot drift apart.

/// `CAN`: cancels the sequence in progress.
pub const CAN: u8 = 0x18;

/// `SUB`: cancels the sequence in progress.
pub const SUB: u8 = 0x1a;

/// `ESC`: introduces a sequence, and terminates a string in 8-bit mode.
pub const ESC: u8 = 0x1b;

/// Space.
///
/// The lowest printable ASCII byte.
pub const SPACE: u8 = 0x20;

/// The OSC parameter separator.
pub const SEMICOLON: u8 = b';';

/// Bits 5 and 6.
///
/// Clear exactly on C0 (`0x00..=0x1f`) and C1 (`0x80..=0x9f`), so `b &
/// C0_C1_MASK == 0` tests both ranges at once.
pub const C0_C1_MASK: u8 = 0x60;

/// `DEL`: a C0 control, never printable and never part of a string payload.
pub const DEL: u8 = 0x7f;

/// Whether the byte is `ESC`.
#[cfg(feature = "simd")]
#[inline(always)]
#[must_use]
pub const fn is_esc(b: u8) -> bool {
    b == ESC
}

/// Anything outside printable ASCII.
///
/// A C0/C1 control, `DEL`, or a high-bit (UTF-8 lead) byte. The ground
/// state's scan terminator.
#[inline(always)]
#[must_use]
pub const fn is_non_printable(b: u8) -> bool {
    !matches!(b, SPACE..DEL)
}

/// A high-bit byte (`b >= 0x80`).
///
/// The width fast path's first-non-ASCII terminator.
#[inline(always)]
#[must_use]
pub const fn is_non_ascii(b: u8) -> bool {
    b >= 0x80
}

/// C0 (`0x00..=0x1f`) or C1 (`0x80..=0x9f`).
///
/// Exactly the bytes with bits 5 and 6 both clear, so one mask covers both
/// ranges.
#[inline(always)]
#[must_use]
pub const fn is_c0_or_c1(b: u8) -> bool {
    b & C0_C1_MASK == 0
}

/// OSC payload boundary.
///
/// A C0/C1 control (which includes `BEL` and `ESC`) or the `;` separator.
/// Every other byte is an `OSC_PUT` byte.
#[inline(always)]
#[must_use]
pub const fn is_osc_boundary(b: u8) -> bool {
    is_c0_or_c1(b) || b == SEMICOLON
}

/// DCS passthrough boundary.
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
