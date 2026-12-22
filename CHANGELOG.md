# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Added `vtty_simd::decode_2byte_run`, a SIMD batch decoder for consecutive
  2-byte UTF-8 code points (Cyrillic, Greek, Hebrew, Arabic, …); the parser's
  2-byte decode path now batches runs and keeps isolated 2-byte code points
  (e.g. combining marks) on the scalar path.

### Changed

- **Breaking:** `vtty_codec` is now `serde`/`postcard`-based: the hand-rolled
  `Encode`/`Decode` traits are gone, replaced by `serde::Serialize`/`Deserialize`.
  The wire format is now `postcard` (varint integers and lengths, varint enum
  tags). `vtty_core` and `vtty_status` gained `serde` features with strict,
  `#[non_exhaustive]`-safe tagged-enum impls.

## [0.3.0] - 2026-12-13

### Added

- Added the `vtty_simd` crate: SWAR and SIMD byte-scanning and UTF-8 transcode primitives shared by `vtty` and `vtty_width`.
- Added runtime SIMD level detection: `Scanner` holds the strongest SIMD level the CPU supports, `Parser::with_baseline` is the const baseline variant, and `Parser<BATCH>` makes the transcode buffer size configurable.
- Added `Perform` line-fusion callbacks: `print_line`, `print_crlf_line`, and `print_cup` collapse a printable run with its trailing newline or cursor position.
- Added `Perform::print_codepoints` for pre-decoded code point runs (the SIMD transcode path).
- Added `Effects`, a cursor that decodes one `SgrEffect` at a time, plus `two_simple_effects` for the `1;31` two-parameter form.

### Changed

- **Breaking:** Removed `Parser::with_simd`; SIMD is a compile-time feature (`simd`) with runtime level detection via `Scanner`.
- **Breaking:** `vtty_codec::{EncodeError, DecodeError}` are now `#[non_exhaustive]`, and `EncodeError` gained an `UnknownVariant` variant (an unknown `#[non_exhaustive]` enum variant now errors instead of panicking).
- Moved the SIMD UTF-8 transcode (tables + block kernel) from `vtty` to `vtty_simd` behind the `vtty_simd/transcode` feature; `vtty`'s `simd_transcode` now forwards to it.
- `vtty_simd::dispatch!` now routes a `Fallback` level to the scalar kernels instead of panicking; the `simd` feature compiles the scalar `Fallback` backend.
- Moved the DEC Special Graphics glyph table into `Charset` as a 32-entry array; `Charset::Dec.map` no longer range-checks before the lookup.
- Updated `vtty_width` to derive zero-cell signs from the ICU4X `GeneralCategory`.
- Updated ICU4X to `=2.4.0` and `parley_emoji` to `0.14.0`.
- Updated `smallvec` to `2.0.0-rc.2`.
- `vtty_status::write_osc` now emits only the fields a state carries.
- `vtty_ffi`'s header version now tracks the crate version (`0.3.0`).
- The benchmark crate moved from `vtty_bench` to `bench` (internal; not published).
- `vtty_codec`, `vtty_grapheme`, `vtty_screen`, and `vtty_ffi` are experimental and not published to crates.io (`publish = false`).

### Removed

- Removed `dec_special_graphics`; translate through `Charset::Dec.map`.
- Removed `two_effects`; `Effects` decodes `1;38;2;r;g;b` without a special case.
- Removed `Perform::print_utf8`; the transcode path emits `print_codepoints` instead.

### Fixed

- Fixed the early wide-glyph wrap in `vtty_screen`.

## [0.2.1] (2026-11-21)

- Downgraded `icu_properties` to `=0.2.3`.
- Downgraded `icu_normalizer` to `=0.2.3`.

## [0.2.0] (2026-11-21) Yanked

### Changed

- Updated `MSRV` to `1.100`.
- Updated `smallvec` to 2.0.0-beta.5.

### Added

- Added a `perf-inline` cargo feature to `vtty` and `vtty_width` (on by default) that gates the `#[inline(always)]` annotations on the parser and width hot paths; disable it for smaller code at some throughput cost.
- Added an experimental `trie` cargo feature to `vtty_width`: a CodePointTrie-style two-level lookup for the baked emoji/width tables. Its lookup is faster but the larger footprint is not the end-to-end bottleneck, so the packtab path stays the default.
- Added `vtty_screen`, a cell-grid terminal screen crate (`Screen` `Perform` sink with scrolling, SGR, reflow, and rendering).
- Added ISO 2022 `Scs` (Select Character Set) state to `vtty_core`, unifying charset designation and shifting.
- Added a CJK width mode to `vtty_width` (`set_cjk_width`) that renders East Asian Width "Ambiguous" chars as two cells.
- Added `Reply::xtversion` for the `CSI > q` version query.
- Added `Event::write_bytes` for serializing events back to their byte form.
- Added the SGR effect parser to `vtty_core::style` (`SgrEffect`, `parse_effects`, `single_code`, `single_effect`).
- Added `Scs::apply_shift` for the SO/SI/SS2/SS3 control-byte shifting.
- Added `Recording` replay and helper methods (`print_char`, `control`, `csi`, `esc`, `osc`, …).
- Added `OSC 9;4` progress-bar parsing to `vtty_screen` (`Progress` and `Screen::progress`).
- Added IRM insert mode (`CSI 4 h/l`) to `vtty_screen`: glyphs written in insert mode shift the rest of the row right instead of overwriting.
- Added `DECSTR` soft reset (`CSI ! p`) to `vtty_screen`: resets cursor, styles, margins, modes, and tab stops without clearing the screen.
- Added selective erase to `vtty_screen`: `DECSCA` protect attribute (`CSI Ps " q`) plus `DECSED` (`CSI ? Ps J`) and `DECSEL` (`CSI ? Ps K`), which erase only non-protected cells.
- Added DECSCNM reverse video (`CSI ?5 h/l`) to `vtty_screen`: `render_ansi` swaps foreground and background (default colors resolved to explicit RGB).
- Added VT400 rectangle operations to `vtty_screen`: `DECFRA`, `DECCRA`, `DECERA`, `DECSERA`, `DECCARA`, and `DECRARA` (all `CSI … $ …`).
- Added the Layer-3 write-order width model to `vtty_width` (`write_order::SplitBoundaries`, `EmojiTrace`, `split_widths`, `classify_cell`, `wrap_width`, `splice_offset`), the pure `(text, B, F)` width derivation the terminal screens share.
- Added byte/cell walkers to `vtty_width`: `cell_col_byte_from_widths`, `cell_col_byte_ceil_from_widths`, `grapheme_end_from_widths`, `grapheme_tail_end_from_widths`.
- Added the winit-free keyboard model and encoders to `vtty_core::keyboard` (`Key`, `Modifiers`, `KeySpec`, `KeyEncoding`, `KeyEventKind`, `KeyLocation`, `KeyModes`, `encode_key`, `legacy_ctrl`).
- Added `CursorStyle::to_decscusr` + `CursorStyle::decscusr_blink` (the DECSCUSR encode side) and `UnderlineStyle::from_stored`.

### Changed

- **Breaking:** Renamed `vtty_core::TermFlags` to Ghostty-style names (`KEYPAD_KEYS`, `BACKARROW_KEY_MODE`, `ENABLE_LEFT_AND_RIGHT_MARGIN`, `REVERSE_COLORS`, …).
- **Breaking:** `vtty_width::width_icu` now returns `usize` instead of `Option<usize>`.
- **Breaking:** `vtty_width::Selector::from_char` now returns `Selector` (with a new `None` variant) instead of `Option<Selector>`.
- **Breaking:** `vtty_width::baked` is no longer public.
- `vtty_codec::{EncodeError, DecodeError}` are now `#[non_exhaustive]`.
- **Breaking:** `Reply` builders are now associated functions returning `CompactString`, and the `Reply` codec was dropped.
- **Breaking:** `Reply::termcap` now takes the terminal name as an argument instead of a hardcoded `TN` value.
- Pure builders and queries are now `#[must_use]`.
- OSC and DCS payload boundary scanning now uses SIMD when `simd` is enabled.
- `vtty_screen` full-screen scrolling now rotates a ring buffer (O(cols) per line) instead of memmoving the grid.
- `vtty_codec::EncodeError` now has an `UnknownVariant` variant; encoding a `#[non_exhaustive]` enum with an unknown variant errors instead of panicking.
- Removed the `VTTY_EMOJI_FAST` build knob from `vtty_width`, which emitted `unsafe` code incompatible with the crate's `forbid(unsafe_code)`.
- `vtty_screen` insert/delete lines and multi-line region scrolls now shift `n` rows in one pass instead of `n` passes.
- `vtty_screen` printable-ASCII runs now write cells in one bulk pass instead of a width lookup and cell write per byte.
- `vtty_screen` scrollback now reuses the oldest line's buffer instead of allocating a fresh one per scrolled line.

### Fixed

- Fixed display-cell width for control/format characters and Hangul V/T jamo, which were previously counted as one cell in some sequences.
- Fixed C1 control cancellation inside OSC/DCS strings.
- Fixed the run end-char boundary in `vtty_width::cell_col_char_end_from_widths`.
- Fixed `query-os-name` reporting `unknown` on NetBSD and OpenBSD.
- Fixed `vtty_codec` decoding a length prefix larger than the remaining input, which could force a huge allocation on a malicious stream.
- `vtty_screen` grid size and offset math now computes in `usize`, so a grid near the `u32` cell limit no longer overflows.
- Cursor motion and `Grapheme::len` now saturate, so extreme or inconsistent values clamp instead of overflowing or underflowing.
- Fixed `CSI ? r` resetting the scroll margins; it is DECPCTERM and is now ignored.

## [0.1.0]

Initial release: the `vtty` DEC VT500 parser, the `vtty_core` terminal model, `vtty_width` display-width/emoji segmentation, `vtty_grapheme` UAX #29 segmentation, `vtty_status` OSC 7501, `vtty_codec` binary codec, and `vtty_ffi` C ABI.

[Unreleased]: https://github.com/pindash-io/vtty/compare/v0.3.0...HEAD
[0.3.0]: https://github.com/pindash-io/vtty/compare/v0.2.1...v0.3.0
[0.2.1]: https://github.com/pindash-io/vtty/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/pindash-io/vtty/compare/v0.2.0...v0.1.0
[0.1.0]: https://github.com/pindash-io/vtty/releases/tag/v0.1.0
