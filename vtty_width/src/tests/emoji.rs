// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Emoji segmentation predicates and the VS/ZWJ classification.

use crate::*;

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn emoji_predicates_classify_selectors_and_bases() {
    // Selector classification.
    assert!(Selector::Vs16.is_vs());
    assert!(Selector::Vs15.is_vs());
    assert!(!Selector::Zwj.is_vs());
    assert!(Selector::Zwj.is_zwj());
    assert!(!Selector::Vs16.is_zwj());
    assert!(Selector::None.is_none());
    assert_eq!(Selector::from_char('\u{FE0F}'), Selector::Vs16);
    assert_eq!(Selector::from_char('\u{FE0E}'), Selector::Vs15);
    assert_eq!(Selector::from_char('\u{200D}'), Selector::Zwj);
    assert_eq!(Selector::from_char('\u{0301}'), Selector::None);

    // VS/ZWJ attach and target predicates.
    assert!(is_vs_base('❤'));
    assert!(!is_vs_base('a'));
    assert!(!is_vs_base('1'));
    assert!(is_vs_target('👍'));
    assert!(!is_vs_target('1'));
    assert!(is_zwj_target('👍'));
    assert!(!is_zwj_target('a'));
    assert!(is_attachable_to_base('\u{FE0F}', '❤'));
    assert!(!is_attachable_to_base('\u{FE0F}', 'a'));
    assert!(!is_attachable_to_base('\u{200D}', 'a'));
    assert!(is_keycap_base('1'));
    assert!(is_keycap_base('#'));
    assert!(!is_keycap_base('a'));

    // is_attachable_to / target_width.
    assert!(Selector::Vs16.is_attachable_to('❤'));
    assert!(!Selector::Vs16.is_attachable_to('a'));
    assert!(Selector::Zwj.is_attachable_to('👍'));
    assert!(!Selector::Zwj.is_attachable_to('a'));
    // A combining mark (not a selector) attaches to any base.
    assert!(Selector::None.is_attachable_to('a'));
    assert_eq!(Selector::Vs16.target_width('👍'), Some(2));
    assert_eq!(Selector::Vs15.target_width('👍'), Some(1));
    assert_eq!(Selector::Vs16.target_width('a'), None);
    assert_eq!(Selector::Zwj.target_width('👍'), None);
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn has_precomposed_scopes_to_diacritics() {
    use crate::has_precomposed;
    // Composing pairs (the shaper would precompose them).
    assert!(has_precomposed('e', '\u{301}'));
    assert!(has_precomposed('a', '\u{300}'));
    assert!(has_precomposed('n', '\u{303}'));
    // Non-composing bases (◌ dotted circle, symbols) keep their GPOS
    // anchor; no grapheme break needed.
    assert!(!has_precomposed('◌', '\u{301}'));
    assert!(!has_precomposed('◌', '\u{341}'));
    assert!(!has_precomposed(' ', '\u{301}'));
    // Outside the combining diacritical block (emoji selector / Hangul).
    assert!(!has_precomposed('e', '\u{FE0F}'));
    // Hangul composes ALGORITHMICALLY (ljmo/vjmo/tjmo), not via the
    // `ccmp` precomposed path, so it must not get a ZWSP break.
    assert!(!has_precomposed('\u{1100}', '\u{1161}')); // L + V
    assert!(!has_precomposed('가', '\u{11A8}')); // LV + T
}
