// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The raw ICU4X width derivation and grapheme cluster break symbol, shared
// by the baked-table generator (`build.rs`) and the ICU4X differential test
// (`tests/icu.rs`).
//
// Included (not a normal module) so both compile the same code; the
// differential test `baked_agrees_with_icu` pins the agreement.
// It relies on the includer's `icu_properties::props::{EastAsianWidth,
// GeneralCategory, GraphemeClusterBreak, IndicSyllabicCategory}` imports.

/// Returns true if `cp` is one of unicode-width's curated zero-width
/// format/spacing marks that the raw Unicode properties (GC /
/// `Default_Ignorable` / `Grapheme_Extend`) don't express.
const fn is_curated_zero_width(cp: u32) -> bool {
    matches!(
        cp,
        0x0605
            | 0x070f
            | 0x0890
            | 0x0891
            | 0x08e2
            | 0x0d4e
            | 0xa8fa
            | 0x111c2
            | 0x111c3
            | 0x113d1
            | 0x1193f
            | 0x11941
            | 0x11a84
            | 0x11a85
            | 0x11a86
            | 0x11a87
            | 0x11a88
            | 0x11a89
            | 0x11d46
            | 0x11f02
    )
}

/// Returns the raw display width (0/1/2) from the Unicode properties, before
/// the terminal overrides in `Properties::cell_width`.
///
/// The properties are passed in so the caller controls how they are looked up
/// (once per code point at generation time, or per call at runtime).
const fn raw_width(
    cp: u32,
    gc: GeneralCategory,
    eaw: EastAsianWidth,
    gcb: GraphemeClusterBreak,
    default_ignorable: bool,
) -> u8 {
    match cp {
        // unicode-width's documented special cases (reproduced here so the
        // baked table matches without linking unicode-width).
        0x115f | 0x17a4 => 2,
        0x2d7f => 1,
        0x1160..=0x11ff | 0xd7b0..=0xd7c6 | 0xd7cb..=0xd7fb => 0,
        // Non-spacing and enclosing marks (Mn, Me) and default-ignorable /
        // Grapheme_Extend chars take no cell; spacing marks (Mc) fall through
        // to East Asian Width.
        _ if matches!(
            gc,
            GeneralCategory::Control
                | GeneralCategory::Surrogate
                | GeneralCategory::NonspacingMark
                | GeneralCategory::EnclosingMark
        ) || default_ignorable
            || matches!(gcb, GraphemeClusterBreak::Extend)
            || is_curated_zero_width(cp) =>
        {
            0
        }
        _ if matches!(eaw, EastAsianWidth::Wide | EastAsianWidth::Fullwidth) => 2,
        _ => 1,
    }
}

/// Returns the folded grapheme cluster break symbol (0-14) for a code point,
/// from the ICU4X `GraphemeClusterBreak` plus the `Extended_Pictographic`
/// override (GB11 uses `ExtPict`; the retired emoji values fold into
/// `Other`).
const fn gcb_symbol(gcb: GraphemeClusterBreak, is_ext_pict: bool) -> u8 {
    if is_ext_pict {
        return 14; // ExtPict
    }
    match gcb {
        GraphemeClusterBreak::Control => 1,
        GraphemeClusterBreak::CR => 2,
        GraphemeClusterBreak::LF => 3,
        GraphemeClusterBreak::Extend => 4,
        GraphemeClusterBreak::ZWJ => 5,
        GraphemeClusterBreak::RegionalIndicator => 6,
        GraphemeClusterBreak::Prepend => 7,
        GraphemeClusterBreak::SpacingMark => 8,
        GraphemeClusterBreak::L => 9,
        GraphemeClusterBreak::V => 10,
        GraphemeClusterBreak::T => 11,
        GraphemeClusterBreak::LV => 12,
        GraphemeClusterBreak::LVT => 13,
        _ => 0,
    }
}

/// Folds the full 37-value ICU4X `IndicSyllabicCategory` to the four `Insc` classes the
/// terminal's joins predicate needs (bits 11-12 of the composite).
const fn insc_fold(insc: IndicSyllabicCategory) -> u16 {
    use IndicSyllabicCategory as I;
    match insc {
        I::VowelDependent => 1,
        I::Virama | I::InvisibleStacker | I::ConsonantPrecedingRepha => 2,
        I::ToneMark
        | I::ToneLetter
        | I::Bindu
        | I::Nukta
        | I::Visarga
        | I::PureKiller
        | I::ConsonantSubjoined
        | I::ConsonantSucceedingRepha
        | I::GeminationMark
        | I::CantillationMark
        | I::RegisterShifter => 3,
        _ => 0,
    }
}
