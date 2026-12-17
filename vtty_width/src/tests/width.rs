// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Per-char and per-string cell widths.
//!
//! Selectors, CJK, Hangul, marks, controls.

use alloc::vec;
use alloc::vec::Vec;

use super::cjk_guard;
use crate::*;

#[test]
fn vs_width_forces_emoji_or_text_presentation() {
    // VS16 forces emoji (2 cells), VS15 forces text (1 cell).
    assert_eq!(vs_width('\u{FE0F}'), 2);
    assert_eq!(vs_width('\u{FE0E}'), 1);
    assert_eq!(vs_width('x'), 0);
    assert_eq!(vs_width('\u{200D}'), 0);
}

#[test]
fn cjk_pua_fast_paths_resolve_without_a_backend() {
    // Serialise with the CJK-flag-mutating tests so `cjk_width()` stays in its
    // default state while the PUA (Ambiguous) width is asserted.
    let _guard = cjk_guard();
    // CJK and PUA widths come from the fast paths, not the composite table,
    // so the string API must agree with the single-char API even with no
    // baked/icu backend.
    assert_eq!(cell_width('泳'), Some(2));
    assert_eq!(cell_widths("泳"), vec![2]);
    assert_eq!(cell_width('\u{E000}'), Some(1)); // PUA, ambiguous = 1 by default
    assert_eq!(cell_widths("\u{E000}"), vec![1]);
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn cjk_width_makes_ambiguous_wide() {
    let _guard = cjk_guard();
    // Enclosed Alphanumerics are EAW "Ambiguous": 1 cell by default.
    assert!(!cjk_width());
    assert_eq!(cell_width('\u{2469}'), Some(1)); // ⑩
    assert_eq!(cell_width('\u{2460}'), Some(1)); // ①

    // CJK mode promotes every width-1 Ambiguous char to 2 cells.
    {
        let _wide = core::mem::DropGuard::new(cjk_width(), set_cjk_width);
        set_cjk_width(true);
        assert_eq!(cell_width('\u{2469}'), Some(2));
        assert_eq!(cell_width('\u{2460}'), Some(2));
        // Unambiguous chars are unaffected.
        assert_eq!(cell_width('a'), Some(1));
        assert_eq!(cell_width('泳'), Some(2));
    }

    // The guard restored the default on drop.
    assert_eq!(cell_width('\u{2469}'), Some(1));
}

#[test]
fn supplemental_arrows_a_are_narrow() {
    // EAW Neutral: one cell across the whole block, matching `wcwidth` and
    // the apps' column model.
    for c in '\u{27F0}'..='\u{27FF}' {
        assert_eq!(cell_width(c), Some(1), "U+{:04X} {c} is one cell", c as u32);
    }
    // The neighboring blocks stay narrow too.
    assert_eq!(cell_width('\u{27EF}'), Some(1)); // ⟯ (Misc Math Symbol A)
    assert_eq!(cell_width('\u{2800}'), Some(1)); // ⠀ (Braille)
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn supplemental_arrows_a_stay_narrow_in_cjk_mode() {
    let _guard = cjk_guard();
    let _wide = core::mem::DropGuard::new(cjk_width(), set_cjk_width);
    set_cjk_width(true);
    // Neutral, not Ambiguous: CJK mode must not widen them.
    for c in '\u{27F0}'..='\u{27FF}' {
        assert_eq!(cell_width(c), Some(1), "U+{:04X} {c} stays one cell in CJK mode", c as u32);
    }
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn is_zero_width_covers_continuations_and_controls() {
    // Combining, VS15/VS16, ZWJ, tags: grapheme continuations.
    assert!(is_zero_width('\u{301}'));
    assert!(is_zero_width('\u{FE0F}'));
    assert!(is_zero_width('\u{FE0E}'));
    assert!(is_zero_width('\u{200D}'));
    assert!(is_zero_width('\u{E0020}'));
    // A skin tone is Emoji_Presentation (2 cells), not a continuation.
    assert!(!is_zero_width('\u{1F3FB}'));
    // Controls are zero-width too.
    assert!(is_zero_width('\n'));
    assert!(is_zero_width('\x1b'));
    // Narrow and wide glyphs are not zero-width.
    assert!(!is_zero_width('a'));
    assert!(!is_zero_width('泳'));
    assert!(!is_zero_width('👍'));
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn combining_vs_spacing_acute() {
    // U+0301 attaches (0); U+00B4 and U+0060 are spacing modifiers (1 each).
    assert_eq!(cell_width('\u{301}'), Some(0));
    assert_eq!(cell_width('\u{00B4}'), Some(1));
    assert_eq!(cell_width('\u{60}'), Some(1));
    assert_eq!(cell_widths("e\u{301}"), vec![1, 0]);
    assert_eq!(cell_widths("e\u{00B4}"), vec![1, 1]);
    assert_eq!(cell_widths("e\u{60}"), vec![1, 1]);
    assert_eq!(cell_widths(" \u{301}"), vec![1, 0]);
    assert_eq!(cell_widths(" \u{00B4}"), vec![1, 1]);
    assert_eq!(cell_widths(" \u{60}"), vec![1, 1]);
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn khmer_signs_keep_the_cell_model() {
    // Khmer spacing vowels ា ោ (Mc) are one cell (wcwidth); the non-spacing
    // signs (coeng ្, ុ) still join their base at zero.
    assert_eq!(cell_width('\u{17B6}'), Some(1)); // ា
    assert_eq!(cell_width('\u{17C4}'), Some(1)); // ោ
    assert_eq!(cell_width('\u{17D2}'), Some(0)); // ្ coeng
    assert_eq!(cell_width('\u{17BB}'), Some(0)); // ុ
    // A base consonant still takes one cell.
    assert_eq!(cell_width('\u{178A}'), Some(1)); // ដ
    assert_eq!(cell_widths("\u{178A}\u{17C4}"), vec![1, 1]);
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn spacing_marks_are_one_width() {
    // Spacing marks (Mc) advance one cell, matching wcwidth.
    assert_eq!(cell_width('\u{093E}'), Some(1)); // Devanagari ा
    assert_eq!(cell_width('\u{0D3F}'), Some(1)); // Malayalam ി
    assert_eq!(cell_width('\u{0DDA}'), Some(1)); // Sinhala ේ
    // A spacing letter (Thai ำ, Lo) still takes one cell.
    assert_eq!(cell_width('\u{0E33}'), Some(1)); // ำ
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn myanmar_signs_keep_the_cell_model() {
    // Myanmar medials/vowels (Mc) are one cell (wcwidth); the asat (Mn) is zero.
    assert_eq!(cell_width('\u{1031}'), Some(1)); // ေ preposed vowel
    assert_eq!(cell_width('\u{102C}'), Some(1)); // ာ
    assert_eq!(cell_width('\u{103B}'), Some(1)); // ျ medial ya
    assert_eq!(cell_width('\u{103A}'), Some(0)); // ် asat
    // A base consonant still takes one cell.
    assert_eq!(cell_width('\u{1010}'), Some(1)); // တ
    assert_eq!(cell_widths("\u{1010}\u{1031}\u{102C}"), vec![1, 1, 1]);
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn cell_widths_from_codepoints_matches_str() {
    // The code point path must agree with the `&str` path on every shape below.
    let samples = [
        "plain ascii",
        "泳ab👍🏽x",
        "⚠\u{FE0F}x",
        "👨\u{200D}👩\u{200D}👧x",
        "1\u{FE0F}\u{20E3}",
        "e\u{301} \u{301}",
        "🇮🇳🇺",
        "🐻\u{200D}❄\u{FE0F}",
        "瘀ｶﾞ",
        "\u{1100}\u{1161}\u{11A8}",
    ];
    for text in samples {
        let cps: Vec<u32> = text.chars().map(u32::from).collect();
        assert_eq!(cell_widths_from_codepoints(&cps), cell_widths(text), "mismatch for {text:?}");
    }
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn text_default_emoji_stay_one_cell() {
    // ❤ U+2764 is Emoji=Yes but Emoji_Presentation=No: one cell until VS16 or
    // a ZWJ family widens it.
    assert_eq!(cell_width('❤'), Some(1));
    assert_eq!(cell_width('↕'), Some(1));
    assert_eq!(cell_widths("❤"), vec![1]);
    assert_eq!(cell_widths("❤\u{FE0F}"), vec![2, 0]);
    assert_eq!(cell_widths("↕\u{FE0F}"), vec![2, 0]);
    // A combining mark attaches to the text-default base without widening
    // it; only VS16/VS15 or a ZWJ-family membership changes the width.
    assert_eq!(cell_widths("❤\u{301}"), vec![1, 0]);
    assert_eq!(cell_widths("↕\u{301}"), vec![1, 0]);
    // An Emoji_Presentation base stays 2 cells with a combining mark.
    assert_eq!(cell_widths("👍\u{301}"), vec![2, 0]);
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn cell_widths_merges_vs16_and_zwj_emoji() {
    // A text-default emoji (Emoji=Yes, Emoji_Presentation=No) is one cell
    // alone; VS15 keeps it text, VS16 widens it to emoji.
    assert_eq!(cell_widths("⚠"), vec![1]);
    assert_eq!(cell_widths("⚠\u{FE0E}"), vec![1, 0]);
    assert_eq!(cell_widths("⚠\u{FE0F}x"), vec![2, 0, 1]);
    assert_eq!(cell_widths("❤\u{FE0F}x"), vec![2, 0, 1]);
    // VS16 after a plain LETTER is a defective sequence: the DFA rejects
    // the selector (W is not an emoji base), so it stays zero-width.
    assert_eq!(cell_widths("W\u{FE0F}"), vec![1, 0]);
    assert_eq!(cell_widths("W\u{FE0F}x"), vec![1, 0, 1]);
    // VS15 narrows a width-2 emoji to 1; the first selector locks the width
    // (kitty: `▶+VS16+VS15` stays 2, `😐+VS15+VS16` stays 1).
    assert_eq!(cell_widths("😐\u{FE0E}x"), vec![1, 0, 1]);
    assert_eq!(cell_widths("▶\u{FE0F}\u{FE0E}"), vec![2, 0, 0]);
    assert_eq!(cell_widths("😐\u{FE0E}\u{FE0F}"), vec![1, 0, 0]);
    // A ZWJ family emoji is one 2-cell unit; the components contribute 0.
    assert_eq!(cell_widths("👨\u{200D}👩\u{200D}👧\u{200D}👦x"), vec![2, 0, 0, 0, 0, 0, 0, 1]);
    // Plain CJK is still per-char 2, ASCII per-char 1.
    assert_eq!(cell_widths("泳ab"), vec![2, 1, 1]);
    // A skin-tone modifier stays zero-width, the base emoji stays 2.
    assert_eq!(cell_widths("👍🏽x"), vec![2, 0, 1]);
    // A lone skin-tone modifier is a 2-cell swatch (matching unicode-width's
    // Emoji_Modifier width); attached it stays 0.
    assert_eq!(cell_widths("🏻"), vec![2]);
    assert_eq!(cell_widths("🏻x"), vec![2, 1]);
    assert_eq!(cell_widths("👍🏻"), vec![2, 0]);
    assert_eq!(cell_widths("a🏻b"), vec![1, 2, 1]);
    // ☝ (U+261D) is text-default 1 alone; a skin tone forces the emoji
    // presentation (2) and stays zero-width (attached), for every shade.
    assert_eq!(cell_widths("☝"), vec![1]);
    assert_eq!(cell_widths("☝\u{1F3FB}"), vec![2, 0]);
    assert_eq!(cell_widths("☝\u{1F3FC}"), vec![2, 0]);
    assert_eq!(cell_widths("☝\u{1F3FD}"), vec![2, 0]);
    assert_eq!(cell_widths("☝\u{1F3FE}"), vec![2, 0]);
    assert_eq!(cell_widths("☝\u{1F3FF}"), vec![2, 0]);
    // A stray ZWJ outside an emoji sequence must not widen the base.
    assert_eq!(cell_widths("a\u{200D}b"), vec![1, 0, 1]);
    // Regional-indicator pairs form one 2-cell flag; odd trailing RIs stay
    // lone (kitty: "🇮🇳" is one cell, "a🇮b" advances 4 cells).
    assert_eq!(cell_widths("🇮🇳"), vec![2, 0]);
    assert_eq!(cell_widths("🇮🇳🇺"), vec![2, 0, 2]);
    assert_eq!(cell_widths("a🇮b"), vec![1, 2, 1]);
    // An RI never continues a non-RI base: it starts its own (lone) run,
    // even after an emoji starter (RI pairing only applies between two RIs).
    assert_eq!(cell_widths("❤🇮"), vec![1, 2]);
    assert_eq!(cell_widths("👍🇮"), vec![2, 2]);
    // ZWJ sequences with VS16 on one or both sides stay one 2-cell unit
    // (ratatui: "🐻❄️" and "👁️🗨️" are single 2-wide emoji).
    assert_eq!(cell_widths("🐻\u{200D}❄\u{FE0F}x"), vec![2, 0, 0, 0, 1]);
    assert_eq!(cell_widths("👁\u{FE0F}\u{200D}🗨\u{FE0F}x"), vec![2, 0, 0, 0, 0, 1]);
    // ASCII prefix + non-ASCII tail (exercises the SIMD ASCII split).
    assert_eq!(cell_widths("ab泳😀c"), vec![1, 1, 2, 2, 1]);
    // `1` + VS16 + U+20E3 is one 2-cell keycap; without the U+20E3 the
    // VS16 is a stray, so both partial forms stay text-default 1.
    assert_eq!(cell_widths("1\u{FE0F}\u{20E3}"), vec![2, 0, 0]);
    assert_eq!(cell_widths("x1\u{FE0F}\u{20E3}y"), vec![1, 2, 0, 0, 1]);
    assert_eq!(cell_widths("1\u{20E3}"), vec![1, 0]);
    assert_eq!(cell_widths("1\u{FE0F}"), vec![1, 0]);
    // Tag characters and cancel tag contribute no cells.
    assert_eq!(
        cell_widths("🏴\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}x"),
        vec![2, 0, 0, 0, 0, 0, 0, 1]
    );
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn vs15_breaks_a_zwj_family() {
    // UTS #51 §2.7.1: a VS15 on the last family member splits the family
    // into the couple (2 cells) + a text-presentation member (1 cell).
    assert_eq!(
        cell_widths("\u{1F469}\u{200D}\u{1F468}\u{200D}\u{1F467}\u{FE0E}"),
        vec![2, 0, 0, 0, 1, 0]
    );
    // A trailing ASCII keeps its own cell after the broken family.
    assert_eq!(
        cell_widths("\u{1F469}\u{200D}\u{1F468}\u{200D}\u{1F467}\u{FE0E}x"),
        vec![2, 0, 0, 0, 1, 0, 1]
    );
    // VS15 on the SECOND member breaks the couple the same way.
    assert_eq!(cell_widths("\u{1F469}\u{200D}\u{1F468}\u{FE0E}"), vec![2, 0, 1, 0]);
    // A four-person family with VS15 on the last member: the first three
    // stay a family (2 cells) + a text-presentation 👦 (1 cell).
    assert_eq!(
        cell_widths("\u{1F469}\u{200D}\u{1F468}\u{200D}\u{1F467}\u{200D}\u{1F466}\u{FE0E}"),
        vec![2, 0, 0, 0, 0, 0, 1, 0]
    );
    // VS16 (emoji presentation) on the last member does NOT break the
    // family; it is a valid emoji presentation sequence element.
    assert_eq!(
        cell_widths("\u{1F469}\u{200D}\u{1F468}\u{200D}\u{1F467}\u{FE0F}"),
        vec![2, 0, 0, 0, 0, 0]
    );
    // The unbroken family still collapses to one 2-cell glyph.
    assert_eq!(cell_widths("\u{1F469}\u{200D}\u{1F468}\u{200D}\u{1F467}"), vec![2, 0, 0, 0, 0]);
}

/// The fuzz-minimized fixture prefix.
///
/// Halfwidth space, CJK, an emoji, a ZWJ family, a mahjong tile and `👍`, nine
/// cells in all.
#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn zwj_family_plus_mahjong_and_halfwidth_space_widths() {
    let prefix = "\u{FFA0}界😞👨\u{200D}👩🀍👍";
    assert_eq!(cell_widths(prefix), vec![0, 2, 2, 2, 0, 0, 1, 2]);
    assert_eq!(cell_width_sum(prefix), 9);
}

/// Hangul.
///
/// L jamo is wide, V/T jamo are zero-width continuations, precomposed
/// syllables are 2 cells, and a lone V/T jamo keeps 1 cell.
#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn hangul_jamo_and_syllable_widths() {
    // Single-char base widths.
    assert_eq!(cell_width('\u{1100}'), Some(2)); // L (choseong)
    assert_eq!(cell_width('\u{1161}'), Some(0)); // V (jungseong)
    assert_eq!(cell_width('\u{11A8}'), Some(0)); // T (jongseong)
    assert_eq!(cell_width('가'), Some(2)); // LV syllable
    assert_eq!(cell_width('각'), Some(2)); // LVT syllable

    // V/T jamo attach to a preceding L/LV at 0 cells (algorithmic
    // composition happens in the shaper, not the width DFA).
    assert_eq!(cell_widths("\u{1100}\u{1161}"), vec![2, 0]); // L + V
    assert_eq!(cell_widths("\u{1100}\u{1161}\u{11A8}"), vec![2, 0, 0]); // L + V + T
    assert_eq!(cell_widths("가\u{11A8}"), vec![2, 0]); // LV + T

    // A lone V/T jamo has no base: the lone-mark fix gives it 1 cell.
    assert_eq!(cell_widths("\u{1161}"), vec![1]);
    assert_eq!(cell_widths("\u{11A8}"), vec![1]);

    // Precomposed syllables are ordinary 2-cell chars.
    assert_eq!(cell_widths("가각"), vec![2, 2]);
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn control_and_format_chars_are_zero_width() {
    // A lone control or format char is invisible (0), not a lone mark (1).
    assert_eq!(cell_widths("\0"), vec![0]);
    assert_eq!(cell_width_sum("\0"), 0);
    assert_eq!(cell_widths("\u{200B}"), vec![0]); // zero-width space
    // Controls don't count even in otherwise-printable text.
    assert_eq!(cell_widths("a\0b"), vec![1, 0, 1]);
    assert_eq!(cell_width_sum("a\0b"), 2);
    // A control breaks the chain: a following mark is lone.
    assert_eq!(cell_widths("¡\0\u{0301}"), vec![1, 0, 1]);
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn hangul_v_jamo_does_not_attach_to_non_hangul_base() {
    // V jamo attaches only to L/LV (GB6/GB7); after any other base it is
    // a lone mark.
    assert_eq!(cell_widths("\u{1100}\u{1161}"), vec![2, 0]); // L + V
    assert_eq!(cell_widths("가\u{1161}"), vec![2, 0]); // LV + V
    assert_eq!(cell_widths("®\u{1160}"), vec![1, 1]); // non-Hangul + V
    assert_eq!(cell_widths("\u{1160}\u{11A8}"), vec![1, 0]); // lone V + T
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn lone_zwj_is_ignored() {
    // A standalone ZWJ is a degenerate joiner: zero cells (the cell grid
    // drops it), unlike a lone combining mark which occupies its own cell.
    assert_eq!(cell_widths("\u{200D}"), vec![0]);
    assert_eq!(cell_widths("\u{200D}\u{200D}"), vec![0, 0]);
    assert_eq!(cell_widths(" \u{200D}"), vec![1, 0]);
    // A lone VS15/VS16 is a presentation selector with no base: invisible
    // (zero cells), just like a lone ZWJ.
    assert_eq!(cell_widths("\u{FE0F}"), vec![0]);
    assert_eq!(cell_widths("\u{FE0E}"), vec![0]);
    assert_eq!(cell_widths("x\u{FE0F}"), vec![1, 0]);
    assert_eq!(cell_widths("x\u{FE0E}"), vec![1, 0]);
    // A lone combining mark still occupies its own cell.
    assert_eq!(cell_widths("\u{0301}"), vec![1]);
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn mark_after_space_followed_by_mark_is_standalone() {
    // A mark after a space attaches to it, unless another mark follows: the
    // first mark then needs its own cell to give the second a base.
    assert_eq!(cell_widths("佞\u{1FE0F} \u{0320}\u{0320}\u{FF76}"), vec![2, 1, 1, 1, 0, 1]);
    // Single mark after a space attaches (existing behavior).
    assert_eq!(cell_widths("❤ \u{0301}"), vec![1, 1, 0]);
    // Two marks after a visible base attach to it (the base is visible).
    assert_eq!(cell_widths("1\u{0323}\u{0323}0"), vec![1, 0, 0, 1]);
    // Two marks after a space at the start: the first is lone, the
    // second attaches to it.
    assert_eq!(cell_widths("\u{0320}\u{0320}\u{FF76}"), vec![1, 0, 1]);
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn halfwidth_katakana_sound_marks_are_one_cell() {
    // U+FF9E/U+FF9F are Grapheme_Extend but render as 1 halfwidth cell; the
    // combining U+3099/U+309A stay 0.
    assert_eq!(cell_width('\u{FF9E}'), Some(1));
    assert_eq!(cell_width('\u{FF9F}'), Some(1));
    assert_eq!(cell_width('\u{3099}'), Some(0));
    assert_eq!(cell_width('\u{309A}'), Some(0));
    // Halfwidth katakana + dakuten is two cells; fullwidth ka + combining
    // dakuten is one.
    assert_eq!(cell_widths("ｶﾞ"), vec![1, 1]);
    assert_eq!(cell_widths("か\u{3099}"), vec![2, 0]);
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn halfwidth_sound_mark_does_not_attach_to_emoji_base() {
    // U+FF9E/U+FF9F are Grapheme_Extend but stay independent halfwidth
    // cells, even after an emoji base.
    assert_eq!(cell_widths("❤ﾞ"), vec![1, 1]);
    assert_eq!(cell_widths("❤\u{fe0f}ﾞ"), vec![2, 0, 1]);
    // The whole-text DFA still ZWJ-joins `❤` into the `👨` family
    // (`[0, 0]`), but the halfwidth `ﾞ` stays 1 cell.
    assert_eq!(cell_widths("瘀ｶﾞ👨\u{200d}❤\u{fe0f}ﾞ"), vec![2, 1, 1, 2, 0, 0, 0, 1]);
}

#[test]
fn tui_symbols_are_single_cell() {
    // The box-drawing / braille / half-block / shade / arrow / bullet
    // symbols ratatui and every TUI app draws are all width 1.
    for c in [
        '─', '│', '┌', '┐', '└', '┘', '╭', '╮', '╰', '╯', '▀', '▄', '█', '▌', '▐', '░', '▒', '▓',
        '⠿', '⣿', '•', '●', '○', '←', '→', '↑', '↓',
    ] {
        assert_eq!(cell_width(c), Some(1), "U+{:04X} should be 1 cell", c as u32);
    }
    // Keycap / key symbols gitui uses for its keybinding hints.
    for c in ['⌥', '⌦', '⌫', '⎋', '⏎', '⇥', '⇧', '⇞', '▸', '▾', '✓', '…'] {
        assert_eq!(cell_width(c), Some(1), "U+{:04X} should be 1 cell", c as u32);
    }
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn starship_glyph_widths() {
    // The starship default-prompt glyph vocabulary: width-2 emoji and
    // width-1 symbols/text must measure correctly (drives prompt width).
    for (c, w) in [
        ('~', 1),
        ('❯', 1),
        ('❌', 2),
        ('🔒', 2),
        ('🔍', 2),
        ('🚫', 2),
        ('🧱', 2),
        ('⚡', 2),
        ('⇡', 1),
        ('⇣', 1),
        ('⇕', 1),
        ('✘', 1),
        ('»', 1),
        ('!', 1),
        ('+', 1),
        ('?', 1),
        ('=', 1),
        ('$', 1),
        ('…', 1),
        ('↕', 1),
        ('✦', 1),
        ('🐧', 2),
        ('🍎', 2),
        ('🐱', 2),
        ('λ', 1),
        ('∙', 1),
    ] {
        assert_eq!(cell_width(c), Some(w), "U+{:04X} {c:?}", c as u32);
    }
    // `↕` + VS16 (emoji presentation) widens to 2; alone it is 1 (Emoji=Yes
    // but text-default, so only a VS16 renders it as a color emoji).
    assert_eq!(cell_widths("\u{2195}\u{FE0F}"), vec![2, 0]);
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn stray_zwj_after_non_emoji_does_not_swallow_next() {
    // A ZWJ after a CJK char is a stray joiner (DFA Start rejects it): the
    // emoji after it is a fresh 2-cell glyph, not a 0-width continuation.
    assert_eq!(cell_widths("侞\u{200D}\u{200D}👍"), vec![2, 0, 0, 2]);
    assert_eq!(cell_widths("👍侞\u{200D}\u{200D}👍侞"), vec![2, 2, 0, 0, 2, 2]);
    // A stray ZWJ after a plain ASCII letter behaves the same.
    assert_eq!(cell_widths("a\u{200D}👍"), vec![1, 0, 2]);
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn tibetan_vowel_signs_attach_but_tsek_is_punctuation() {
    // Tibetan vowel signs and the subjoined consonant are 0-width marks; the
    // tsek (U+0F0B) and shad (U+0F0D) are width-1 punctuation.
    assert_eq!(cell_width('\u{0F7A}'), Some(0)); // ེ
    assert_eq!(cell_width('\u{0F72}'), Some(0)); // ི
    assert_eq!(cell_width('\u{0F7C}'), Some(0)); // ོ
    assert_eq!(cell_width('\u{0F92}'), Some(0)); // ྒ
    assert_eq!(cell_width('\u{0F0B}'), Some(1)); // ་
    assert_eq!(cell_width('\u{0F0D}'), Some(1)); // །
    // 26 chars produce 21 cells: the five marks contribute no cells.
    assert_eq!(cell_widths("ཤེལ་སྒོ་ཟ་ནས་ང་ན་གི་མ་རེད།").iter().sum::<usize>(), 21);
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn regional_indicators_are_full_width_even_isolated() {
    // A pair forms a 2-cell flag (the 2nd RI is absorbed); a lone RI keeps 2
    // cells everywhere because the terminal font renders it full-width.
    assert_eq!(cell_width('\u{1F1FA}'), Some(2)); // lone 🇺
    assert_eq!(cell_widths("\u{1F1EE}\u{1F1F3}"), vec![2, 0]); // 🇮🇳 flag
    assert_eq!(cell_widths("\u{1F1EE}\u{1F1F3}\u{1F1FA}"), vec![2, 0, 2]); // flag + lone 🇺
    assert_eq!(cell_widths("a\u{1F1EE}b"), vec![1, 2, 1]); // a + lone 🇮 + b
    // A lone RI never continues a non-RI base: it starts its own 2-cell run
    // even after a text or emoji base (pairing only applies between two RIs).
    assert_eq!(cell_widths("\u{2764}\u{1F1EE}"), vec![1, 2]); // ❤ + lone 🇮
    assert_eq!(cell_widths("\u{1F44D}\u{1F1EE}"), vec![2, 2]); // 👍 + lone 🇮
}
