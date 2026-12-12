// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Parser accumulator state, holding CSI/DCS params, intermediates, and OSC
//! payloads.

use smallvec::SmallVec;

use crate::limits::{MAX_INTERMEDIATES, MAX_OSC_PARAMS, MAX_PARAM_COUNT};
use crate::utf8::utf8_lead_back;

/// CSI/DCS parameter accumulator.
///
/// The current digit run, the collected params and the colon-separator bits.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Params {
    /// Current parameter being accumulated.
    ///
    /// DEC's 16-bit range plus the `-1` empty-param sentinel.
    pub(super) param: i32,
    /// True while the current parameter has no digits. A colon-empty param is `-1`,
    /// keeping SGR colon forms distinct from a literal `0`.
    pub(super) empty: bool,
    /// Collected parameters, capped at [`MAX_PARAM_COUNT`]. A fixed array plus
    /// a separate length makes clearing O(1).
    pub(super) values: [i32; MAX_PARAM_COUNT],
    pub(super) len: usize,
    /// Colon separators.
    ///
    /// Bit `i` is set when parameter `i` was followed by `:` (rather than
    /// `;`). Only the first 16 params are tracked.
    pub(super) sep: u16,
}

impl Params {
    /// An empty parameter accumulator.
    pub(super) const DEFAULT: Self =
        Self { param: 0, empty: true, values: [0; MAX_PARAM_COUNT], len: 0, sep: 0 };
}

impl Default for Params {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Collected CSI/DCS intermediates (private markers + `0x20..0x2f`). The DEC
/// spec caps these at two; extras are dropped.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Intermediates {
    pub(super) bytes: [u8; MAX_INTERMEDIATES],
    pub(super) len: usize,
}

impl Intermediates {
    /// An empty intermediate accumulator.
    pub(super) const DEFAULT: Self = Self { bytes: [0; MAX_INTERMEDIATES], len: 0 };
}

impl Default for Intermediates {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// OSC payload accumulator.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Osc {
    /// Accumulated payload bytes. Inline up to 56: nvim's longest OSC is 54
    /// bytes (clipboard base64), so common OSC payloads stay inline.
    pub(super) payload: SmallVec<u8, 56>,
    /// Whether the payload overflowed the OSC cap; the whole OSC is
    /// then discarded.
    pub(super) overflow: bool,
    /// Offset of each OSC parameter's start in `payload`; the extra slot holds the last
    /// end, so params past the cap are dropped.
    pub(super) starts: [u32; MAX_OSC_PARAMS + 1],
    pub(super) num_starts: usize,
    /// Where the current payload lives.
    ///
    /// Deferred in the `advance` input slice (no copy into `payload` yet) or
    /// accumulated.
    pub(super) buffer: OscBuffer,
    /// Continuation bytes owed to a UTF-8 sequence spanning chunks.
    pub(super) utf8: OscUtf8,
}

impl Osc {
    /// An empty OSC accumulator.
    pub(super) const DEFAULT: Self = Self {
        payload: SmallVec::new(),
        overflow: false,
        starts: [0; MAX_OSC_PARAMS + 1],
        num_starts: 0,
        buffer: OscBuffer::Accumulated,
        utf8: OscUtf8::new(),
    };
}

impl Default for Osc {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Where the current OSC payload lives.
///
/// Still entirely within the current `advance` input slice (deferred, no
/// copy) or accumulated into `payload`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum OscBuffer {
    Deferred {
        base: usize,
    },
    #[default]
    Accumulated,
}

impl OscBuffer {
    /// Whether the payload is deferred (still in the input slice).
    #[inline]
    pub(super) const fn is_deferred(&self) -> bool {
        matches!(self, Self::Deferred { .. })
    }
}

/// Continuation bytes owed to a UTF-8 sequence inside an OSC payload.
///
/// `0x9c` is `ST`, but it is also the second byte of U+2700..=U+27BF, so a
/// payload byte at `0x80..=0x9f` continues a sequence only while this is
/// nonzero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct OscUtf8 {
    /// Continuation bytes still owed (`0` = none pending).
    owed: u8,
}

impl OscUtf8 {
    /// No pending continuations.
    pub(super) const fn new() -> Self {
        Self { owed: 0 }
    }

    /// The continuations owed by the tail of a run just stored as OSC payload.
    ///
    /// A lead from an earlier run is already counted.
    pub(super) const fn from_tail(run: &[u8]) -> Self {
        let (back, need) = utf8_lead_back(run, run.len());
        if back as usize == run.len() {
            return Self::new();
        }
        Self { owed: need.saturating_sub(back) }
    }

    /// The continuations still owed after consuming the payload byte at `i`.
    ///
    /// Differs from [`Self::from_tail`] when the lead predates this slice:
    /// there the carried count is authoritative, and consuming one byte
    /// decrements it.
    pub(super) const fn owed_after(self, bytes: &[u8], i: usize) -> Self {
        let (back, need) = utf8_lead_back(bytes, i);
        let owed = if back as usize == i {
            self.owed.saturating_sub(1)
        } else {
            need.saturating_sub(back)
        };
        Self { owed }
    }

    /// Whether the C1 byte at `i` continues a sequence.
    ///
    /// The lead is looked for in this slice; only a lead carried in from an
    /// earlier chunk falls back to this count.
    pub(super) const fn continues(self, bytes: &[u8], i: usize) -> bool {
        let (back, need) = utf8_lead_back(bytes, i);
        if back as usize == i {
            // The lead came in an earlier chunk.
            return self.owed > 0;
        }
        need > 0 && back < need
    }
}
