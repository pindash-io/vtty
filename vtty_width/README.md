<div align="center">

# vtty_width

**Display cell widths**

[![crates.io](https://img.shields.io/crates/v/vtty_width.svg)](https://crates.io/crates/vtty_width)
[![docs.rs](https://docs.rs/vtty_width/badge.svg)](https://docs.rs/vtty_width)
[![Apache 2.0 or MIT license.](https://img.shields.io/badge/license-Apache--2.0_OR_MIT-blue.svg)](#license)
[![Build status](https://github.com/pindash-io/vtty/workflows/CI/badge.svg)](https://github.com/pindash-io/vtty/actions)
[![dependency status](https://deps.rs/crate/vtty_width/latest/status.svg)](https://deps.rs/crate/vtty_width)

</div>

<!-- cargo-rdme start -->

Display cell widths and emoji segmentation for terminals.

[`_documentation::width_model`](https://docs.rs/vtty_width/latest/vtty_width/_documentation/width_model/) carries the whole document: Layers 1–3, the
symbol-to-code binding, the invariants, and the Unicode conformance counts
with the deliberate terminal overrides.

## Usage

```rust
use vtty_width::{cell_advance, cell_width, cell_widths};

assert_eq!(cell_width('泳'), Some(2));
assert_eq!(cell_width('\u{1F3FB}'), Some(0)); // skin-tone modifier
assert_eq!(cell_widths("⚠\u{FE0F}"), [2, 0]); // VS16 widens the base
assert_eq!(cell_widths("👨\u{200D}👩\u{200D}👧"), [2, 0, 0, 0, 0]); // ZWJ family
assert_eq!(cell_advance(16.0, 10.0), 20.0); // 1.6 cells snaps to 2 cells
```

## API

- Width: `cell_width`, `cell_widths`, `cell_width_sum`,
  `cell_col_byte_widths`, `cell_advance`.
- Predicates: `vs_width`, `is_zero_width`.
- Emoji segmentation: `mark_attaches`, `mark_is_stray`, `is_vs_base`,
  `is_vs_target`, `is_zwj_target`.
- `Properties`: packed emoji flags and width in one lookup.

## Features

- `baked` (default): compile-time-generated emoji + width table
  (produced by `build.rs`).
- `icu`: runtime ICU4X property lookups, an alternative to `baked` (also
  used by the differential test).
- `simd` (default): vectorized first-non-ASCII scan in the width fast
  paths.
- `trie`: experimental `CodePointTrie` two-level lookup (built alongside
  the packtab tables; not the default).

With neither `baked` nor `icu`, the ASCII/CJK/PUA fast paths still
resolve correctly; the composite emoji/width lookup degrades to width 1,
and `Gcb` reports `Other` for every char, so grapheme segmentation falls
back to one cluster per char.

## Credits

The emoji DFA is [`parley_emoji`](https://github.com/linebender/parley) (MIT).

<!-- cargo-rdme end -->

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](../../LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](../../LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.
