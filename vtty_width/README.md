<div align="center">

# vtty_width

**Display cell widths, emoji and grapheme cluster segmentation**

[![crates.io](https://img.shields.io/crates/v/vtty_width.svg)](https://crates.io/crates/vtty_width)
[![docs.rs](https://docs.rs/vtty_width/badge.svg)](https://docs.rs/vtty_width)
[![Apache 2.0 or MIT license.](https://img.shields.io/badge/license-Apache--2.0_OR_MIT-blue.svg)](#license)
[![Build status](https://github.com/pindash-io/vtty/workflows/CI/badge.svg)](https://github.com/pindash-io/vtty/actions)
[![dependency status](https://deps.rs/crate/vtty_width/latest/status.svg)](https://deps.rs/crate/vtty_width)

</div>

<!-- cargo-rdme start -->

Display cell widths, emoji and grapheme cluster segmentation for terminals.

[`_documentation::width_model`](https://docs.rs/vtty_width/latest/vtty_width/_documentation/width_model/) contains the full model: Layers 1–3, the
symbol-to-code binding, the invariants, and the Unicode conformance counts
with the deliberate terminal overrides.

## Features

- `simd` (default): vectorized first-non-ASCII scan in the width fast
  paths.
- `trie`: experimental `CodePointTrie` two-level lookup (built alongside
  the packtab tables; not the default).

The emoji + width table is always baked at build time (produced by
`build.rs`); ICU4X is a build- and test-only dependency used to verify the
baked table agrees with the runtime lookup.

## Usage

```rust
use vtty_width::{cell_advance, cell_width, cell_widths};

assert_eq!(cell_width('泳'), Some(2));
assert_eq!(cell_width('\u{1F3FB}'), Some(2)); // lone skin-tone swatch
assert_eq!(cell_widths("⚠\u{FE0F}"), [2, 0]); // VS16 widens the base
assert_eq!(cell_widths("👨\u{200D}👩\u{200D}👧"), [2, 0, 0, 0, 0]); // ZWJ family
assert_eq!(cell_advance(16.0, 10.0), 20.0); // 1.6 cells snaps to 2 cells
```

## API

- Width: [`cell_width`](https://docs.rs/vtty_width/latest/vtty_width/properties/fn.cell_width.html), [`cell_widths`](https://docs.rs/vtty_width/latest/vtty_width/width/fn.cell_widths.html), [`cell_widths_from_chars`](https://docs.rs/vtty_width/latest/vtty_width/width/fn.cell_widths_from_chars.html),
  [`cell_widths_from_codepoints`](https://docs.rs/vtty_width/latest/vtty_width/width/fn.cell_widths_from_codepoints.html), [`cell_width_sum`](https://docs.rs/vtty_width/latest/vtty_width/width/fn.cell_width_sum.html),
  [`width_and_standalone`](https://docs.rs/vtty_width/latest/vtty_width/width/fn.width_and_standalone.html), [`cell_advance`](https://docs.rs/vtty_width/latest/vtty_width/width/fn.cell_advance.html).
- Offset mapping: [`TextWidths`](https://docs.rs/vtty_width/latest/vtty_width/width/struct.TextWidths.html), [`cell_col_byte_widths`](https://docs.rs/vtty_width/latest/vtty_width/width/fn.cell_col_byte_widths.html).
- CJK width mode: [`cjk_width`](https://docs.rs/vtty_width/latest/vtty_width/cjk/fn.cjk_width.html), [`set_cjk_width`](https://docs.rs/vtty_width/latest/vtty_width/cjk/fn.set_cjk_width.html). The pure,
  const-evaluable CJK-parameterized forms are [`cell_width_cjk`](https://docs.rs/vtty_width/latest/vtty_width/properties/fn.cell_width_cjk.html) and
  [`is_zero_width_cjk`](https://docs.rs/vtty_width/latest/vtty_width/properties/fn.is_zero_width_cjk.html).
- Predicates: [`vs_width`](https://docs.rs/vtty_width/latest/vtty_width/properties/fn.vs_width.html), [`is_zero_width`](https://docs.rs/vtty_width/latest/vtty_width/properties/fn.is_zero_width.html), [`has_precomposed`](https://docs.rs/vtty_width/latest/vtty_width/properties/fn.has_precomposed.html).
- Emoji segmentation: [`is_attachable_to_base`](https://docs.rs/vtty_width/latest/vtty_width/emoji/fn.is_attachable_to_base.html), [`is_keycap_base`](https://docs.rs/vtty_width/latest/vtty_width/emoji/fn.is_keycap_base.html),
  [`is_vs_base`](https://docs.rs/vtty_width/latest/vtty_width/emoji/fn.is_vs_base.html), [`is_vs_target`](https://docs.rs/vtty_width/latest/vtty_width/emoji/fn.is_vs_target.html), [`is_zwj_target`](https://docs.rs/vtty_width/latest/vtty_width/emoji/fn.is_zwj_target.html), [`Selector`](https://docs.rs/vtty_width/latest/vtty_width/emoji/enum.Selector.html).
- Grapheme clusters (UAX #29): [`graphemes`](https://docs.rs/vtty_width/latest/vtty_width/grapheme/fn.graphemes.html), [`cluster_widths`](https://docs.rs/vtty_width/latest/vtty_width/grapheme/fn.cluster_widths.html),
  [`cluster_count`](https://docs.rs/vtty_width/latest/vtty_width/grapheme/fn.cluster_count.html), [`cluster_width_sum`](https://docs.rs/vtty_width/latest/vtty_width/grapheme/fn.cluster_width_sum.html), [`Grapheme`](https://docs.rs/vtty_width/latest/vtty_width/grapheme/struct.Grapheme.html).
- Write order (Layer 3): [`Boundary`](https://docs.rs/vtty_width/latest/vtty_width/write_order/struct.Boundary.html), [`EmojiTrace`](https://docs.rs/vtty_width/latest/vtty_width/write_order/struct.EmojiTrace.html), [`SplitBoundaries`](https://docs.rs/vtty_width/latest/vtty_width/write_order/struct.SplitBoundaries.html),
  [`classify_cell`](https://docs.rs/vtty_width/latest/vtty_width/write_order/fn.classify_cell.html), [`splice_offset`](https://docs.rs/vtty_width/latest/vtty_width/write_order/fn.splice_offset.html), [`wrap_width`](https://docs.rs/vtty_width/latest/vtty_width/write_order/fn.wrap_width.html).
- [`Properties`](https://docs.rs/vtty_width/latest/vtty_width/properties/struct.Properties.html): packed emoji flags and width in one lookup; [`Gcb`](https://docs.rs/vtty_width/latest/vtty_width/properties/enum.Gcb.html) the
  grapheme cluster break symbol.
- Emoji DFA: [`EmojiDFA`](https://docs.rs/parley_emoji/latest/parley_emoji/dfa/struct.EmojiDFA.html), [`EmojiPresentationStyle`](https://docs.rs/parley_emoji/latest/parley_emoji/types/enum.EmojiPresentationStyle.html),
  [`EmojiSegmentationCategory`](https://docs.rs/parley_emoji/latest/parley_emoji/types/enum.EmojiSegmentationCategory.html) (re-exported from `parley_emoji`).

## Formal verification

The width model is formalized and proved in Lean 4 under
[`proofs/`](https://github.com/pindash-io/vtty/tree/main/proofs) (see
[`_documentation::width_model`](https://docs.rs/vtty_width/latest/vtty_width/_documentation/width_model/) for the binding): Layer 1 overrides, the
Layer 2 UTS #51 merge rules, Theorem 1's non-compositionality, and the
`splice_offset` monotonicity invariant.

## Credits

The emoji DFA is [`parley_emoji`](https://github.com/linebender/parley) (MIT).

<!-- cargo-rdme end -->

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.
