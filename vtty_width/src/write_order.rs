// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Layer 3 of the width model.
//!
//! Cell width from write order.
//!
//! A control resets the scope of the whole-text [`crate::cell_widths`] DFA, so
//! the same text can carry different widths. See §3.2/§3.3 of the
//! [width model](crate::_documentation::width_model).

use alloc::vec;
use alloc::vec::Vec;

use bitflags::bitflags;
use vtty_simd::Scanner;

bitflags! {
    /// The kind of a split-boundary marker in [`SplitBoundaries`].
    #[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
    pub struct Boundary: u8 {
        /// A fresh base: the DFA restarts here.
        const FRESH = 0x01;
        /// A re-open boundary (print time only).
        const REOPEN = 0x02;
        /// A fresh base an ICH shifted right.
        const ICH = 0x04;
    }
}

/// Write-order boundary data for the split DFA (§3.3).
///
/// The restart markers `B` and the flushed-base offsets `F`.
#[derive(Debug, Default)]
pub struct SplitBoundaries {
    /// Sparse `(byte_offset, marker)` entries; bytes absent from it are
    /// implicitly empty.
    pub markers: Vec<(usize, Boundary)>,
    /// Byte offset just past each REP/direct-ZWJ flushed base (native width). `F`.
    pub flushes: Vec<usize>,
}

impl SplitBoundaries {
    /// Returns the Layer-3 derived cell widths (`correct_F(seg(split(text)))`).
    #[must_use]
    pub fn widths(&self, text: &str, start: usize) -> Vec<usize> {
        // Printable ASCII only: a control byte is zero cells, not one.
        if Scanner::new().is_printable_ascii(text.as_bytes()) {
            return vec![1; text.len()];
        }
        let end = start + text.len();
        let mut w = Vec::with_capacity(text.len());
        let mut prev = 0;
        // Split at each recorded marker and run the DFA per segment; the
        // bytes not present are implicitly empty.
        for &(abs, marker) in &self.markers {
            if marker.is_empty() || abs < start || abs >= end {
                continue;
            }
            let rel = abs - start;
            if rel <= prev || !text.is_char_boundary(rel) {
                continue;
            }
            let splits_zwj = text[..rel].ends_with('\u{200D}')
                && text[rel..].chars().next().is_some_and(|c| !crate::is_zero_width(c));
            // A fresh-base mark restarts the DFA so it keeps its 1-cell glyph
            // instead of re-attaching to a preceding base; selectors never are.
            let splits_fresh = marker.contains(Boundary::FRESH)
                && text[rel..].chars().next().is_some_and(|c| {
                    crate::cell_width(c) == Some(0) && crate::Selector::from_char(c).is_none()
                });
            if splits_zwj || splits_fresh {
                w.extend(crate::cell_widths(&text[prev..rel]));
                prev = rel;
            }
        }
        w.extend(crate::cell_widths(&text[prev..]));
        self.correct_flushes(text, start, &mut w);
        w
    }

    /// Unwidens a REP/direct-ZWJ flushed base that the whole-text DFA widened
    /// (e.g. `❤ ZWJ` to 2 cells).
    fn correct_flushes(&self, text: &str, start: usize, w: &mut [usize]) {
        for &abs in &self.flushes {
            let flush = abs.saturating_sub(start);
            if flush >= text.len() || !text.is_char_boundary(flush) {
                continue;
            }
            let mut marks = text[flush..].chars();
            if matches!(marks.next(), Some('\u{FE0F}' | '\u{FE0E}')) {
                continue;
            }
            // A VS16/VS15 in the trailing zero-width run re-widens or narrows
            // the base, so the flushed-native override must not apply.
            let mut has_zwj = false;
            let mut has_vs = false;
            for c in text[flush..].chars().take_while(|&c| crate::is_zero_width(c)) {
                has_zwj |= c == '\u{200D}';
                has_vs |= matches!(c, '\u{FE0F}' | '\u{FE0E}');
            }
            if !has_zwj || has_vs {
                continue;
            }
            for ((i, c), wi) in text.char_indices().zip(w.iter_mut()) {
                if i + c.len_utf8() == flush {
                    let native = crate::cell_width(c).unwrap_or(0);
                    if native > 0 && *wi > native {
                        *wi = native.max(1);
                    }
                    break;
                }
            }
        }
    }
}

/// The live write-order emoji/ZWJ automaton (§3.2/§3.3); records the
/// [`SplitBoundaries`] that `SplitBoundaries::widths` consumes.
#[derive(Debug, Default)]
pub struct EmojiTrace {
    /// A grapheme is open.
    ///
    /// The previous print was its base, so a following VS16/VS15 or mark
    /// attaches there, not at the cursor.
    pub grapheme_open: bool,
    /// The previous printed char was a width-2 emoji.
    pub prev_emoji: bool,
    /// The previous printed char was a ZWJ that followed a width-2 emoji (a
    /// width-2 emoji after it is a ZWJ-sequence continuation, 0 cells).
    pub prev_zwj: bool,
    /// A wide ZWJ base was dropped at the right margin, so its continuations
    /// have no base and are dropped too.
    pub drop_next_zwj: bool,
    /// A control closed an open ZWJ.
    ///
    /// The next width-consuming char is fresh (its byte offset is recorded
    /// when it is written).
    pub fresh_pending: bool,
    /// Byte offset just past the open trailing ZWJ. Transient (set and read
    /// within one print run, before any control/scroll can intervene).
    pub zwj_tail: usize,
    /// The recorded write-order boundary data (fresh bases / re-opens /
    /// flushed bases): `(B, F)` in the spec.
    pub boundaries: SplitBoundaries,
}

impl EmojiTrace {
    /// Records a fresh base at byte offset `abs` (`Boundary::FRESH`).
    #[inline]
    pub fn mark_fresh(&mut self, abs: usize) {
        self.set_marker(abs, Boundary::FRESH);
    }

    /// Moves a fresh-base flag from `pos` to `pos + diff`.
    ///
    /// An ICH shifts the content, so the flag moves past the inserted blanks.
    pub fn shift_fresh_over_insert(&mut self, pos: usize, diff: usize) {
        if diff == 0 {
            return;
        }
        let markers = &mut self.boundaries.markers;
        let Some(i) = markers.binary_search_by_key(&pos, |&(a, _)| a).ok() else {
            return;
        };
        if !markers[i].1.contains(Boundary::FRESH) {
            return;
        }
        markers[i].1.remove(Boundary::FRESH);
        // Drop a fully-cleared entry so the sparse trace stays minimal.
        if markers[i].1.is_empty() {
            markers.remove(i);
        }
        self.mark_fresh(pos + diff);
        self.set_marker(pos + diff, Boundary::ICH);
    }

    /// Records a ZWJ re-open boundary at byte offset `abs`
    /// (`Boundary::REOPEN`, print-time only).
    #[inline]
    pub fn mark_reopen(&mut self, abs: usize) {
        self.set_marker(abs, Boundary::REOPEN);
    }

    /// Sets `marker` at `abs`; a byte past the current end is a future marker.
    #[inline]
    pub fn set_marker(&mut self, abs: usize, marker: Boundary) {
        let markers = &mut self.boundaries.markers;
        match markers.binary_search_by_key(&abs, |&(a, _)| a) {
            Ok(i) => markers[i].1.insert(marker),
            Err(i) => markers.insert(i, (abs, marker)),
        }
    }

    /// Clears the re-open boundary at byte offset `abs`, dropping the sparse
    /// entry when it becomes empty.
    #[inline]
    pub fn clear_reopen(&mut self, abs: usize) {
        let markers = &mut self.boundaries.markers;
        if let Ok(i) = markers.binary_search_by_key(&abs, |&(a, _)| a) {
            markers[i].1.remove(Boundary::REOPEN);
            if markers[i].1.is_empty() {
                markers.remove(i);
            }
        }
    }

    /// Clears the fresh bits in `[start, end)`; an erase removes the chars, so
    /// their fresh-base markers must not survive the `splice_markers` rule.
    #[inline]
    pub fn clear_fresh_range(&mut self, start: usize, end: usize) {
        if start >= end {
            return;
        }
        let markers = &mut self.boundaries.markers;
        for entry in markers.iter_mut() {
            if entry.0 >= start && entry.0 < end {
                entry.1.remove(Boundary::FRESH | Boundary::ICH);
            }
        }
        markers.retain(|&(_, marker)| !marker.is_empty());
    }

    /// Splices the trace through a `[pos, pos+old_len)` edit, keeping a
    /// boundary marker and clearing the shifted copy of a pure insert.
    #[inline]
    pub fn splice_markers(&mut self, pos: usize, old_len: usize, diff: isize) {
        let markers = &mut self.boundaries.markers;
        // Clamp to the trace's span; a test that direct-assigns `text`
        // leaves `markers` empty, so a later edit can carry a `pos` past it.
        let max = markers.last().map_or(0, |&(a, _)| a);
        let pos = pos.min(max + 1);
        let saved = markers
            .binary_search_by_key(&pos, |&(a, _)| a)
            .ok()
            .map(|i| markers[i].1)
            .unwrap_or_default();
        let end = pos + old_len;
        let mut new_markers: Vec<(usize, Boundary)> = Vec::with_capacity(markers.len());
        for &(abs, marker) in markers.iter() {
            let Some(na) = splice_offset(abs, pos, end, diff) else {
                continue;
            };
            // A pure insert clears the shifted copy of the flag at `pos`.
            let marker = if old_len == 0 && diff > 0 && na == (pos.cast_signed() + diff) as usize {
                marker.difference(saved)
            } else {
                marker
            };
            if !marker.is_empty() {
                new_markers.push((na, marker));
            }
        }
        if !saved.is_empty() {
            match new_markers.binary_search_by_key(&pos, |&(a, _)| a) {
                Ok(i) => new_markers[i].1.insert(saved),
                Err(i) => new_markers.insert(i, (pos, saved)),
            }
        }
        *markers = new_markers;
    }
}

/// Returns the byte offset `t` spliced through a `[pos, end)` edit.
///
/// Offsets before `pos` are kept, `[pos, end)` is dropped (`None`), and later
/// offsets shift by `diff` (clamped to 0).
#[inline]
#[must_use]
pub const fn splice_offset(t: usize, pos: usize, end: usize, diff: isize) -> Option<usize> {
    if t < pos {
        return Some(t);
    }
    if t >= end {
        return Some(t.saturating_add_signed(diff));
    }
    None
}

/// Returns the cursor advance of one printed char. `dfa_w` is `Some` for a
/// buffered char (part of the segmented DFA), `None` for a direct mark. §3.2.
#[inline]
#[must_use]
pub const fn classify_cell(
    zwj: bool,
    is_target: bool,
    wrap_pending: bool,
    raw: usize,
    dfa_w: Option<usize>,
    followed_by_zwj: bool,
    keycap: bool,
) -> usize {
    match dfa_w {
        Some(w) => {
            if (zwj && is_target) || (raw > 0 && w == 0) {
                return 0;
            }
            if (followed_by_zwj || keycap) && w > raw {
                return w;
            }
            if raw == 0 {
                // A mark is 1 cell lone, 0 attached; trust the DFA, since `raw` is
                // always 0 for marks.
                return w;
            }
            raw
        }
        None => {
            if zwj && is_target && !wrap_pending {
                0
            } else {
                raw
            }
        }
    }
}

/// Returns the row-wrap width of one printed char.
///
/// `max(cell, dfa_w)`.
#[inline]
#[must_use]
pub fn wrap_width(cell: usize, dfa_w: Option<usize>) -> usize {
    dfa_w.map_or(cell, |w| cell.max(w))
}

#[cfg(test)]
mod tests {
    use alloc::string::String;

    use super::*;

    #[cfg(any(feature = "baked", feature = "icu"))]
    #[test]
    fn widths_controls_are_zero_cells() {
        // A control byte is zero cells; the printable-ASCII fast path must not
        // widen it to one.
        assert_eq!(SplitBoundaries::default().widths("a\nb", 0), vec![1, 0, 1]);
        assert_eq!(SplitBoundaries::default().widths("a\0b", 0), vec![1, 0, 1]);
        assert_eq!(SplitBoundaries::default().widths("a\u{1b}b", 0), vec![1, 0, 1]);
    }

    #[cfg(any(feature = "baked", feature = "icu"))]
    #[test]
    fn widths_matches_theorem_1() {
        // E1 = P(👍) P(ZWJ) P(👍); no boundary, so the second 👍 is a 0-cell
        // continuation of the same ZWJ family.
        let text = "👍\u{200D}👍";
        assert_eq!(SplitBoundaries::default().widths(text, 0), vec![2, 0, 0]);

        // E2 = P(👍) P(ZWJ) K P(👍); a fresh base at byte 7 (the second 👍)
        // restarts the DFA, so it is a fresh 2-cell base.
        let mut b = SplitBoundaries::default();
        b.markers.push((7, Boundary::FRESH));
        assert_eq!(b.widths(text, 0), vec![2, 0, 2]);
    }

    #[cfg(any(feature = "baked", feature = "icu"))]
    #[test]
    fn widths_breaks_a_zwj_family_on_vs15() {
        // Layer 3 agrees with the DFA; a VS15 on the last member splits the family
        // into the couple + a text member.
        let text = "\u{1F469}\u{200D}\u{1F468}\u{200D}\u{1F467}\u{FE0E}";
        assert_eq!(SplitBoundaries::default().widths(text, 0), vec![2, 0, 0, 0, 1, 0]);
        assert_eq!(crate::cell_widths(text), vec![2, 0, 0, 0, 1, 0]);
    }

    #[cfg(any(feature = "baked", feature = "icu"))]
    #[test]
    fn correct_flushes_unwidens_a_reped_base() {
        // ❤ is text-default (native width 1), but its trailing ZWJ widens it
        // to 2 in the whole-text DFA. A REP'd base must be un-widened back.
        let text = "❤\u{200D}";
        let mut w = crate::cell_widths(text);
        assert_eq!(w, vec![2, 0]);
        let mut b = SplitBoundaries::default();
        b.flushes.push(3);
        b.correct_flushes(text, 0, &mut w);
        assert_eq!(w, vec![1, 0]);
    }

    #[test]
    fn classify_cell_matches_the_spec_cases() {
        // buffered; zwj + target returns 0 (family continuation).
        assert_eq!(classify_cell(true, true, false, 2, Some(2), false, false), 0);
        // buffered; raw > 0 but DFA width 0 returns 0.
        assert_eq!(classify_cell(false, false, false, 1, Some(0), false, false), 0);
        // buffered; followed_by_zwj widens to DFA width.
        assert_eq!(classify_cell(false, false, false, 1, Some(2), true, false), 2);
        // buffered; raw == 0 (combining mark), so trust the DFA width.
        assert_eq!(classify_cell(false, false, false, 0, Some(1), false, false), 1);
        // buffered; otherwise, native raw.
        assert_eq!(classify_cell(false, false, false, 1, Some(1), false, false), 1);
        // direct; zwj + target + no wrap pending returns 0.
        assert_eq!(classify_cell(true, true, false, 2, None, false, false), 0);
        // direct; wrap pending returns raw (no swallow).
        assert_eq!(classify_cell(true, true, true, 2, None, false, false), 2);
        // direct; otherwise, raw.
        assert_eq!(classify_cell(false, false, false, 1, None, false, false), 1);
    }

    #[test]
    fn wrap_width_is_the_max_of_cell_and_dfa() {
        assert_eq!(wrap_width(0, Some(2)), 2);
        assert_eq!(wrap_width(2, Some(0)), 2);
        assert_eq!(wrap_width(1, None), 1);
    }

    #[test]
    fn splice_offset_keeps_drops_and_shifts() {
        assert_eq!(splice_offset(2, 5, 8, 3), Some(2)); // before pos: keep
        assert_eq!(splice_offset(6, 5, 8, 3), None); // inside [pos, end): drop
        assert_eq!(splice_offset(9, 5, 8, 3), Some(12)); // after end: shift
        assert_eq!(splice_offset(9, 5, 8, -4), Some(5)); // negative diff
        assert_eq!(splice_offset(9, 5, 8, -100), Some(0)); // clamp to 0
    }

    /// Randomized fuzz test exercising `EmojiTrace` across 40 Unicode 18.0 and
    /// terminal-override tokens with interleaved prints, control resets,
    /// `ICH` shifts, range erases, and `splice_markers` edits.
    ///
    /// Verifies that:
    /// 1. `boundaries.markers` stays strictly sorted and free of empty entries.
    /// 2. `widths` never panics and yields one valid cell width (`0..=2`) per
    ///    char on every step.
    /// 3. Probing with a shifted logical `start` offset produces identical
    ///    widths.
    /// 4. Both `cjk_width = false` and `cjk_width = true` modes maintain all
    ///    invariants.
    #[cfg(any(feature = "baked", feature = "icu"))]
    #[test]
    fn fuzz_emoji_trace_invariants_and_edits() {
        const TOKENS: [&str; 40] = [
            // 1. Printable ASCII & space
            "a",
            " ",
            // 2. C0 & C1 controls (0-cell breaks)
            "\0",
            "\n",
            "\r",
            "\u{0085}", // NEL (C1 control)
            // 3. CJK, East Asian Width Ambiguous & halfwidth overrides
            "泳",       // Wide (2 cells)
            "±",        // EAW Ambiguous (1 cell default, 2 cells in CJK mode)
            "\u{FF9E}", // Halfwidth katakana voiced sound mark (1 cell override)
            // 4. Text-default, Emoji-presentation & Modifier-base starters
            "❤",         // Text-default Emoji (1 cell -> 2 with VS16)
            "▶",         // Text-default Emoji symbol (VS16/VS15 lock test)
            "👍",        // Emoji_Presentation (2 cells)
            "👩",        // Emoji_Modifier_Base (2 cells)
            "\u{1F3F4}", // Waving Black Flag (TagBase)
            // 5. Keycap bases & enclosing mark
            "1",
            "#",
            "*",
            "\u{20E3}", // Combining Enclosing Keycap
            // 6. Selectors, ZWJ, all 5 Fitzpatrick skin tones & Tag sequence specs
            "\u{200D}",  // ZWJ
            "\u{FE0F}",  // VS16 (emoji presentation)
            "\u{FE0E}",  // VS15 (text presentation)
            "\u{1F3FB}", // Emoji Modifier Fitzpatrick Type-1-2 (light)
            "\u{1F3FC}", // Emoji Modifier Fitzpatrick Type-3 (medium-light)
            "\u{1F3FD}", // Emoji Modifier Fitzpatrick Type-4 (medium)
            "\u{1F3FE}", // Emoji Modifier Fitzpatrick Type-5 (medium-dark)
            "\u{1F3FF}", // Emoji Modifier Fitzpatrick Type-6 (dark)
            "\u{E0067}", // Tag Latin Small Letter G
            "\u{E007F}", // Cancel Tag
            // 7. Regional Indicators (flag pairs & odd-count singletons)
            "\u{1F1FA}", // RI 'U'
            "\u{1F1F8}", // RI 'S'
            // 8. Non-emoji UAX #29 GCB classes (Extend, SpacingMark, Prepend)
            "\u{0301}", // Extend: Combining Acute Accent
            "\u{0903}", // SpacingMark: Devanagari Sign Visarga
            "\u{0600}", // Prepend: Arabic Number Sign
            "\u{200B}", // Zero Width Space (Control/Format 0-cell)
            // 9. Hangul Jamo (UAX #29 GB6/GB7/GB8)
            "\u{1100}", // Hangul Choseong Kiyeok (L)
            "\u{1161}", // Hangul Jungseong A (V)
            // 10. Unicode 18.0 / Emoji 18.0 additions (baked vs ICU4X parity)
            "\u{1F6D8}", // Landslide (Emoji_Presentation, 2 cells)
            "\u{1FA8A}", // Accordion / Emoji 18.0 object
            "\u{1F91D}", // Handshake (multi-person ZWJ & skin-tone sequence)
            "\u{323B0}", // CJK Unified Ideographs Extension J (Plane 3, 2 cells)
        ];

        let _guard = crate::tests::cjk_guard();

        let mut seed = 0x517c_c1b7_2722_0a95_u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };

        let saved_cjk = crate::cjk_width();
        let mut text = String::new();
        let mut trace = EmojiTrace::default();

        for step in 0..5_000 {
            if step == 2_500 {
                crate::set_cjk_width(!saved_cjk);
            }

            let op = next() % 6;
            match op {
                // 0..=1: Print a token at the end (normal stream output).
                0 | 1 => {
                    let tok = TOKENS[(next() as usize) % TOKENS.len()];
                    let start = text.len();
                    if trace.fresh_pending {
                        let c = tok.chars().next().unwrap_or(' ');
                        if crate::cell_width(c).unwrap_or(0) > 0 || crate::is_zero_width(c) {
                            trace.mark_fresh(start);
                            trace.fresh_pending = false;
                        }
                    }
                    text.push_str(tok);
                }
                // 2: Simulate a control sequence breaking the open ZWJ.
                2 => {
                    if trace.prev_zwj || trace.grapheme_open {
                        trace.fresh_pending = true;
                    }
                    trace.grapheme_open = false;
                    trace.prev_emoji = false;
                    trace.prev_zwj = false;
                }
                // 3: Simulate ICH (Insert Character) shifting text & markers right.
                3 => {
                    let boundaries: Vec<usize> = text
                        .char_indices()
                        .map(|(i, _)| i)
                        .chain(core::iter::once(text.len()))
                        .collect();
                    let pos = boundaries[(next() as usize) % boundaries.len()];
                    let blanks = ((next() as usize) % 3) + 1;
                    let pad = " ".repeat(blanks);
                    trace.splice_markers(pos, 0, blanks.cast_signed());
                    trace.shift_fresh_over_insert(pos, blanks);
                    text.insert_str(pos, &pad);
                }
                // 4: Simulate ECH / DCH (erase a char-aligned slice).
                4 if !text.is_empty() => {
                    let boundaries: Vec<usize> = text
                        .char_indices()
                        .map(|(i, _)| i)
                        .chain(core::iter::once(text.len()))
                        .collect();
                    let i0 = (next() as usize) % (boundaries.len() - 1);
                    let i1 = i0 + 1 + ((next() as usize) % (boundaries.len() - 1 - i0));
                    let (start, end) = (boundaries[i0], boundaries[i1]);
                    let removed = end - start;
                    trace.clear_fresh_range(start, end);
                    trace.splice_markers(start, removed, -removed.cast_signed());
                    text.replace_range(start..end, "");
                }
                // 5: Periodic line reset (simulating EL / ED / newline).
                _ => {
                    if (next() % 8) == 0 {
                        text.clear();
                        trace = EmojiTrace::default();
                    }
                }
            }

            // Invariant 1: `markers` must remain strictly sorted and non-empty.
            for win in trace.boundaries.markers.windows(2) {
                assert!(
                    win[0].0 < win[1].0,
                    "step {step}: markers out of order: {:?}",
                    trace.boundaries.markers
                );
            }
            assert!(
                trace.boundaries.markers.iter().all(|&(_, m)| !m.is_empty()),
                "step {step}: empty marker survived in {:?}",
                trace.boundaries.markers
            );

            // Invariant 2: `widths` produces one valid width per char.
            let widths = trace.boundaries.widths(&text, 0);
            assert_eq!(widths.len(), text.chars().count(), "step {step}: char count mismatch");
            assert!(
                widths.iter().all(|&w| w <= 2),
                "step {step}: invalid cell width > 2: {widths:?}"
            );

            // Invariant 3: probing with a shifted logical `start` offset yields
            // identical widths.
            let shifted_boundaries = SplitBoundaries {
                markers: trace.boundaries.markers.iter().map(|&(a, m)| (a + 64, m)).collect(),
                flushes: trace.boundaries.flushes.iter().map(|&a| a + 64).collect(),
            };
            assert_eq!(
                shifted_boundaries.widths(&text, 64),
                widths,
                "step {step}: start-offset invariance broken"
            );
        }

        crate::set_cjk_width(saved_cjk);
    }
}
