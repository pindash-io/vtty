// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Parser accumulator state, holding CSI/DCS params, intermediates, and OSC
//! payloads.

use smallvec::SmallVec;

use crate::limits::{MAX_INTERMEDIATES, MAX_OSC_PARAMS, MAX_PARAM_COUNT};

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

impl Default for Params {
    fn default() -> Self {
        Self {
            param: 0,
            empty: true,
            values: [0; MAX_PARAM_COUNT],
            len: 0,
            sep: 0,
        }
    }
}

/// Collected CSI/DCS intermediates (private markers + `0x20..0x2f`). The DEC
/// spec caps these at two; extras are dropped.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Intermediates {
    pub(super) bytes: [u8; MAX_INTERMEDIATES],
    pub(super) len: usize,
}

/// OSC payload accumulator.
#[derive(Debug, Default, PartialEq, Eq)]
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
