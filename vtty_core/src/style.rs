// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Shared style types (cursor shape, underline style, SGR flags). SGR follows
//! ECMA-48 (EK-VT520-RM §5).

use smallvec::SmallVec;

use crate::event::param_colon_sep;

bitflags::bitflags! {
    /// SGR attribute flags, the stored ones in SGR-code order.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct SgrFlags: u16 {
        /// SGR 1 bold.
        const BOLD = 1 << 0;
        /// SGR 2 faint.
        const FAINT = 1 << 1;
        /// SGR 3 italic.
        const ITALIC = 1 << 2;
        /// SGR 4 underline.
        const UNDERLINE = 1 << 3;
        /// SGR 5 slow blink.
        const BLINK = 1 << 4;
        /// SGR 7 inverse video.
        const INVERSE = 1 << 5;
        /// SGR 8 invisible.
        const INVISIBLE = 1 << 6;
        /// SGR 9 strikethrough.
        const STRIKETHROUGH = 1 << 7;
        /// SGR 53 overline.
        const OVERLINE = 1 << 8;
        /// SGR 6 rapid blink (parse-only; screens store it as [`Self::BLINK`]).
        const BLINK_RAPID = 1 << 9;
        /// Marks an SGR "reset" code during parsing.
        ///
        /// A reset clears the carried flags rather than setting them; the mark
        /// is stripped before flags reach state.
        const RESET = 1 << 10;
    }
}

impl SgrFlags {
    /// No attributes set, the default SGR state.
    pub const DEFAULT: Self = Self::empty();

    /// The decoration subset carried on a span/cell ([`StyleFlags`]).
    #[inline]
    #[must_use]
    pub const fn decorations(self) -> StyleFlags {
        let mut d = StyleFlags::empty();
        if self.contains(Self::BOLD) {
            d = d.union(StyleFlags::BOLD);
        }
        if self.contains(Self::ITALIC) {
            d = d.union(StyleFlags::ITALIC);
        }
        if self.contains(Self::UNDERLINE) {
            d = d.union(StyleFlags::UNDERLINE);
        }
        if self.contains(Self::STRIKETHROUGH) {
            d = d.union(StyleFlags::STRIKETHROUGH);
        }
        if self.contains(Self::OVERLINE) {
            d = d.union(StyleFlags::OVERLINE);
        }
        d
    }
}

impl From<i32> for SgrFlags {
    #[inline]
    fn from(code: i32) -> Self {
        Self::from_code(code)
    }
}

impl SgrFlags {
    /// The flags an SGR code affects; "reset" codes carry [`SgrFlags::RESET`]
    /// so the caller can tell clear from set.
    #[inline]
    pub const fn from_code(code: i32) -> Self {
        match code {
            1 => Self::BOLD,
            2 => Self::FAINT,
            3 => Self::ITALIC,
            4 | 21 => Self::UNDERLINE,
            5 => Self::BLINK,
            6 => Self::BLINK_RAPID,
            7 => Self::INVERSE,
            8 => Self::INVISIBLE,
            9 => Self::STRIKETHROUGH,
            53 => Self::OVERLINE,
            // Reset codes are the flags to clear, marked with RESET.
            22 => Self::BOLD.union(Self::FAINT).union(Self::RESET),
            23 => Self::ITALIC.union(Self::RESET),
            24 => Self::UNDERLINE.union(Self::RESET),
            25 => Self::BLINK.union(Self::BLINK_RAPID).union(Self::RESET),
            27 => Self::INVERSE.union(Self::RESET),
            28 => Self::INVISIBLE.union(Self::RESET),
            29 => Self::STRIKETHROUGH.union(Self::RESET),
            55 => Self::OVERLINE.union(Self::RESET),
            _ => Self::DEFAULT,
        }
    }
}

bitflags::bitflags! {
    /// The SGR decorations a screen stores per cell, in SGR-code order.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct StyleFlags: u8 {
        /// SGR 1 bold.
        const BOLD = 1 << 0;
        /// SGR 3 italic.
        const ITALIC = 1 << 1;
        /// SGR 4 underline.
        const UNDERLINE = 1 << 2;
        /// SGR 9 strikethrough.
        const STRIKETHROUGH = 1 << 3;
        /// SGR 53 overline.
        const OVERLINE = 1 << 4;
    }
}

/// SGR underline style (`4:0..5` / SGR 21).
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
#[non_exhaustive]
pub enum UnderlineStyle {
    /// SGR 24 / 4:0 no underline.
    #[default]
    None = 0,
    /// SGR 4 / 4:1 single.
    Single = 1,
    /// SGR 21 / 4:2 double.
    Double = 2,
    /// SGR 4:3 curly.
    Curly = 3,
    /// SGR 4:4 dotted.
    Dotted = 4,
    /// SGR 4:5 dashed.
    Dashed = 5,
}

impl From<u8> for UnderlineStyle {
    /// SGR `4:<n>` decoder; unknown is [`Self::Single`].
    #[inline]
    fn from(v: u8) -> Self {
        Self::from_sgr(v)
    }
}

impl UnderlineStyle {
    /// SGR `4:<n>` decoder; unknown is [`Self::Single`].
    #[inline]
    pub const fn from_sgr(v: u8) -> Self {
        match v {
            0 => Self::None,
            2 => Self::Double,
            3 => Self::Curly,
            4 => Self::Dotted,
            5 => Self::Dashed,
            _ => Self::Single,
        }
    }

    /// Stored-byte decoder; out-of-range is [`Self::None`].
    #[inline]
    pub const fn from_stored(v: u8) -> Self {
        match v {
            1 => Self::Single,
            2 => Self::Double,
            3 => Self::Curly,
            4 => Self::Dotted,
            5 => Self::Dashed,
            _ => Self::None,
        }
    }
}

/// DECSCUSR cursor shape (`CSI Ps SP q`).
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum CursorStyle {
    /// DECSCUSR 0 / DECTCEM off no cursor.
    #[default]
    None = 0,
    /// DECSCUSR 1-2 solid block.
    Block = 1,
    /// DECSCUSR 3-4 horizontal underline.
    Underline = 2,
    /// DECSCUSR 5-6 vertical bar (I-beam).
    Bar = 3,
}

impl CursorStyle {
    /// Parses a cursor-style name ("block"/"bar"/"underline"/"none"). Unknown
    /// maps to `Bar`.
    pub fn parse(name: &str) -> Self {
        let s = name.trim();
        if s.eq_ignore_ascii_case("block") {
            return Self::Block;
        }
        if s.eq_ignore_ascii_case("underline") || s.eq_ignore_ascii_case("underscore") {
            return Self::Underline;
        }
        if s.eq_ignore_ascii_case("none")
            || s.eq_ignore_ascii_case("off")
            || s.eq_ignore_ascii_case("hidden")
        {
            return Self::None;
        }
        // "bar"/"beam"/"vertical"
        Self::Bar
    }

    /// Maps a DECSCUSR parameter to a shape; unsupported codes map to
    /// [`Self::None`] (the caller leaves the cursor style unchanged).
    #[inline]
    pub const fn from_decscusr(param: i32) -> Self {
        match param {
            0..=2 => Self::Block,
            3 | 4 => Self::Underline,
            5 | 6 => Self::Bar,
            _ => Self::None,
        }
    }

    /// Maps an `OSC 50` `CursorShape=N` parameter (0 = block, 1 = beam,
    /// 2 = underline); unsupported codes map to `None`.
    #[inline]
    pub const fn from_osc(param: i32) -> Self {
        match param {
            0 => Self::Block,
            1 => Self::Bar,
            2 => Self::Underline,
            _ => Self::None,
        }
    }

    /// The DECSCUSR code for a shape and blink flag; odd codes blink, 0 is the
    /// default block.
    #[inline]
    #[must_use]
    pub const fn to_decscusr(self, blink: bool) -> u8 {
        match (self, blink) {
            (Self::Block, true) => 1,
            (Self::Block, false) => 2,
            (Self::Underline, true) => 3,
            (Self::Underline, false) => 4,
            (Self::Bar, true) => 5,
            (Self::Bar, false) => 6,
            _ => 0,
        }
    }

    /// The DECSCUSR blink flag implied by a shape parameter; unsupported codes
    /// are `None`.
    #[inline]
    pub const fn decscusr_blink(param: i32) -> Option<bool> {
        Some(match param {
            1 | 3 | 5 => true,
            0 | 2 | 4 | 6 => false,
            _ => return None,
        })
    }
}

/// An unresolved SGR color (before palette interning).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColorSpec {
    /// 39/49: restore the default fg/bg.
    Default,
    /// 30..=37 / 90..=97 / 40..=47 / 100..=107: the direct ANSI codes.
    /// Under bold, 30..=37 may render as the bright 90..=97 range (legacy).
    Ansi(u16),
    /// `38;5;n` / `48;5;n` / `58;5;n`: the extended indexed color (already
    /// clamped to 0..=255).
    Indexed(u16),
    /// `38;2;r;g;b` etc.: truecolor, packed `0xRRGGBBAA`.
    Rgb(u32),
}

impl ColorSpec {
    /// Pack a truecolor triplet into an opaque RGB color (`0xRRGGBBFF`).
    #[inline]
    pub const fn rgb(r: i32, g: i32, b: i32) -> Self {
        Self::Rgb(crate::rgb_to_u32(r, g, b))
    }

    /// Clamps an indexed color to the 256-color table.
    #[inline]
    pub const fn indexed(n: i32) -> Self {
        Self::Indexed(crate::ColorId::from_index(n).index())
    }
}

/// A single parsed SGR effect, in sequence order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SgrEffect {
    /// 0: reset all attributes and colors.
    Reset,
    /// Turn attribute flags on (bold/faint/…).
    Set(SgrFlags),
    /// Turn attribute flags off.
    Clear(SgrFlags),
    /// 4 / 4:n / 21: set the underline style (`None` clears it).
    Underline(UnderlineStyle),
    /// 30..=37 / 39 / 38;… / 90..=97: foreground.
    Fg(ColorSpec),
    /// 40..=47 / 49 / 48;… / 100..=107: background.
    Bg(ColorSpec),
    /// 58;…: underline color.
    UnderlineColor(ColorSpec),
    /// 59: clear the underline color.
    ClearUnderlineColor,
}

/// A raw SGR (`CSI … m`) attribute sequence.
///
/// The parameter values plus the colon-separator bitfield (bit `i` =
/// parameter `i` followed by `:`).
///
/// Params are inline-allocated, so the common one-to-eight param SGR sequence
/// never touches the heap.
///
/// # Examples
///
/// Raw params are usually turned into [`SgrEffect`]s with the
/// [`single_effect`] or [`parse_effects`] fast paths:
///
/// ```
/// use vtty_core::{single_effect, SgrEffect, SgrFlags};
///
/// // SGR 1 = bold:
/// assert_eq!(
///     single_effect(&[1], 0),
///     Some(SgrEffect::Set(SgrFlags::BOLD)),
/// );
/// // SGR 0 = reset:
/// assert_eq!(single_effect(&[0], 0), Some(SgrEffect::Reset));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sgr {
    /// The SGR parameter values.
    pub params: SmallVec<i32, 8>,
    /// Bit `i` is set when parameter `i` was followed by a colon.
    pub sep: u16,
}

impl Sgr {
    /// Builds an SGR sequence from raw CSI dispatch parts.
    pub const fn new(params: SmallVec<i32, 8>, sep: u16) -> Self {
        Self { params, sep }
    }

    /// Appends the canonical `CSI … m` sequence to `out`, honouring the
    /// colon-separator bitfield.
    pub fn write_bytes<const N: usize>(&self, out: &mut SmallVec<u8, N>) {
        out.extend_from_slice_copy(b"\x1b[");
        for (i, p) in self.params.iter().enumerate() {
            if i > 0 {
                let colon = i - 1 < 16 && self.sep & (1_u16 << (i - 1)) != 0;
                out.push(if colon { b':' } else { b';' });
            }
            crate::event::push_param(out, *p);
        }
        out.push(b'm');
    }
}

/// Parses an SGR sequence into `out`, which the caller reuses. Colors stay
/// unresolved [`ColorSpec`]s for the consumer's palette.
pub fn parse_effects(params: &[i32], sep: u16, out: &mut SmallVec<SgrEffect, 8>) {
    out.extend(Effects::new(params, sep));
}

/// A cursor over the [`SgrEffect`]s of an SGR sequence, one decoded per
/// `next()`. Sinks apply each effect as it is decoded; [`parse_effects`] is
/// the collecting form.
#[derive(Debug, Clone)]
pub struct Effects<'a> {
    params: &'a [i32],
    sep: u16,
    i: usize,
}

impl<'a> Effects<'a> {
    /// A cursor over `params`; `sep` is the colon-separator bitfield.
    #[must_use]
    pub const fn new(params: &'a [i32], sep: u16) -> Self {
        Self { params, sep, i: 0 }
    }
}

impl Iterator for Effects<'_> {
    type Item = SgrEffect;

    #[inline]
    fn next(&mut self) -> Option<SgrEffect> {
        // `CSI m` with no parameters is a reset, not an empty sequence.
        if self.params.is_empty() {
            let first = self.i == 0;
            self.i = 1;
            return first.then_some(SgrEffect::Reset);
        }
        while let Some(&code) = self.params.get(self.i) {
            let i = self.i;
            self.i += 1;
            match code {
                // `4:0..5` is the colon-separated underline style; plain `4`
                // is single underline.
                4 => {
                    let sub = if param_colon_sep(self.sep, i) {
                        // Consume the sub-parameter slot whether or not it is
                        // present (`4:` alone is still single underline).
                        let sub = self.params.get(self.i).copied();
                        if self.i < self.params.len() {
                            self.i += 1;
                        }
                        sub
                    } else {
                        None
                    }
                    .map(|s| UnderlineStyle::from(s as u8));
                    return Some(SgrEffect::Underline(sub.unwrap_or(UnderlineStyle::Single)));
                }
                // The extended colors (38/48/58), the multi-param forms.
                38 | 48 | 58 => match parse_extended(self.params, self.sep, i) {
                    Some((c, skip)) => {
                        self.i += skip;
                        return Some(extended_effect(code, c));
                    }
                    None => {
                        // Skip any remaining colon-separated subparameters (e.g.
                        // `38:3:...`) so they are not misinterpreted as standalone
                        // SGR codes.
                        while self.i < self.params.len() && param_colon_sep(self.sep, self.i - 1) {
                            self.i += 1;
                        }
                    }
                },
                // Everything else uses the single-code mapping.
                _ => {
                    if let Some(effect) = single_code(code) {
                        return Some(effect);
                    }
                }
            }
        }
        None
    }
}

/// The common single-color / single-attribute forms, avoiding the effects
/// `SmallVec`; `None` falls back to [`parse_effects`].
#[inline]
pub const fn single_effect(params: &[i32], sep: u16) -> Option<SgrEffect> {
    if sep == 0 {
        let effect = match *params {
            [] => SgrEffect::Reset,
            [code] => return single_code(code),
            [code @ (38 | 48 | 58), 5, n] => extended_effect(code, ColorSpec::indexed(n)),
            [code @ (38 | 48 | 58), 2, r, g, b] => extended_effect(code, ColorSpec::rgb(r, g, b)),
            _ => return None,
        };
        return Some(effect);
    }

    // Colon-separated subparameters (ITU T.416 / Kitty): `4:3`, `38:5:n`,
    // `38:2:r:g:b`, `38:2::r:g:b`.
    let effect = match *params {
        [4, style] => SgrEffect::Underline(UnderlineStyle::from_sgr(style as u8)),
        [code @ (38 | 48 | 58), 5, n] => extended_effect(code, ColorSpec::indexed(n)),
        [code @ (38 | 48 | 58), 2, _, r, g, b] | [code @ (38 | 48 | 58), 2, r, g, b] => {
            extended_effect(code, ColorSpec::rgb(r, g, b))
        }
        _ => return None,
    };
    Some(effect)
}

/// The two-parameter form (`1;31`, `0;39`, `7;44`) where neither code is an
/// extended color: `None` falls back to [`Effects`].
#[inline]
pub const fn two_simple_effects(params: &[i32], sep: u16) -> Option<(SgrEffect, SgrEffect)> {
    if sep != 0 {
        return None;
    }
    let [a, b] = *params else { return None };
    match (single_code(a), single_code(b)) {
        (Some(a), Some(b)) => Some((a, b)),
        _ => None,
    }
}

/// The SGR effect for an extended color code (`38` fg / `48` bg / `58`
/// underline).
#[inline]
const fn extended_effect(code: i32, spec: ColorSpec) -> SgrEffect {
    match code {
        38 => SgrEffect::Fg(spec),
        48 => SgrEffect::Bg(spec),
        _ => SgrEffect::UnderlineColor(spec),
    }
}

/// The effect of a single SGR attribute code.
#[inline]
pub const fn single_code(code: i32) -> Option<SgrEffect> {
    let value = match code {
        // `-2` (a `;`-empty) and `0` are resets in SGR; `-1` (trailing or colon
        // empty) is not, and the callers ignore it.
        0 | -2 => SgrEffect::Reset,
        4 => SgrEffect::Underline(UnderlineStyle::Single),
        21 => SgrEffect::Underline(UnderlineStyle::Double),
        30..=37 => SgrEffect::Fg(ColorSpec::Ansi((code - 30) as u16)),
        39 => SgrEffect::Fg(ColorSpec::Default),
        40..=47 => SgrEffect::Bg(ColorSpec::Ansi((code - 40) as u16)),
        49 => SgrEffect::Bg(ColorSpec::Default),
        59 => SgrEffect::ClearUnderlineColor,
        90..=97 => SgrEffect::Fg(ColorSpec::Ansi((code - 90 + 8) as u16)),
        100..=107 => SgrEffect::Bg(ColorSpec::Ansi((code - 100 + 8) as u16)),
        _ => {
            let mut flags = SgrFlags::from_code(code);
            if flags.is_empty() {
                return None;
            }
            if flags.contains(SgrFlags::RESET) {
                flags = flags.difference(SgrFlags::RESET);
                SgrEffect::Clear(flags)
            } else {
                SgrEffect::Set(flags)
            }
        }
    };
    Some(value)
}

/// Parses an extended color (38/48/58).
///
/// `X;5;n` / `X;2;r;g;b` and the colon forms `X:5:n`, `X:2:r:g:b`,
/// `X:2:cs:r:g:b` / `X:2::r:g:b` (the colorspace is skipped, since xterm
/// reads the triplet as RGB rather than CMY). Returns `(spec, skip)` where
/// `skip` is the number of params AFTER `i` consumed (so the caller does `i
/// += skip`).
#[inline]
pub const fn parse_extended(params: &[i32], sep: u16, i: usize) -> Option<(ColorSpec, usize)> {
    let Some((_, tail)) = params.split_at_checked(i + 1) else {
        return None;
    };
    let colon = param_colon_sep(sep, i);
    // A colon after the `g` slot (`i + 4`) marks the 6-param colorspace form (`X:2:cs:r:g:b`).
    let has_cs = colon && param_colon_sep(sep, i + 4);
    match *tail {
        // `X;5;n` / `X:5:n`: indexed color, clamped to the 256-color table.
        [5, n, ..] => Some((ColorSpec::indexed(n), 2)),
        // `X:2:cs:r:g:b` / `X:2::r:g:b`: truecolor with a colorspace slot;
        // the colorspace is skipped (xterm reads the triplet as RGB).
        [2, _cs, r, g, b, ..] if has_cs => Some((ColorSpec::rgb(r, g, b), 5)),
        // `X;2;r;g;b` / `X:2:r:g:b`: plain truecolor.
        [2, r, g, b, ..] if !has_cs => Some((ColorSpec::rgb(r, g, b), 4)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pre-cursor loop, used as the parity oracle for [`Effects`].
    fn oracle(params: &[i32], sep: u16) -> SmallVec<SgrEffect, 8> {
        let mut out = SmallVec::new();
        match params {
            [] => {
                out.push(SgrEffect::Reset);
                return out;
            }
            [code] => {
                out.extend(single_code(*code));
                return out;
            }
            _ => {}
        }
        let mut iter = params.iter().enumerate().peekable();
        while let Some((i, &code)) = iter.next() {
            match code {
                4 => {
                    let style = if param_colon_sep(sep, i) {
                        iter.next().map(|(_, &s)| UnderlineStyle::from(s as u8))
                    } else {
                        None
                    }
                    .unwrap_or(UnderlineStyle::Single);
                    out.push(SgrEffect::Underline(style));
                }
                38 | 48 | 58 => {
                    let Some((c, skip)) = parse_extended(params, sep, i) else {
                        // Skip colon-separated subparameters (matches the cursor).
                        while iter.peek().is_some_and(|&(j, _)| param_colon_sep(sep, j - 1)) {
                            iter.next();
                        }
                        continue;
                    };
                    out.push(extended_effect(code, c));
                    for _ in 0..skip {
                        iter.next();
                    }
                }
                _ => {
                    if let Some(style) = single_code(code) {
                        out.push(style);
                    }
                }
            }
        }
        out
    }

    /// Every vector the cursor yields must equal the oracle's, so the rewrite
    /// cannot change what a sink sees.
    #[test]
    fn effects_cursor_matches_oracle() {
        const CODES: &[i32] = &[
            0, 1, 2, 4, 5, 7, 21, 22, 23, 24, 25, 29, 30, 31, 38, 39, 40, 44, 48, 49, 58, 59, 90,
            107, -1, -2, 255,
        ];
        const SEPS: &[u16] = &[0, 0b1, 0b11, 0b101, 0b10001, 0b100010, 0b11111];

        let mut params: SmallVec<i32, 8> = SmallVec::new();
        let check = |params: &[i32]| {
            for &sep in SEPS {
                let got: SmallVec<SgrEffect, 8> = Effects::new(params, sep).collect();
                assert_eq!(got, oracle(params, sep), "params {params:?} sep {sep:#b}");
            }
        };

        // The fast paths must agree with the cursor wherever they answer.
        let fast = |params: &[i32]| -> Option<SmallVec<SgrEffect, 8>> {
            if let Some(e) = single_effect(params, 0) {
                return Some(SmallVec::from([e]));
            }
            two_simple_effects(params, 0).map(|(a, b)| SmallVec::from([a, b]))
        };

        check(&[]);
        for &a in CODES {
            check(&[a]);
            for &b in CODES {
                params.clear();
                params.extend([a, b]);
                check(&params);
                for &c in CODES {
                    params.clear();
                    params.extend([a, b, c]);
                    check(&params);
                }
            }
        }

        for &a in CODES {
            for &b in CODES {
                for c in [0_i32, 1, 31, 44, -1] {
                    let params = [a, b, c];
                    if let Some(fast) = fast(&params) {
                        let got: SmallVec<SgrEffect, 8> = Effects::new(&params, 0).collect();
                        assert_eq!(fast, got, "fast path disagrees on {params:?}");
                    }
                }
            }
        }

        // Longer vectors from a deterministic generator, where the extended
        // colors and their skip counts appear in every position.
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 33) as usize
        };
        for _ in 0..20_000 {
            let len = 4 + next() % 5;
            params.clear();
            for _ in 0..len {
                params.push(CODES[next() % CODES.len()]);
            }
            check(&params);
            let sep = (next() & 0x1f) as u16;
            let got: SmallVec<SgrEffect, 8> = Effects::new(&params, sep).collect();
            assert_eq!(got, oracle(&params, sep), "params {params:?} sep {sep:#b}");
        }
    }

    #[test]
    fn sgr_set_code_maps_to_flag() {
        assert_eq!(SgrFlags::from(1), SgrFlags::BOLD);
        assert_eq!(SgrFlags::from(2), SgrFlags::FAINT);
        assert_eq!(SgrFlags::from(3), SgrFlags::ITALIC);
        assert_eq!(SgrFlags::from(4), SgrFlags::UNDERLINE);
        assert_eq!(SgrFlags::from(5), SgrFlags::BLINK);
        assert_eq!(SgrFlags::from(6), SgrFlags::BLINK_RAPID);
        assert_eq!(SgrFlags::from(7), SgrFlags::INVERSE);
        assert_eq!(SgrFlags::from(8), SgrFlags::INVISIBLE);
        assert_eq!(SgrFlags::from(9), SgrFlags::STRIKETHROUGH);
        assert_eq!(SgrFlags::from(21), SgrFlags::UNDERLINE);
        assert_eq!(SgrFlags::from(53), SgrFlags::OVERLINE);
        assert_eq!(SgrFlags::from(99), SgrFlags::DEFAULT);
    }

    #[test]
    fn sgr_reset_code_maps_to_flags() {
        // Reset codes carry the RESET mark so the caller can tell clear from set.
        assert_eq!(SgrFlags::from(22), SgrFlags::BOLD | SgrFlags::FAINT | SgrFlags::RESET);
        assert_eq!(SgrFlags::from(23), SgrFlags::ITALIC | SgrFlags::RESET);
        assert_eq!(SgrFlags::from(24), SgrFlags::UNDERLINE | SgrFlags::RESET);
        assert_eq!(SgrFlags::from(25), SgrFlags::BLINK | SgrFlags::BLINK_RAPID | SgrFlags::RESET);
        assert_eq!(SgrFlags::from(27), SgrFlags::INVERSE | SgrFlags::RESET);
        assert_eq!(SgrFlags::from(28), SgrFlags::INVISIBLE | SgrFlags::RESET);
        assert_eq!(SgrFlags::from(29), SgrFlags::STRIKETHROUGH | SgrFlags::RESET);
        assert_eq!(SgrFlags::from(55), SgrFlags::OVERLINE | SgrFlags::RESET);
        assert_eq!(SgrFlags::from(99), SgrFlags::DEFAULT);
    }

    #[test]
    fn decorations_extract_low_five_bits() {
        let all = SgrFlags::BOLD | SgrFlags::ITALIC | SgrFlags::UNDERLINE;
        assert_eq!(
            all.decorations(),
            StyleFlags::BOLD | StyleFlags::ITALIC | StyleFlags::UNDERLINE
        );

        // BLINK is not a decoration and must not leak into the subset.
        assert_eq!((SgrFlags::BLINK).decorations(), StyleFlags::empty());
    }

    #[test]
    fn decorations_and_code_map_are_const() {
        // Both are usable in `const` items; no `From`/`BitOr` trait calls.
        const DECORATED: StyleFlags = SgrFlags::BOLD.union(SgrFlags::OVERLINE).decorations();
        assert_eq!(DECORATED, StyleFlags::BOLD.union(StyleFlags::OVERLINE));

        const RESET_BOLD: SgrFlags = SgrFlags::from_code(22);
        assert_eq!(RESET_BOLD, SgrFlags::BOLD.union(SgrFlags::FAINT).union(SgrFlags::RESET));
        assert_eq!(SgrFlags::from_code(4), SgrFlags::UNDERLINE);
        assert_eq!(SgrFlags::from_code(99), SgrFlags::DEFAULT);
    }

    #[test]
    fn decorations_map_each_flag_independently() {
        // The five decorations map to StyleFlags regardless of SgrFlags bit
        // positions (they are no longer a low-bit mirror).
        assert_eq!(SgrFlags::BOLD.decorations(), StyleFlags::BOLD);
        assert_eq!(SgrFlags::ITALIC.decorations(), StyleFlags::ITALIC);
        assert_eq!(SgrFlags::UNDERLINE.decorations(), StyleFlags::UNDERLINE);
        assert_eq!(SgrFlags::STRIKETHROUGH.decorations(), StyleFlags::STRIKETHROUGH);
        assert_eq!(SgrFlags::OVERLINE.decorations(), StyleFlags::OVERLINE);
        // Non-decoration flags map to empty.
        for f in [
            SgrFlags::FAINT,
            SgrFlags::BLINK,
            SgrFlags::BLINK_RAPID,
            SgrFlags::INVERSE,
            SgrFlags::INVISIBLE,
        ] {
            assert_eq!(f.decorations(), StyleFlags::empty());
        }
    }

    #[test]
    fn cursor_style_from_decscusr() {
        assert_eq!(CursorStyle::from_decscusr(0), CursorStyle::Block);
        assert_eq!(CursorStyle::from_decscusr(2), CursorStyle::Block);
        assert_eq!(CursorStyle::from_decscusr(3), CursorStyle::Underline);
        assert_eq!(CursorStyle::from_decscusr(4), CursorStyle::Underline);
        assert_eq!(CursorStyle::from_decscusr(5), CursorStyle::Bar);
        assert_eq!(CursorStyle::from_decscusr(6), CursorStyle::Bar);
        // Unsupported codes are ignored by the caller, so the mapper returns
        // `None`.
        assert_eq!(CursorStyle::from_decscusr(7), CursorStyle::None);
    }

    #[test]
    fn cursor_style_decscusr_round_trip_and_blink() {
        // Codes 1..=6 round-trip; 0 is the default (steady block, re-encoded as 2).
        for code in 1..=6 {
            let shape = CursorStyle::from_decscusr(code);
            assert_eq!(
                CursorStyle::decscusr_blink(code).map(|blink| shape.to_decscusr(blink)),
                Some(code as u8),
            );
        }
        // Odd codes blink, even codes are steady, unsupported maps to None.
        assert_eq!(CursorStyle::decscusr_blink(1), Some(true));
        assert_eq!(CursorStyle::decscusr_blink(4), Some(false));
        assert_eq!(CursorStyle::decscusr_blink(7), None);
        // An unknown shape encodes to the default 0.
        assert_eq!(CursorStyle::None.to_decscusr(false), 0);
    }

    #[test]
    fn cursor_style_parse() {
        assert_eq!(CursorStyle::parse("block"), CursorStyle::Block);
        assert_eq!(CursorStyle::parse("BAR"), CursorStyle::Bar);
        assert_eq!(CursorStyle::parse("beam"), CursorStyle::Bar);
        assert_eq!(CursorStyle::parse("underline"), CursorStyle::Underline);
        assert_eq!(CursorStyle::parse("none"), CursorStyle::None);
        assert_eq!(CursorStyle::parse("hidden"), CursorStyle::None);
        assert_eq!(CursorStyle::parse("garbage"), CursorStyle::Bar);
    }

    #[test]
    fn underline_style_from_u8() {
        assert_eq!(UnderlineStyle::from(0), UnderlineStyle::None);
        assert_eq!(UnderlineStyle::from(1), UnderlineStyle::Single);
        assert_eq!(UnderlineStyle::from(2), UnderlineStyle::Double);
        assert_eq!(UnderlineStyle::from(3), UnderlineStyle::Curly);
        assert_eq!(UnderlineStyle::from(4), UnderlineStyle::Dotted);
        assert_eq!(UnderlineStyle::from(5), UnderlineStyle::Dashed);
        // Unknown sub-params default to single (plain `4`).
        assert_eq!(UnderlineStyle::from(9), UnderlineStyle::Single);
    }

    #[test]
    fn underline_style_from_stored_differs_from_wire() {
        // Out-of-range is `None` here, `Single` in the wire decoder.
        assert_eq!(UnderlineStyle::from_stored(9), UnderlineStyle::None);
        // The valid codes agree.
        for v in 0..=5 {
            assert_eq!(UnderlineStyle::from_stored(v), UnderlineStyle::from(v), "code {v}");
        }
    }

    #[test]
    fn sgr_parse_effects_reset_and_attrs() {
        let mut out = SmallVec::new();
        parse_effects(&[], 0, &mut out);
        assert_eq!(out.as_ref(), &[SgrEffect::Reset]);

        out.clear();
        parse_effects(&[1, 4], 0, &mut out);
        assert_eq!(
            out.as_ref(),
            &[SgrEffect::Set(SgrFlags::BOLD), SgrEffect::Underline(UnderlineStyle::Single),]
        );
    }

    #[test]
    fn sgr_parse_effects_extended_rgb() {
        let mut out = SmallVec::new();
        parse_effects(&[38, 2, 255, 0, 128], 0, &mut out);
        assert_eq!(out.as_ref(), &[SgrEffect::Fg(ColorSpec::rgb(255, 0, 128))]);
    }

    #[test]
    fn sgr_parse_effects_colon_underline_and_colorspace() {
        // `4:2`: double underline via the colon form.
        let mut out = SmallVec::new();
        parse_effects(&[4, 2], 0b01, &mut out);
        assert_eq!(out.as_ref(), &[SgrEffect::Underline(UnderlineStyle::Double)]);

        // `38:2::r:g:b`: the colorspace slot is skipped (`::`), and the colon
        // after the `g` slot (bit 4) marks the colorspace form.
        out.clear();
        parse_effects(&[38, 2, 0, 1, 2, 3], 0b11111, &mut out);
        assert_eq!(out.as_ref(), &[SgrEffect::Fg(ColorSpec::rgb(1, 2, 3))]);
    }

    #[test]
    fn indexed_color_is_const_and_clamped() {
        // Usable in a `const` item; no `From` trait call in the path.
        const RED: ColorSpec = ColorSpec::indexed(196);
        assert_eq!(RED, ColorSpec::Indexed(196));
        assert_eq!(ColorSpec::indexed(-5), ColorSpec::Indexed(0));
        assert_eq!(ColorSpec::indexed(300), ColorSpec::Indexed(255));
    }

    #[test]
    fn single_code_is_const() {
        // Usable in a `const` item; no `From`/mutator trait calls.
        const BOLD: Option<SgrEffect> = single_code(1);
        assert_eq!(BOLD, Some(SgrEffect::Set(SgrFlags::BOLD)));
        const CLEAR_FAINT: Option<SgrEffect> = single_code(22);
        assert_eq!(CLEAR_FAINT, Some(SgrEffect::Clear(SgrFlags::BOLD.union(SgrFlags::FAINT))));
        const RED: Option<SgrEffect> = single_code(31);
        assert_eq!(RED, Some(SgrEffect::Fg(ColorSpec::Ansi(1))));
    }

    #[test]
    fn single_code_maps_all_sgr_codes() {
        assert_eq!(single_code(0), Some(SgrEffect::Reset));
        assert_eq!(single_code(4), Some(SgrEffect::Underline(UnderlineStyle::Single)));
        assert_eq!(single_code(21), Some(SgrEffect::Underline(UnderlineStyle::Double)));
        assert_eq!(single_code(31), Some(SgrEffect::Fg(ColorSpec::Ansi(1))));
        assert_eq!(single_code(39), Some(SgrEffect::Fg(ColorSpec::Default)));
        assert_eq!(single_code(44), Some(SgrEffect::Bg(ColorSpec::Ansi(4))));
        assert_eq!(single_code(49), Some(SgrEffect::Bg(ColorSpec::Default)));
        assert_eq!(single_code(59), Some(SgrEffect::ClearUnderlineColor));
        assert_eq!(single_code(92), Some(SgrEffect::Fg(ColorSpec::Ansi(10))));
        assert_eq!(single_code(103), Some(SgrEffect::Bg(ColorSpec::Ansi(11))));
        assert_eq!(single_code(1), Some(SgrEffect::Set(SgrFlags::BOLD)));
        assert_eq!(single_code(22), Some(SgrEffect::Clear(SgrFlags::BOLD | SgrFlags::FAINT)));
        assert_eq!(single_code(99), None);
    }

    #[test]
    fn cursor_style_from_osc() {
        assert_eq!(CursorStyle::from_osc(0), CursorStyle::Block);
        assert_eq!(CursorStyle::from_osc(1), CursorStyle::Bar);
        assert_eq!(CursorStyle::from_osc(2), CursorStyle::Underline);
        assert_eq!(CursorStyle::from_osc(9), CursorStyle::None);
    }

    #[test]
    fn parse_extended_is_const() {
        // Usable in a `const` item.
        const INDEXED: Option<(ColorSpec, usize)> = parse_extended(&[38, 5, 196], 0, 0);
        assert_eq!(INDEXED, Some((ColorSpec::Indexed(196), 2)));
        const TRUECOLOR: Option<(ColorSpec, usize)> = parse_extended(&[48, 2, 1, 2, 3], 0, 0);
        assert_eq!(TRUECOLOR, Some((ColorSpec::rgb(1, 2, 3), 4)));
        // The colorspace form `38:2:<cs>:r:g:b` has one extra parameter.
        const CS: Option<(ColorSpec, usize)> = parse_extended(&[38, 2, 7, 1, 2, 3], 0b11111, 0);
        assert_eq!(CS, Some((ColorSpec::rgb(1, 2, 3), 5)));
        // Truncated at every length the guard covers.
        assert_eq!(parse_extended(&[], 0, 0), None);
        assert_eq!(parse_extended(&[38], 0, 0), None);
        assert_eq!(parse_extended(&[38, 5], 0, 0), None);
        assert_eq!(parse_extended(&[38, 2, 1, 2], 0, 0), None);
    }

    #[test]
    fn parse_extended_and_effects_edges() {
        assert_eq!(parse_extended(&[38, 5, 196], 0, 0), Some((ColorSpec::Indexed(196), 2)));
        // RGB with too-few params is rejected.
        assert_eq!(parse_extended(&[38, 2, 255, 0], 0, 0), None);
        // An unknown sub-param is rejected.
        assert_eq!(parse_extended(&[38, 3, 255], 0, 0), None);

        // parse_effects skips a malformed extended color (38;2 with too few
        // params), then continues with the remaining codes.
        let mut out = SmallVec::<SgrEffect, 8>::new();
        parse_effects(&[38, 2, 255, 0], 0, &mut out);
        assert_eq!(out.as_ref(), &[SgrEffect::Set(SgrFlags::FAINT), SgrEffect::Reset]);

        // Underline color (58) maps to UnderlineColor.
        let mut out = SmallVec::<SgrEffect, 8>::new();
        parse_effects(&[58, 5, 196], 0, &mut out);
        assert_eq!(out.as_ref(), &[SgrEffect::UnderlineColor(ColorSpec::Indexed(196))]);
    }
}
