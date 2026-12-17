// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! String-level cell width, built on [`crate::emoji`]. A private `WidthsIter`
//! iterator merges emoji sequences through the UTS #51 DFA and yields one cell
//! width per char.

use alloc::vec::Vec;

use vtty_simd::{Scanner, decode_utf8_n, is_plain_ascii as is_plain_ascii_byte};

use crate::emoji::{BaseState, Run, Selector, emoji_category_from};
use crate::properties::{Gcb, Properties, fast_width};

/// A char source for the width state machine.
///
/// UTF-8 bytes (decoded on the fly) or raw code points (indexed directly).
trait Source {
    /// Returns the total length in source units (bytes or code points).
    fn len(&self) -> usize;
    /// Decodes the char at `pos`, returning `(char, unit_count)`.
    ///
    /// `1` for a code point, `1..=4` for a UTF-8 byte sequence.
    fn char_at(&self, pos: usize) -> Option<(char, usize)>;
    /// Returns the count of leading printable-ASCII non-keycap chars from
    /// `pos`.
    fn ascii_run(&self, pos: usize) -> usize;
}

impl Source for &[u8] {
    #[inline]
    fn len(&self) -> usize {
        <[u8]>::len(self)
    }
    #[inline]
    fn char_at(&self, pos: usize) -> Option<(char, usize)> {
        decode_at(self, pos)
    }
    #[inline]
    fn ascii_run(&self, pos: usize) -> usize {
        plain_ascii_run(&self[pos..])
    }
}

impl Source for &[u32] {
    #[inline]
    fn len(&self) -> usize {
        <[u32]>::len(self)
    }
    #[inline]
    fn char_at(&self, pos: usize) -> Option<(char, usize)> {
        self.get(pos).and_then(|&cp| char::from_u32(cp)).map(|c| (c, 1))
    }
    #[inline]
    fn ascii_run(&self, pos: usize) -> usize {
        let mut n = 0;
        while self.get(pos + n).is_some_and(|&cp| is_plain_ascii(cp)) {
            n += 1;
        }
        n
    }
}

impl Source for &[char] {
    #[inline]
    fn len(&self) -> usize {
        <[char]>::len(self)
    }
    #[inline]
    fn char_at(&self, pos: usize) -> Option<(char, usize)> {
        self.get(pos).copied().map(|c| (c, 1))
    }
    #[inline]
    fn ascii_run(&self, pos: usize) -> usize {
        let mut n = 0;
        while self.get(pos + n).is_some_and(|&c| is_plain_ascii(c as u32)) {
            n += 1;
        }
        n
    }
}

/// Streaming width model.
///
/// One cell width per `char`.
///
/// The single source of truth for [`cell_widths`], [`cell_width_sum`] and
/// [`cell_col_byte_widths`]. A multi-char emoji sequence yields its lead's
/// width (1 or 2) once, then `0` per continuation. The printable-ASCII fast
/// path yields `1` per byte without touching the property table.
struct WidthsIter<S> {
    /// The char source (UTF-8 bytes or raw code points).
    src: S,
    /// Source-unit offset of the next unread char.
    pos: usize,
    /// Remaining printable-ASCII fast-path chars (each width 1).
    ascii: usize,
    /// The preceding visible base and Hangul syllable state, for lone-mark
    /// attachment (UAX #29 GB6–GB9).
    base: BaseState,
    /// The open emoji run whose lead width is not yet finalized.
    run: Option<Run>,
    /// Pending lead width from a just-closed run.
    flush_lead: Option<usize>,
    /// Pending zero-width continuations from a just-closed run.
    flush_zeros: usize,
    /// Pending width of a plain (non-emoji, non-mark, non-Hangul) char.
    plain: Option<usize>,
}

impl<'a> WidthsIter<&'a [u8]> {
    /// Creates a width iterator over UTF-8 bytes.
    fn from_str(text: &'a str) -> Self {
        Self::new(text.as_bytes())
    }
}

impl<'a> WidthsIter<&'a [u32]> {
    /// Creates a width iterator over decoded code points.
    fn from_codepoints(cps: &'a [u32]) -> Self {
        Self::new(cps)
    }
}

impl<'a> WidthsIter<&'a [char]> {
    /// Creates a width iterator over decoded chars.
    fn from_chars(chars: &'a [char]) -> Self {
        Self::new(chars)
    }
}

impl<S: Source> WidthsIter<S> {
    fn new(src: S) -> Self {
        Self {
            src,
            pos: 0,
            ascii: 0,
            base: BaseState::default(),
            run: None,
            flush_lead: None,
            flush_zeros: 0,
            plain: None,
        }
    }

    /// Returns the char at `pos` (advancing past it). Only non-ASCII or
    /// control chars reach here; printable-ASCII runs take the fast path.
    #[inline]
    fn next_char(&mut self) -> Option<char> {
        let (c, n) = self.src.char_at(self.pos)?;
        self.pos += n;
        Some(c)
    }

    /// Returns the char at `pos` without advancing it; the standalone-emoji
    /// lookahead.
    #[inline]
    fn peek_char(&self) -> Option<char> {
        self.src.char_at(self.pos).map(|(c, _)| c)
    }

    /// Returns `Some(w)` if `c` is a fixed-width base (a plain non-ASCII char,
    /// or a standalone emoji starter whose next char does not continue it);
    /// `None` means `c` must go through the DFA.
    #[inline]
    fn fixed_width(
        &self,
        p: Properties,
        c: char,
        w1: Option<usize>,
        next_pos: usize,
    ) -> Option<usize> {
        match (w1, p.is_emoji_starter(c), p.gcb()) {
            (Some(w @ (1 | 2)), false, Gcb::Other) => Some(w),
            (Some(w @ (1 | 2)), true, _) => {
                let standalone = match self.src.char_at(next_pos) {
                    None => true,
                    Some((c2, _)) => {
                        let p2 = Properties::get(c2);
                        !p.continues_with(c, p2, c2)
                    }
                };
                standalone.then_some(w)
            }
            _ => None,
        }
    }

    /// Fills `out` with the remaining widths.
    ///
    /// Printable-ASCII runs are bulk-filled with `1` (one `resize`) instead of
    /// a `next()` + `push` per byte, and so are standalone-base runs (plain
    /// non-ASCII plus standalone emoji). Only sequence chars go through
    /// [`Iterator::next`].
    pub(crate) fn fill(&mut self, out: &mut Vec<usize>) {
        loop {
            if self.ascii > 0 {
                let n = self.ascii;
                self.ascii = 0;
                self.pos += n;
                out.resize(out.len() + n, 1);
                continue;
            }
            // In the clean state a run of standalone bases needs no DFA; bulk-fill it.
            if self.run.is_none()
                && self.flush_lead.is_none()
                && self.flush_zeros == 0
                && self.plain.is_none()
                && self.fill_plain_run(out)
            {
                continue;
            }
            let Some(w) = self.next() else { break };
            out.push(w);
        }
    }

    /// Sums the remaining widths without allocating.
    ///
    /// Mirrors [`Self::fill`], so the bulk ASCII and standalone-base paths
    /// apply to the sum too (not just the `Vec` path).
    pub(crate) fn sum_remaining(&mut self) -> usize {
        let mut total = 0;
        loop {
            if self.ascii > 0 {
                total += self.ascii;
                self.pos += self.ascii;
                self.ascii = 0;
                continue;
            }
            // In the clean state a run of standalone bases needs no DFA; sum
            // it in bulk.
            if self.run.is_none()
                && self.flush_lead.is_none()
                && self.flush_zeros == 0
                && self.plain.is_none()
            {
                let n = self.consume_plain_run(|w| total += w);
                if n > 0 {
                    continue;
                }
            }
            let Some(w) = self.next() else { break };
            total += w;
        }
        total
    }

    /// Bulk-fill consecutive standalone bases, returning `true` if any were
    /// emitted; only valid in the clean state.
    #[inline]
    fn fill_plain_run(&mut self, out: &mut Vec<usize>) -> bool {
        self.consume_plain_run(|w| out.push(w)) > 0
    }

    /// Consumes a run of consecutive standalone bases, emitting each width via
    /// `emit`; returns the number of chars consumed. Only valid in the clean
    /// state.
    #[inline]
    fn consume_plain_run(&mut self, mut emit: impl FnMut(usize)) -> usize {
        let mut n = 0;
        while self.pos < self.src.len() {
            let Some((c, len)) = self.src.char_at(self.pos) else {
                break;
            };
            // ASCII (and keycap bases/controls) take the ASCII fast path or
            // the DFA, not this bulk loop.
            if c.is_ascii() {
                break;
            }
            // CJK/kana/fullwidth/PUA chars are always a standalone base (GCB
            // `Other`, never emoji), so `fast_width` is the whole story and
            // the composite lookup is dead work on the dominant non-ASCII
            // path.
            if let Some(w) = fast_width(c) {
                emit(w);
                self.pos += len;
                n += 1;
                continue;
            }
            let p = Properties::get(c);
            let w1 = p.cell_width(c);
            let Some(w) = self.fixed_width(p, c, w1, self.pos + len) else {
                break;
            };
            emit(w);
            self.pos += len;
            n += 1;
        }
        if n > 0 {
            // The last char is a visible base, never a space (spaces are
            // ASCII).
            self.base.record_visible_base();
        }
        n
    }

    /// Emits a standalone width-1/2 base, buffering it behind a pending run when
    /// there is one. `None` means "buffered, keep looping".
    #[inline]
    fn emit_base(&mut self, w: usize) -> Option<usize> {
        match self.run.take() {
            None => {
                self.base.record_visible_base();
                Some(w)
            }
            Some(r) => {
                self.flush_lead = Some(r.finalize(&mut self.base, false));
                self.flush_zeros = r.len() - 1;
                self.base.record_visible_base();
                self.plain = Some(w);
                None
            }
        }
    }
}

impl<S: Source> Iterator for WidthsIter<S> {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        loop {
            // The printable-ASCII fast path gives every char one cell.
            if self.ascii > 0 {
                self.ascii -= 1;
                self.pos += 1;
                return Some(1);
            }
            // A closed run flushes in char order: the lead's width, then its
            // zero-width continuations.
            if let Some(w) = self.flush_lead.take() {
                return Some(w);
            }
            if self.flush_zeros > 0 {
                self.flush_zeros -= 1;
                return Some(0);
            }
            if let Some(w) = self.plain.take() {
                return Some(w);
            }

            // At end of input, close the final open run and flush it.
            if self.pos >= self.src.len() {
                if let Some(r) = self.run.take() {
                    self.flush_lead = Some(r.finalize(&mut self.base, false));
                    self.flush_zeros = r.len() - 1;
                    continue;
                }
                return None;
            }

            // A printable-ASCII run has each char width 1 and never merges, so
            // skip the DFA; the last char is the base a following mark sees.
            let ascii_run = self.src.ascii_run(self.pos);
            if ascii_run > 0 {
                if let Some(r) = self.run.take() {
                    self.flush_lead = Some(r.finalize(&mut self.base, false));
                    self.flush_zeros = r.len() - 1;
                    continue; // drain the flush, then take the ASCII run
                }
                let space = matches!(
                    self.src.char_at(self.pos + ascii_run - 1),
                    Some((c, _)) if c == ' '
                );
                self.ascii = ascii_run;
                self.base.record_ascii(space);
                continue;
            }

            // Non-ASCII or control char.
            let c = self.next_char()?;
            let p = Properties::get(c);

            // For a pending emoji run, check the continuation (the rare DFA path).
            if self.run.is_some() {
                let cat = emoji_category_from(p, c);
                let next_is_vs15 = self.peek_char() == Some('\u{FE0E}');
                if let Some(r) = &mut self.run
                    && r.continues(c, cat, p.gcb(), next_is_vs15)
                {
                    r.push(cat);
                    continue;
                }
            }

            let w1 = fast_width(c).or_else(|| p.cell_width(c));
            // A fixed-width base (a plain non-ASCII char, or a standalone emoji
            // starter with no continuation) emits directly, skipping the DFA.
            let fixed = self.fixed_width(p, c, w1, self.pos);
            if let Some(w) = fixed {
                match self.emit_base(w) {
                    Some(w) => return Some(w),
                    None => continue,
                }
            }

            // `c` starts a new run; close the previous one, then open the new. A mark
            // followed by another must stand alone so the second has a base.
            let cat = emoji_category_from(p, c);
            let followed_by_mark = Selector::from_char(c).is_none() && w1 == Some(0);
            if let Some(r) = self.run.take() {
                self.flush_lead = Some(r.finalize(&mut self.base, followed_by_mark));
                self.flush_zeros = r.len() - 1;
            }
            self.run =
                Some(Run::start(c, cat, w1.unwrap_or(0), p.is_emoji_presentation(), p.gcb()));
        }
    }
}

/// Returns true if a printable-ASCII char is a plain base rather than a keycap
/// base (`#`, `*`, `0..=9`), which starts a keycap sequence and must go
/// through the DFA.
#[inline]
const fn is_plain_ascii(cp: u32) -> bool {
    cp < 0x80 && is_plain_ascii_byte(cp as u8)
}

/// Returns the number of leading printable-ASCII bytes that are not keycap
/// bases.
#[inline]
fn plain_ascii_run(bytes: &[u8]) -> usize {
    Scanner::new().first_non_plain_ascii(bytes)
}

/// Returns the `(char, byte_len)` decoded at `pos`. The input is a valid
/// `&str`, so the manual decode needs no validation.
#[inline]
fn decode_at(bytes: &[u8], pos: usize) -> Option<(char, usize)> {
    let chunk = bytes.get(pos..)?;
    let first = *chunk.first()?;
    if first < 0x80 {
        return Some((first as char, 1));
    }
    core::hint::cold_path();
    let (cp, len) = match first {
        0x80..0xe0 => (decode_utf8_n(chunk.first_chunk::<2>()?), 2),
        0xe0..0xf0 => (decode_utf8_n(chunk.first_chunk::<3>()?), 3),
        _ => (decode_utf8_n(chunk.first_chunk::<4>()?), 4),
    };
    Some((char::from_u32(cp)?, len))
}

/// Per-char display cell widths, with emoji sequences merged by the UTS #51
/// DFA ([`crate::EmojiDFA`]). The single source of truth
/// (keycap, modifier, RI flag, ZWJ, tag, VS16/VS15):
///
/// - A lone char keeps its own width (`©` = 1, `👍` = 2); a lone width-0 mark
///   (skin tone / combining) occupies one cell.
/// - A lone ZWJ (U+200D) is ignored: always zero cells.
/// - A multi-char sequence is one glyph: 2 cells, except text presentation
///   (VS15), a bare keycap without VS16, and a ZWJ sequence with a
///   text-presentation leading char stay 1.
/// - Every continuation char in a sequence is 0.
/// - The first variation selector locks the width (`▶+VS16+VS15` = 2,
///   `😐+VS15+VS16` = 1).
///
/// Returns one width per `char`, in char order, so callers can zip it with
/// `char_indices()`; [`crate::cell_width`] is single-char and cannot see a
/// following VS16/ZWJ.
///
/// Implements layer 2 (`w₂`) of the [width model](crate::_documentation::width_model).
///
/// # Examples
///
/// ```
/// use vtty_width::cell_widths;
///
/// # #[cfg(any(feature = "baked", feature = "icu"))]
/// # {
/// assert_eq!(cell_widths("ab👍"), vec![1, 1, 2]);
/// # }
/// ```
#[must_use]
pub fn cell_widths(text: &str) -> Vec<usize> {
    // The printable-ASCII fast path gives every char one cell.
    if Scanner::new().is_printable_ascii(text.as_bytes()) {
        return alloc::vec![1; text.len()];
    }
    let mut widths = Vec::with_capacity(text.len());
    WidthsIter::from_str(text).fill(&mut widths);
    widths
}

/// Returns [`cell_widths`] from already-decoded code points: the no-re-decode
/// path for callers that hold `u32` code points (the `transcoded` parser path).
///
/// # Examples
///
/// ```
/// use vtty_width::cell_widths_from_codepoints;
///
/// # #[cfg(any(feature = "baked", feature = "icu"))]
/// # {
/// assert_eq!(cell_widths_from_codepoints(&['a' as u32, '👍' as u32]), vec![1, 2]);
/// # }
/// ```
#[must_use]
pub fn cell_widths_from_codepoints(cps: &[u32]) -> Vec<usize> {
    let mut widths = Vec::with_capacity(cps.len());
    WidthsIter::from_codepoints(cps).fill(&mut widths);
    widths
}

/// Returns [`cell_widths`] from already-decoded `char`s.
#[must_use]
pub fn cell_widths_from_chars(chars: &[char]) -> Vec<usize> {
    let mut widths = Vec::with_capacity(chars.len());
    WidthsIter::from_chars(chars).fill(&mut widths);
    widths
}

/// Returns `(cell_width(c), standalone)` from one [`Properties`] lookup.
#[inline]
#[must_use]
pub fn width_and_standalone(c: char, next: Option<u32>) -> (Option<usize>, bool) {
    if c.is_ascii() {
        let control = c.is_ascii_control();
        return (if control { None } else { Some(1) }, !control);
    }
    // CJK/kana/fullwidth blocks are always width-2 standalone bases; skip the
    // composite lookup and the emoji lookahead (the dominant hot path).
    if let Some(w) = fast_width(c) {
        return (Some(w), true);
    }
    let p = Properties::get(c);
    let next_info = next.and_then(|cp| {
        if cp < 0x80 {
            None // ASCII never continues an emoji sequence
        } else {
            let c2 = char::from_u32(cp).unwrap_or(char::REPLACEMENT_CHARACTER);
            Some((cp, Properties::get(c2)))
        }
    });
    p.standalone(c, next_info)
}

/// Returns the total cell width of `text` in one allocation-free pass (sum of
/// `w₂`).
///
/// # Examples
///
/// ```
/// use vtty_width::cell_width_sum;
///
/// # #[cfg(any(feature = "baked", feature = "icu"))]
/// # {
/// assert_eq!(cell_width_sum("ab👍"), 4);
/// # }
/// ```
#[must_use]
pub fn cell_width_sum(text: &str) -> usize {
    // The printable-ASCII fast path gives every byte one cell.
    if Scanner::new().is_printable_ascii(text.as_bytes()) {
        return text.len();
    }
    WidthsIter::from_str(text).sum_remaining()
}

/// Returns the glyph advance snapped to the cell grid.
///
/// `>1.5` cells = 2, `>0` = 1, else 0.
///
/// # Examples
///
/// ```
/// use vtty_width::cell_advance;
///
/// assert_eq!(cell_advance(16.0, 8.0), 16.0);
/// assert_eq!(cell_advance(8.0, 8.0), 8.0);
/// assert_eq!(cell_advance(0.0, 8.0), 0.0);
/// ```
#[inline]
#[must_use]
pub const fn cell_advance(advance: f32, cell_w: f32) -> f32 {
    if advance > cell_w * 1.5 {
        2.0 * cell_w
    } else if advance > 0.0 {
        cell_w
    } else {
        0.0
    }
}

/// A `text` + per-char `widths` pair for column/byte/grapheme offset mapping.
///
/// [`cell_widths`] produces the widths; the methods then resolve a cell
/// column or byte offset to a char index, byte offset, or grapheme boundary.
///
/// # Examples
///
/// ```
/// use vtty_width::{TextWidths, cell_widths};
///
/// let text = "a泳b"; // 泳 is 2 cells
/// let widths = cell_widths(text);
/// let w = TextWidths::new(text, &widths);
/// assert_eq!(w.char_at(2), 1); // the wide char's tail maps to its lead
/// assert_eq!(w.byte_at(2), 1);
/// ```
#[derive(Copy, Clone, Debug)]
pub struct TextWidths<'a> {
    text: &'a str,
    widths: &'a [usize],
}

impl<'a> TextWidths<'a> {
    /// Pairs `text` with its per-char cell widths (see [`cell_widths`]).
    #[inline]
    pub fn new(text: &'a str, widths: &'a [usize]) -> Self {
        debug_assert_eq!(text.chars().count(), widths.len(), "widths must match the char count");
        Self { text, widths }
    }

    /// Returns the char index of the glyph starting at (or containing) `col`,
    /// or the number of chars past the last cell.
    #[inline]
    #[must_use]
    pub fn char_at(&self, col: usize) -> usize {
        self.find_char(|cell, w| w > 0 && col < cell + w)
    }

    /// Returns the char index of the first glyph at or past `col`, or the
    /// number of chars past the last cell.
    #[inline]
    #[must_use]
    pub fn char_ceil(&self, col: usize) -> usize {
        self.find_char(|cell, _| cell >= col)
    }

    /// Returns the char index one past the glyph ending at `col`, including
    /// its trailing zero-width continuations; the number of chars past the
    /// last cell.
    #[inline]
    #[must_use]
    pub fn char_end(&self, col: usize) -> usize {
        let i = self.find_char(|cell, w| w > 0 && cell + w >= col);
        if i == self.widths.len() {
            return i;
        }
        let mut end = i + 1;
        while end < self.widths.len() && self.widths[end] == 0 {
            end += 1;
        }
        end
    }

    /// Returns the byte offset of the glyph starting at (or containing) `col`,
    /// clamped to the text length.
    #[inline]
    #[must_use]
    pub fn byte_at(&self, col: usize) -> usize {
        self.find_byte(|i, _, cell, w| (w > 0 && col < cell + w).then_some(i))
    }

    /// Returns the byte offset of the glyph at or past `col`; a wide char's
    /// second cell returns the byte after it.
    #[inline]
    #[must_use]
    pub fn byte_ceil(&self, col: usize) -> usize {
        self.find_byte(|i, c, cell, w| {
            (w > 0 && col < cell + w).then(|| if col > cell { i + c.len_utf8() } else { i })
        })
    }

    /// Returns the byte offset just past the grapheme cluster containing
    /// `byte` (base plus trailing zero-width marks). Never crosses `\n`.
    #[inline]
    #[must_use]
    pub fn grapheme_end(&self, byte: usize) -> usize {
        self.grapheme_walk(byte, false)
    }

    /// Returns the byte offset just past the zero-width marks starting at
    /// `byte`, stopping at the first width>0 char or a newline.
    #[inline]
    #[must_use]
    pub fn grapheme_tail_end(&self, byte: usize) -> usize {
        self.grapheme_walk(byte, true)
    }

    /// Returns the index of the first char where `pred(cell, w)` holds, or
    /// `self.widths.len()`.
    #[inline]
    fn find_char(&self, mut pred: impl FnMut(usize, usize) -> bool) -> usize {
        let mut cell = 0;
        for (i, &w) in self.widths.iter().enumerate() {
            if pred(cell, w) {
                return i;
            }
            cell += w;
        }
        self.widths.len()
    }

    /// Returns the byte offset of the first char where `pred(i, c, cell, w)`
    /// returns `Some`, or `self.text.len()`.
    #[inline]
    fn find_byte(&self, mut pred: impl FnMut(usize, char, usize, usize) -> Option<usize>) -> usize {
        let mut cell = 0;
        for ((i, c), &w) in self.text.char_indices().zip(self.widths) {
            if let Some(r) = pred(i, c, cell, w) {
                return r;
            }
            cell += w;
        }
        self.text.len()
    }

    /// Returns the byte offset just past the grapheme cluster containing
    /// `byte` (base plus trailing zero-width marks). Never crosses `\n`.
    #[inline]
    fn grapheme_walk(&self, byte: usize, tail_only: bool) -> usize {
        let mut end = byte.min(self.text.len());
        for ((i, c), &w) in self.text.char_indices().zip(self.widths) {
            if i < byte {
                continue;
            }
            if c == '\n' {
                break;
            }
            if tail_only {
                if w == 0 {
                    end = i + c.len_utf8();
                } else {
                    break;
                }
            } else if w > 0 && i > byte {
                break;
            } else {
                end = i + c.len_utf8();
            }
        }
        end
    }

    /// Returns the largest prefix fitting in `avail` cells, as `(bytes, cells)`.
    ///
    /// A wide char that would overflow `avail` is not included (it moves to the
    /// next line), so the returned `cells` never exceeds `avail`.
    #[inline]
    #[must_use]
    pub fn prefix_fitting(&self, avail: usize) -> (usize, usize) {
        let mut cells = 0;
        let mut bytes = 0;
        for ((i, c), &w) in self.text.char_indices().zip(self.widths) {
            if cells + w > avail {
                break;
            }
            cells += w;
            bytes = i + c.len_utf8();
        }
        (bytes, cells)
    }
}

/// Returns the byte offset of the char starting at cell column `cell_col`
/// (floor; a wide char's second cell maps to its lead). Clamped to
/// `text.len()`.
///
/// # Examples
///
/// ```
/// use vtty_width::cell_col_byte_widths;
///
/// # #[cfg(any(feature = "baked", feature = "icu"))]
/// # {
/// assert_eq!(cell_col_byte_widths("a👍b", 2), 1); // wide tail maps to lead
/// assert_eq!(cell_col_byte_widths("a👍b", 3), 5);
/// # }
/// ```
#[must_use]
pub fn cell_col_byte_widths(text: &str, cell_col: usize) -> usize {
    // The printable-ASCII fast path gives one cell per byte with no width table.
    if Scanner::new().is_printable_ascii(text.as_bytes()) {
        return cell_col.min(text.len());
    }
    let mut cell = 0;
    for ((i, _), w) in text.char_indices().zip(WidthsIter::from_str(text)) {
        if w > 0 && cell_col < cell + w {
            return i;
        }
        cell += w;
    }
    text.len()
}
