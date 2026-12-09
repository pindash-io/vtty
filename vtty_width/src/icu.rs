// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! ICU4X runtime lookups, the alternative to the baked table (`icu` feature).
//!
//! The emoji property source for the segmentation DFA lives in
//! [`crate::Properties::from_icu`].

use icu_properties::CodePointMapData;
use icu_properties::CodePointMapDataBorrowed;
use icu_properties::CodePointSetData;
use icu_properties::CodePointSetDataBorrowed;
use icu_properties::props::ExtendedPictographic;
use icu_properties::props::{
    DefaultIgnorableCodePoint, EastAsianWidth, GeneralCategory, GraphemeClusterBreak,
};

use crate::properties::Gcb;

/// ICU4X-backed display width, an alternative to `unicode-width`.
///
/// - `GeneralCategory`: control, surrogate, unassigned, combining, format and
///   separator chars are `0` cells.
/// - `EastAsianWidth`: `Wide` and `Fullwidth` are `2` cells, everything else
///   `1`.
///
/// [`crate::cell_width`] uses the baked table instead.
pub fn width_icu(cp: char) -> usize {
    const GC: CodePointMapDataBorrowed<'static, GeneralCategory> = CodePointMapData::new();
    const EAW: CodePointMapDataBorrowed<'static, EastAsianWidth> = CodePointMapData::new();
    const GCB: CodePointMapDataBorrowed<'static, GraphemeClusterBreak> = CodePointMapData::new();
    const DI: CodePointSetDataBorrowed<'static> =
        CodePointSetData::new::<DefaultIgnorableCodePoint>();

    match cp as u32 {
        // unicode-width's documented special cases (see the generator).
        0x115F | 0x17A4 => 2,
        0x2D7F => 1,
        0x1160..=0x11FF | 0xD7B0..=0xD7C6 | 0xD7CB..=0xD7FB => 0,
        _ => match GC.get(cp) {
            // Control and surrogate have no width; non-spacing and
            // enclosing marks (Mn, Me) are zero cells. Spacing marks (Mc)
            // fall through to East Asian Width (1).
            GeneralCategory::Control
            | GeneralCategory::Surrogate
            | GeneralCategory::NonspacingMark
            | GeneralCategory::EnclosingMark => 0,
            _ if DI.contains(cp)
                || GCB.get(cp) == GraphemeClusterBreak::Extend
                || is_curated_zero_width(cp as u32) =>
            {
                0
            }
            _ => match EAW.get(cp) {
                EastAsianWidth::Wide | EastAsianWidth::Fullwidth => 2,
                _ => 1,
            },
        },
    }
}

/// unicode-width's curated zero-width marks that the raw properties miss.
const fn is_curated_zero_width(cp: u32) -> bool {
    matches!(
        cp,
        0x0605
            | 0x070F
            | 0x0890
            | 0x0891
            | 0x08E2
            | 0x0D4E
            | 0xA8FA
            | 0x111C2
            | 0x111C3
            | 0x113D1
            | 0x1193F
            | 0x11941
            | 0x11A84
            | 0x11A85
            | 0x11A86
            | 0x11A87
            | 0x11A88
            | 0x11A89
            | 0x11D46
            | 0x11F02
    )
}

impl Gcb {
    /// ICU4X-backed grapheme cluster break lookup, the `icu` alternative to
    /// the baked table.
    pub(crate) fn from_icu(c: char) -> Self {
        const GCB: CodePointMapDataBorrowed<'static, GraphemeClusterBreak> =
            CodePointMapData::new();
        const EXT_PICT: CodePointSetDataBorrowed<'static> =
            CodePointSetData::new::<ExtendedPictographic>();

        if EXT_PICT.contains(c) {
            return Self::ExtPict;
        }
        match GCB.get(c) {
            GraphemeClusterBreak::Control => Self::Control,
            GraphemeClusterBreak::CR => Self::CR,
            GraphemeClusterBreak::LF => Self::LF,
            GraphemeClusterBreak::Extend => Self::Extend,
            GraphemeClusterBreak::ZWJ => Self::ZWJ,
            GraphemeClusterBreak::RegionalIndicator => Self::RegionalIndicator,
            GraphemeClusterBreak::Prepend => Self::Prepend,
            GraphemeClusterBreak::SpacingMark => Self::SpacingMark,
            GraphemeClusterBreak::L => Self::L,
            GraphemeClusterBreak::V => Self::V,
            GraphemeClusterBreak::T => Self::T,
            GraphemeClusterBreak::LV => Self::LV,
            GraphemeClusterBreak::LVT => Self::LVT,
            _ => Self::Other,
        }
    }
}

/// ICU4X East Asian Width "Ambiguous" predicate.
///
/// The runtime counterpart of the baked `AMBIGUOUS` bit.
pub(crate) fn ambiguous_icu(cp: char) -> bool {
    const EAW: CodePointMapDataBorrowed<'static, EastAsianWidth> = CodePointMapData::new();
    EAW.get(cp) == EastAsianWidth::Ambiguous
}
