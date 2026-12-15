// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! String-level cell width, built on [`crate::emoji`]. A private `Widths`
//! iterator merges emoji sequences through the UTS #51 DFA and yields one cell
//! width per char.

use alloc::vec::Vec;

use vtty_simd::{Scanner, decode_utf8_n};

use crate::emoji::{
    Run, Selector, finalize_lead, fresh_emoji_continues_from, is_emoji_starter_from, run_continues,
};
use crate::properties::{Gcb, Properties, category_from, cell_width_from, cjk_fast_width};

/// A char source for the width state machine.
///
/// UTF-8 bytes (decoded on the fly) or raw code points (indexed directly).
trait Source {
    /// Total length in source units (bytes or code points).
    fn len(&self) -> usize;
    /// Decodes the char at `pos`, returning `(char, unit_count)`.
    ///
    /// `1` for a code point, `1..=4` for a UTF-8 byte sequence.
    fn char_at(&self, pos: usize) -> Option<(char, usize)>;
    /// Counts of leading printable-ASCII non-keycap chars from `pos`.
    fn ascii_run(&self, pos: usize) -> usize;
}

struct Bytes<'a>(&'a [u8]);

impl Source for Bytes<'_> {
    #[inline]
    fn len(&self) -> usize {
        self.0.len()
    }
    #[inline]
    fn char_at(&self, pos: usize) -> Option<(char, usize)> {
        decode_at(self.0, pos)
    }
    #[inline]
    fn ascii_run(&self, pos: usize) -> usize {
        plain_ascii_run(&self.0[pos..])
    }
}

struct Codepoints<'a>(&'a [u32]);

impl Source for Codepoints<'_> {
    #[inline]
    fn len(&self) -> usize {
        self.0.len()
    }
    #[inline]
    fn char_at(&self, pos: usize) -> Option<(char, usize)> {
        self.0.get(pos).and_then(|&cp| char::from_u32(cp)).map(|c| (c, 1))
    }
    #[inline]
    fn ascii_run(&self, pos: usize) -> usize {
        let mut n = 0;
        while self.0.get(pos + n).is_some_and(|&cp| is_plain_ascii(cp)) {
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
struct Widths<S> {
    /// The char source (UTF-8 bytes or raw code points).
    src: S,
    /// Source-unit offset of the next unread char.
    pos: usize,
    /// Remaining printable-ASCII fast-path chars (each width 1).
    ascii: usize,
    /// A base glyph precedes the current position (lone-mark attach rule).
    has_base: bool,
    /// Hangul continuation bitmask.
    ///
    /// Bit 0 = V may follow (after L/LV/V), bit 1 = T may follow (after
    /// LV/V/LVT/T), per UAX #29 GB6/GB7/GB8.
    hangul: u8,
    /// The last width>0 base was a space (a space is not a visible base).
    space_base: bool,
    /// The open emoji run whose lead width is not yet finalized.
    run: Option<Run>,
    /// Pending lead width from a just-closed run.
    flush_lead: Option<usize>,
    /// Pending zero-width continuations from a just-closed run.
    flush_zeros: usize,
    /// Pending width of a plain (non-emoji, non-mark, non-Hangul) char.
    plain: Option<usize>,
}

impl<S: Source> Widths<S> {
    const fn new(src: S) -> Self {
        Self {
            src,
            pos: 0,
            ascii: 0,
            has_base: false,
            hangul: 0,
            space_base: false,
            run: None,
            flush_lead: None,
            flush_zeros: 0,
            plain: None,
        }
    }

    /// The char at `pos` (advancing past it). Only non-ASCII or control
    /// chars reach here; printable-ASCII runs take the fast path.
    #[inline]
    fn next_char(&mut self) -> Option<char> {
        let (c, n) = self.src.char_at(self.pos)?;
        self.pos += n;
        Some(c)
    }

    /// The char at `pos` without advancing it; the standalone-emoji lookahead.
    #[inline]
    fn peek_char(&self) -> Option<char> {
        self.src.char_at(self.pos).map(|(c, _)| c)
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

    /// Bulk-fill consecutive standalone bases, returning `true` if any were
    /// emitted; only valid in the clean state.
    fn fill_plain_run(&mut self, out: &mut Vec<usize>) -> bool {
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
            let p = Properties::get(c);
            let w1 = cell_width_from(p, c);
            let starter = is_emoji_starter_from(p, c);
            let w = match (w1, starter, p.gcb()) {
                // A standalone width-1/2 base is plain non-ASCII.
                (Some(w @ (1 | 2)), false, Gcb::Other) => w,
                // An emoji starter not followed by a continuation
                // (VS15/VS16/ZWJ/modifier/RI/tag).
                (Some(w @ (1 | 2)), true, _) => {
                    let standalone = match self.src.char_at(self.pos + len) {
                        None => true,
                        Some((c2, _)) => {
                            let p2 = Properties::get(c2);
                            !fresh_emoji_continues_from(p, c, p2, c2, p2.gcb())
                        }
                    };
                    if standalone {
                        w
                    } else {
                        break;
                    }
                }
                _ => break,
            };
            out.push(w);
            self.pos += len;
            n += 1;
        }
        if n == 0 {
            return false;
        }
        // The last char is a visible base, never a space (spaces are ASCII).
        self.has_base = true;
        self.hangul = 0;
        self.space_base = false;
        true
    }

    /// Emits a standalone width-1/2 base, buffering it behind a pending run when
    /// there is one. `None` means "buffered, keep looping".
    #[inline]
    fn emit_base(&mut self, w: usize) -> Option<usize> {
        match self.run.take() {
            None => {
                self.has_base = true;
                self.hangul = 0;
                self.space_base = false;
                Some(w)
            }
            Some(r) => {
                self.flush_lead = Some(finalize_lead(
                    &r,
                    &mut self.has_base,
                    &mut self.hangul,
                    &mut self.space_base,
                    false,
                ));
                self.flush_zeros = r.len() - 1;
                self.has_base = true;
                self.hangul = 0;
                self.space_base = false;
                self.plain = Some(w);
                None
            }
        }
    }
}

impl<S: Source> Iterator for Widths<S> {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        loop {
            // The printable-ASCII fast path gives every char one cell.
            if self.ascii > 0 {
                self.ascii -= 1;
                self.pos += 1;
                return Some(1);
            }
            // Flush a just-closed run (its lead width, then its zero-width continuations)
            // continuations.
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
                    self.flush_lead = Some(finalize_lead(
                        &r,
                        &mut self.has_base,
                        &mut self.hangul,
                        &mut self.space_base,
                        false,
                    ));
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
                    self.flush_lead = Some(finalize_lead(
                        &r,
                        &mut self.has_base,
                        &mut self.hangul,
                        &mut self.space_base,
                        false, // an ASCII char is never a mark
                    ));
                    self.flush_zeros = r.len() - 1;
                    continue; // drain the flush, then take the ASCII run
                }
                let space = matches!(
                    self.src.char_at(self.pos + ascii_run - 1),
                    Some((c, _)) if c == ' '
                );
                self.ascii = ascii_run;
                self.has_base = true;
                self.hangul = 0;
                self.space_base = space;
                continue;
            }

            // Non-ASCII or control char.
            let c = self.next_char()?;
            let p = Properties::get(c);

            // For a pending emoji run, check the continuation (the rare DFA path).
            if self.run.is_some() {
                let cat = category_from(p, c);
                let next_is_vs15 = self.peek_char() == Some('\u{FE0E}');
                if let Some(r) = &mut self.run
                    && run_continues(r, c, cat, p.gcb(), next_is_vs15)
                {
                    r.push(cat);
                    continue;
                }
            }

            let w1 = cell_width_from(p, c);
            let starter = is_emoji_starter_from(p, c);
            // A fixed-width base (a plain non-ASCII char, or a standalone emoji
            // starter with no continuation) emits directly, skipping the DFA.
            let fixed = match (w1, starter, p.gcb()) {
                (Some(w @ (1 | 2)), false, Gcb::Other) => Some(w),
                (Some(w @ (1 | 2)), true, _) => {
                    let standalone = match self.peek_char() {
                        None => true,
                        Some(c2) => {
                            let p2 = Properties::get(c2);
                            !fresh_emoji_continues_from(p, c, p2, c2, p2.gcb())
                        }
                    };
                    standalone.then_some(w)
                }
                _ => None,
            };
            if let Some(w) = fixed {
                match self.emit_base(w) {
                    Some(w) => return Some(w),
                    None => continue,
                }
            }

            // `c` starts a new run; close the previous one, then open the new. A mark
            // followed by another must stand alone so the second has a base.
            let cat = category_from(p, c);
            let followed_by_mark = Selector::from_char(c).is_none() && w1 == Some(0);
            if let Some(r) = self.run.take() {
                self.flush_lead = Some(finalize_lead(
                    &r,
                    &mut self.has_base,
                    &mut self.hangul,
                    &mut self.space_base,
                    followed_by_mark,
                ));
                self.flush_zeros = r.len() - 1;
            }
            self.run =
                Some(Run::start(c, cat, w1.unwrap_or(0), p.is_emoji_presentation(), p.gcb()));
        }
    }
}

/// Whether a printable-ASCII char is a plain base rather than a keycap base
/// (`#`, `*`, `0..=9`), which starts a keycap sequence and must go through the
/// DFA.
#[inline]
const fn is_plain_ascii(cp: u32) -> bool {
    matches!(cp, 0x20..=0x7e) && !matches!(cp, 0x30..=0x39 | 0x23 | 0x2a)
}

/// Number of leading printable-ASCII bytes that are not keycap bases.
#[inline]
fn plain_ascii_run(bytes: &[u8]) -> usize {
    Scanner::new().first_non_plain_ascii(bytes)
}

/// Decodes one UTF-8 char at `pos` into `(char, byte_len)`. The input is a
/// valid `&str`, so the manual decode needs no validation.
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
/// Spec: layer 2 (`w₂`) of the [width model](crate::_documentation::width_model).
///
/// # Examples
///
/// ```
/// use vtty_width::cell_widths;
///
/// assert_eq!(cell_widths("ab👍"), vec![1, 1, 2]);
/// ```
#[must_use]
pub fn cell_widths(text: &str) -> Vec<usize> {
    let mut widths = Vec::with_capacity(text.len());
    Widths::new(Bytes(text.as_bytes())).fill(&mut widths);
    widths
}

/// [`cell_widths`] from already-decoded code points: the no-re-decode path
/// for callers that hold `u32` code points (the `transcoded` parser path).
///
/// # Examples
///
/// ```
/// use vtty_width::cell_widths_from_codepoints;
///
/// assert_eq!(cell_widths_from_codepoints(&['a' as u32, '👍' as u32]), vec![1, 2]);
/// ```
#[must_use]
pub fn cell_widths_from_codepoints(cps: &[u32]) -> Vec<usize> {
    let mut widths = Vec::with_capacity(cps.len());
    Widths::new(Codepoints(cps)).fill(&mut widths);
    widths
}

/// The single-lookup print handoff.
///
/// `(cell_width(c), standalone)` from one [`Properties`] lookup.
#[must_use]
#[inline]
pub fn width_and_standalone(c: char, next: Option<u32>) -> (Option<usize>, bool) {
    if c.is_ascii() {
        return (if c.is_ascii_control() { None } else { Some(1) }, !c.is_ascii_control());
    }
    // CJK/kana/fullwidth blocks are always width-2 standalone bases; skip the
    // composite lookup and the emoji lookahead (the dominant hot path).
    if let Some(w) = cjk_fast_width(c) {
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
    width_and_standalone_with(c, p, next_info)
}

/// [`width_and_standalone`] for an already-looked-up [`Properties`]; `next`
/// carries the lookahead code point + its properties.
#[must_use]
#[inline]
pub fn width_and_standalone_with(
    c: char,
    p: Properties,
    next: Option<(u32, Properties)>,
) -> (Option<usize>, bool) {
    let w = cell_width_from(p, c);
    let standalone = matches!(w, Some(1) | Some(2))
        && (if is_emoji_starter_from(p, c) {
            // An emoji starter is standalone iff the next char does not continue
            // it (VS16/VS15/ZWJ/modifier/RI/tag).
            match next {
                None => true,
                Some((cp2, _)) if cp2 < 0x80 => true,
                Some((cp2, p2)) => {
                    let c2 = char::from_u32(cp2).unwrap_or(char::REPLACEMENT_CHARACTER);
                    !fresh_emoji_continues_from(p, c, p2, c2, p2.gcb())
                }
            }
        } else {
            // A plain base never merges only when its GCB is Other (not a
            // Jamo, mark, or other sequence category).
            p.gcb() == Gcb::Other
        });
    (w, standalone)
}

/// Total cell width of `text` in one allocation-free pass (sum of `w₂`).
///
/// # Examples
///
/// ```
/// use vtty_width::cell_width_sum;
///
/// assert_eq!(cell_width_sum("ab👍"), 4);
/// ```
#[must_use]
pub fn cell_width_sum(text: &str) -> usize {
    // The printable-ASCII fast path gives every byte one cell.
    if Scanner::new().is_printable_ascii(text.as_bytes()) {
        return text.len();
    }
    Widths::new(Bytes(text.as_bytes())).sum()
}

/// Snaps a glyph advance to the cell grid.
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

/// Index of the first char where `pred(cell, w)` holds, or `widths.len()`.
#[inline]
fn find_char(widths: &[usize], mut pred: impl FnMut(usize, usize) -> bool) -> usize {
    let mut cell = 0;
    for (i, &w) in widths.iter().enumerate() {
        if pred(cell, w) {
            return i;
        }
        cell += w;
    }
    widths.len()
}

/// Char index of the glyph starting at (or containing) `col` (floor).
/// `widths.len()` past the last cell.
///
/// # Examples
///
/// ```
/// use vtty_width::cell_col_char_from_widths;
///
/// let widths = [1, 2, 1]; // "a👍b"
/// assert_eq!(cell_col_char_from_widths(&widths, 0), 0);
/// assert_eq!(cell_col_char_from_widths(&widths, 2), 1); // wide tail maps to lead
/// ```
#[inline]
#[must_use]
pub fn cell_col_char_from_widths(widths: &[usize], col: usize) -> usize {
    find_char(widths, |cell, w| w > 0 && col < cell + w)
}

/// Char index of the first glyph at or past `col` (ceil). `widths.len()`
/// past the last cell.
#[inline]
#[must_use]
pub fn cell_col_char_ceil_from_widths(widths: &[usize], col: usize) -> usize {
    find_char(widths, |cell, _| cell >= col)
}

/// Char index one past the glyph ending at `col`, including trailing
/// zero-width continuations. `widths.len()` past the last cell.
#[inline]
#[must_use]
pub fn cell_col_char_end_from_widths(widths: &[usize], col: usize) -> usize {
    let i = find_char(widths, |cell, w| w > 0 && cell + w >= col);
    if i == widths.len() {
        return i;
    }
    let mut end = i + 1;
    while end < widths.len() && widths[end] == 0 {
        end += 1;
    }
    end
}

/// Byte offset of the first char where `pred(i, c, cell, w)` returns `Some`,
/// or `text.len()`.
#[inline]
fn find_byte(
    text: &str,
    widths: impl Iterator<Item = usize>,
    mut pred: impl FnMut(usize, char, usize, usize) -> Option<usize>,
) -> usize {
    let mut cell = 0;
    for ((i, c), w) in text.char_indices().zip(widths) {
        if let Some(r) = pred(i, c, cell, w) {
            return r;
        }
        cell += w;
    }
    text.len()
}

/// Byte offset of the char starting at cell column `cell_col` (floor; a wide
/// char's second cell maps to its lead). Clamped to `text.len()`.
///
/// # Examples
///
/// ```
/// use vtty_width::cell_col_byte_widths;
///
/// assert_eq!(cell_col_byte_widths("a👍b", 2), 1); // wide tail maps to lead
/// assert_eq!(cell_col_byte_widths("a👍b", 3), 5);
/// ```
#[must_use]
pub fn cell_col_byte_widths(text: &str, cell_col: usize) -> usize {
    // The printable-ASCII fast path gives one cell per byte with no width table.
    if Scanner::new().is_printable_ascii(text.as_bytes()) {
        return cell_col.min(text.len());
    }
    find_byte(text, Widths::new(Bytes(text.as_bytes())), |i, _, cell, w| {
        (w > 0 && cell_col < cell + w).then_some(i)
    })
}

/// Byte offset of the glyph starting at (or containing) `cell_col`, walking
/// precomputed `widths` (floor). Clamped to `text.len()`.
#[must_use]
#[inline]
pub fn cell_col_byte_from_widths(text: &str, widths: &[usize], cell_col: usize) -> usize {
    find_byte(text, widths.iter().copied(), |i, _, cell, w| {
        (w > 0 && cell_col < cell + w).then_some(i)
    })
}

/// Byte offset of the glyph at or past `cell_col` (ceil); a wide char's
/// second cell returns the byte after it.
#[must_use]
#[inline]
pub fn cell_col_byte_ceil_from_widths(text: &str, widths: &[usize], cell_col: usize) -> usize {
    find_byte(text, widths.iter().copied(), |i, c, cell, w| {
        (w > 0 && cell_col < cell + w).then(|| if cell_col > cell { i + c.len_utf8() } else { i })
    })
}

/// The byte offset (into `text`) just past the grapheme cluster containing
/// `byte` (base + trailing zero-width marks). Never crosses `\n`.
///
/// # Examples
///
/// ```
/// use vtty_width::grapheme_end_from_widths;
///
/// assert_eq!(grapheme_end_from_widths("e\u{301}", &[1, 0], 0), 3);
/// ```
#[must_use]
#[inline]
pub fn grapheme_end_from_widths(text: &str, widths: &[usize], byte: usize) -> usize {
    grapheme_walk(text, widths, byte, false)
}

/// Byte offset just past the zero-width marks starting at `byte`, stopping at
/// the first width>0 char or a newline.
#[must_use]
#[inline]
pub fn grapheme_tail_end_from_widths(text: &str, widths: &[usize], byte: usize) -> usize {
    grapheme_walk(text, widths, byte, true)
}

#[inline]
fn grapheme_walk(text: &str, widths: &[usize], byte: usize, tail_only: bool) -> usize {
    let mut end = byte;
    for ((i, c), &w) in text.char_indices().zip(widths) {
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
