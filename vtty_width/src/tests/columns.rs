// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Cell-column and byte-column mappings, and the ASCII scans.

use crate::*;

use vtty_simd::Scanner;

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn cell_col_byte_widths_steps_over_a_broken_family() {
    // The broken family is 3 cells: the couple (2) + the text member (1).
    let text = "\u{1F469}\u{200D}\u{1F468}\u{200D}\u{1F467}\u{FE0E}";
    assert_eq!(cell_col_byte_widths(text, 0), 0);
    assert_eq!(cell_col_byte_widths(text, 1), 0);
    assert_eq!(
        cell_col_byte_widths(text, 2),
        "\u{1F469}\u{200D}\u{1F468}\u{200D}".len()
    );
    assert_eq!(cell_col_byte_widths(text, 3), text.len());
}

#[test]
fn cell_advance_snaps_to_grid() {
    let cw = 19.2;
    assert_eq!(cell_advance(0.0, cw), 0.0);
    assert_eq!(cell_advance(19.2, cw), cw);
    assert_eq!(cell_advance(25.0, cw), cw);
    assert_eq!(cell_advance(28.8, cw), cw);
    assert_eq!(cell_advance(28.9, cw), 2.0 * cw);
    assert_eq!(cell_advance(32.0, cw), 2.0 * cw);
}

#[test]
fn cell_col_char_boundaries_floor_ceil_end() {
    // "👍🏽x" → widths [2, 0, 1]: wide lead, zero-width modifier, ASCII.
    let w = [2, 0, 1];
    // Floor: a column inside a wide glyph maps to its lead char.
    assert_eq!(cell_col_char_from_widths(&w, 0), 0);
    assert_eq!(cell_col_char_from_widths(&w, 1), 0);
    assert_eq!(cell_col_char_from_widths(&w, 2), 2);
    assert_eq!(cell_col_char_from_widths(&w, 3), 3);
    // Ceil: the first char whose start cell is at or past the column; a
    // zero-width continuation at the boundary is included.
    assert_eq!(cell_col_char_ceil_from_widths(&w, 0), 0);
    assert_eq!(cell_col_char_ceil_from_widths(&w, 1), 1);
    assert_eq!(cell_col_char_ceil_from_widths(&w, 2), 1);
    assert_eq!(cell_col_char_ceil_from_widths(&w, 3), 3);
    // End: one past the glyph ending at the column, trailing zero-width
    // continuations included.
    assert_eq!(cell_col_char_end_from_widths(&w, 0), 2);
    assert_eq!(cell_col_char_end_from_widths(&w, 1), 2);
    assert_eq!(cell_col_char_end_from_widths(&w, 2), 2);
    assert_eq!(cell_col_char_end_from_widths(&w, 3), 3);

    // Single-width chars: floor and ceil agree; end is one past the char.
    let s = [1, 1, 1];
    assert_eq!(cell_col_char_from_widths(&s, 1), 1);
    assert_eq!(cell_col_char_ceil_from_widths(&s, 1), 1);
    assert_eq!(cell_col_char_end_from_widths(&s, 1), 1);
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn cell_col_byte_widths_steps_over_merged_emoji() {
    // 中 is 2 cells, so cell 2 is the byte after it (3 bytes).
    assert_eq!(cell_col_byte_widths("中ab", 0), 0);
    assert_eq!(cell_col_byte_widths("中ab", 2), 3);
    // VS16 emoji merges to 2 cells: ⚠️ then 'x'; cell 2 is 'x' (byte 6).
    assert_eq!(cell_col_byte_widths("⚠\u{FE0F}x", 2), 6);
    // ZWJ family merges to 2 cells; cell 2 is 'x'.
    assert_eq!(
        cell_col_byte_widths("👨\u{200D}👩\u{200D}👧\u{200D}👦x", 2),
        "👨\u{200D}👩\u{200D}👧\u{200D}👦".len(),
    );
    // A column landing in the second cell of a wide char maps back to
    // that wide char (not to the char after it).
    assert_eq!(cell_col_byte_widths("中ab", 1), 0);
    assert_eq!(cell_col_byte_widths("a中b", 2), 1);
    assert_eq!(cell_col_byte_widths("⚠\u{FE0F}x", 1), 0);
}

#[test]
fn first_non_ascii_and_printable_scans() {
    let scanner = Scanner::new();
    assert_eq!(scanner.first_non_ascii(b"abc"), 3);
    assert_eq!(scanner.first_non_ascii(b"a\xe4b"), 1);
    assert_eq!(scanner.first_non_printable_ascii(b"abc"), 3);
    assert_eq!(scanner.first_non_printable_ascii(b"ab\x00c"), 2);
    // A non-ASCII byte inside the first 16-byte SIMD chunk.
    assert_eq!(scanner.first_non_ascii(b"0123456789abcde\x80f"), 15);
}

#[test]
fn cell_col_byte_widths_ascii_fast_path() {
    // All-ASCII: one byte per cell, clamped to the text length.
    assert_eq!(cell_col_byte_widths("abc", 2), 2);
    assert_eq!(cell_col_byte_widths("abc", 99), 3);
}

#[test]
fn cell_col_boundaries_past_end() {
    // Past-end columns fall through to the full length.
    assert_eq!(cell_col_char_end_from_widths(&[1, 1], 5), 2);
    assert_eq!(cell_col_byte_widths("中ab", 99), 5);
}

#[test]
fn col_byte_walkers_floor_and_ceil() {
    // "中ab" → widths [2, 1, 1]; 中 is 3 UTF-8 bytes.
    let text = "中ab";
    let w = [2, 1, 1];
    // Floor: a column inside a wide glyph maps to its leading byte.
    assert_eq!(cell_col_byte_from_widths(text, &w, 0), 0);
    assert_eq!(cell_col_byte_from_widths(text, &w, 1), 0);
    assert_eq!(cell_col_byte_from_widths(text, &w, 2), 3);
    assert_eq!(cell_col_byte_from_widths(text, &w, 3), 4);
    assert_eq!(cell_col_byte_from_widths(text, &w, 99), text.len());
    // Ceil: a column on a wide glyph's second cell returns the byte after
    // the wide char, so a straddling boundary drops it whole.
    assert_eq!(cell_col_byte_ceil_from_widths(text, &w, 0), 0);
    assert_eq!(cell_col_byte_ceil_from_widths(text, &w, 1), 3);
    assert_eq!(cell_col_byte_ceil_from_widths(text, &w, 2), 3);
    assert_eq!(cell_col_byte_ceil_from_widths(text, &w, 3), 4);
    assert_eq!(cell_col_byte_ceil_from_widths(text, &w, 99), text.len());
}

#[test]
fn grapheme_end_and_tail_end_walkers() {
    // "⚠\u{FE0F}x" → widths [2, 0, 1]; ⚠ and VS16 are 3 UTF-8 bytes each.
    let text = "⚠\u{FE0F}x";
    let w = [2, 0, 1];
    // Cluster end from the base byte spans the base PLUS its zero-width
    // continuation (the VS16), stopping at the next width>0 char.
    assert_eq!(grapheme_end_from_widths(text, &w, 0), 6);
    assert_eq!(grapheme_end_from_widths(text, &w, 6), 7);
    // Tail end from a byte already past the base extends only over the
    // trailing zero-width marks.
    assert_eq!(grapheme_tail_end_from_widths(text, &w, 3), 6);
    assert_eq!(grapheme_tail_end_from_widths(text, &w, 6), 6);
}
