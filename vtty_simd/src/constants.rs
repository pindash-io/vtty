// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Shared constants: byte classes, SWAR splats, and SIMD shuffle patterns.

/// `CAN`: cancels the sequence in progress.
pub const CAN: u8 = 0x18;

/// `SUB`: cancels the sequence in progress.
pub const SUB: u8 = 0x1a;

/// `ESC`: introduces a sequence, and terminates a string in 8-bit mode.
pub const ESC: u8 = 0x1b;

/// The lowest printable ASCII byte.
pub const SPACE: u8 = 0x20;

/// The OSC parameter separator.
pub const SEMICOLON: u8 = b';';

/// Bits 5 and 6.
///
/// Clear exactly on C0 (`0x00..=0x1f`) and C1 (`0x80..=0x9f`), so one mask
/// tests both ranges.
pub const C0_C1_MASK: u8 = 0x60;

/// `DEL`: a C0 control, never printable and never part of a string payload.
pub const DEL: u8 = 0x7f;

/// Byte `0x01` in every lane of a 64-bit word.
pub(crate) const SPLAT_01: u64 = 0x0101_0101_0101_0101;

/// Byte `0x20` (space) in every lane of a 64-bit word.
pub(crate) const SPLAT_SPACE: u64 = 0x2020_2020_2020_2020;

/// Byte `0x60` in every lane of a 64-bit word.
pub(crate) const SPLAT_C0_C1: u64 = 0x6060_6060_6060_6060;

/// Byte `0x80` in every lane of a 64-bit word.
pub(crate) const SPLAT_80: u64 = 0x8080_8080_8080_8080;

/// A continuation byte's six payload bits.
pub(crate) const CONT_PAYLOAD: u32 = 0x3f;

/// One UTF-8 byte's seven payload bits: the ASCII range, or a continuation
/// byte's low six bits (bit 6 is always clear on a continuation).
pub(crate) const PAYLOAD_MASK: u32 = 0x7f;

/// A 2-byte lead's five payload bits.
pub(crate) const LEAD2_PAYLOAD: u32 = 0x1f;

/// A 3-byte lead's four payload bits.
pub(crate) const LEAD3_PAYLOAD: u32 = 0x0f;

/// A 4-byte lead's three payload bits.
pub(crate) const LEAD4_PAYLOAD: u32 = 0x07;

#[cfg(feature = "simd")]
pub(crate) mod simd {
    /// Minimum run length that pays for the SIMD dispatch; below it the SWAR
    /// path is faster, and ANSI-dense input produces runs this short.
    pub(crate) const SIMD_MIN_RUN: usize = 16;

    /// Packs four consecutive 3-byte code points into four little-endian `u32`
    /// lanes: lane `i` holds `[b2, b1, b0, 0]` of code point `i`.
    pub(crate) const SHUF_3BYTE: [u8; 16] = [2, 1, 0, 0, 5, 4, 3, 0, 8, 7, 6, 0, 11, 10, 9, 0];

    /// Even byte indices of a 16-byte span: the two-byte lead bytes, repeated
    /// in the high lanes.
    pub(crate) const LEAD_IDX_16: [u8; 16] = [0, 2, 4, 6, 8, 10, 12, 14, 0, 2, 4, 6, 8, 10, 12, 14];

    /// Odd byte indices of a 16-byte span: the two-byte tail bytes, repeated
    /// in the high lanes.
    pub(crate) const TAIL_IDX_16: [u8; 16] = [1, 3, 5, 7, 9, 11, 13, 15, 1, 3, 5, 7, 9, 11, 13, 15];
}

#[cfg(feature = "transcode")]
pub(crate) mod transcode {
    /// Even byte indices of a 32-byte span: the two-byte lead bytes.
    pub(crate) const LEAD_IDX: [u8; 16] =
        [0, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30];

    /// Odd byte indices of a 32-byte span: the two-byte tail bytes.
    pub(crate) const TAIL_IDX: [u8; 16] =
        [1, 3, 5, 7, 9, 11, 13, 15, 17, 19, 21, 23, 25, 27, 29, 31];

    /// Bytes decoded per block: the 64-byte bitmask window.
    pub(crate) const BLOCK_DECODE_LEN: usize = 64;

    /// Lookahead window required by `transcode_block`; 64 bytes for the
    /// bitmask window plus 12 bytes of tail overlap for the final 16-byte
    /// load.
    pub(crate) const BLOCK_WINDOW_LEN: usize = 76;

    /// [`BLOCK_DECODE_LEN`] plus one lookahead byte to resolve the last end
    /// bit: `block[0..65]`.
    pub(crate) const WINDOW_LEN: usize = BLOCK_DECODE_LEN + 1;

    /// Maximum code points emitted by one `transcode_block` pass: the 64-byte
    /// decode window (four 16-byte ASCII `widen` steps).
    pub(crate) const BLOCK_MAX_OUTPUT: usize = BLOCK_DECODE_LEN;

    /// Maximum bytes the block loop consumes per pass: [`BLOCK_DECODE_LEN`]
    /// (64) minus the 12-byte tail overlap, so the final 16-byte load fits in
    /// [`BLOCK_WINDOW_LEN`] (76).
    pub(crate) const BLOCK_MAX_CONSUMED: usize =
        BLOCK_DECODE_LEN - (BLOCK_WINDOW_LEN - BLOCK_DECODE_LEN);

    /// `end_mask` for a 64-byte window of thirty-two 2-byte code points.
    pub(crate) const END_MASK_2BYTE: u64 = 0xaaaa_aaaa_aaaa_aaaa;

    /// `end_mask` for a 64-byte window of sixteen 4-byte code points.
    pub(crate) const END_MASK_4BYTE: u64 = 0x8888_8888_8888_8888;
}
