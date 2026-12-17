/-
Copyright © Fangdun Tsai <fundon@pindash.io>
SPDX-License-Identifier: Apache-2.0 OR MIT
-/

import Width.Emoji
import Width.Spec

/-!
# Golden cross-check against `vtty_width/examples/golden.rs`

Computes `w2` over the same abstract corpus as the Rust example, as one flat
`List Nat` (each sequence's per-char widths, in order), then `spliceOffset` over
an edit corpus (each `Option Nat` encoded as `0` for `none`, `n + 1` for `some
n`). The Rust example maps each abstract category to a concrete code point and
prints `cell_widths`, so the two outputs must be byte-identical:

```bash
# from the vtty_width crate root:
cargo run --example golden -p vtty_width --quiet > /tmp/width.rs.txt
# from this directory:
lake env lean WidthGolden.lean > /tmp/width.lean.txt
diff <(tr -d '[:space:]' < /tmp/width.rs.txt) <(tr -d '[:space:]' < /tmp/width.lean.txt)
```

The category-to-code-point mapping (`emoji`=`👍`, `skin`=`🏽`, `zwj`=`U+200D`,
`vs16`=`U+FE0F`, `vs15`=`U+FE0E`, `keycapBase`=`1`, `keycapEnd`=`U+20E3`,
`ri`=`U+1F1FA`, `other`=`a`) keeps the abstract `w₂` and the real DFA on the
same page. The splice cases include the clamp counterexamples that motivate
`spliceOffset`'s `hdiff` precondition.
-/

open Width
open Cat

-- The same abstract corpus as `vtty_width/examples/golden.rs`.
def cases : List (List Cat) := [
  [emoji],
  [skin],
  [zwj],
  [vs16],
  [vs15],
  [keycapBase],
  [keycapEnd],
  [ri],
  [other],
  [emoji, skin],
  [emoji, vs16],
  [emoji, vs15],
  [emoji, zwj],
  [emoji, zwj, emoji],
  [keycapBase, vs16, keycapEnd],
  [keycapBase, vs16],
  [keycapBase, keycapEnd],
  [ri, ri],
  [ri, ri, ri]
]

-- The same edit corpus as `vtty_width/examples/golden.rs`, including the
-- clamp counterexamples that break monotonicity without `hdiff`.
def splices : List (Nat × Nat × Nat × Int) := [
  (2, 5, 8, 3),
  (6, 5, 8, 3),
  (9, 5, 8, 3),
  (9, 5, 8, -4),
  (9, 5, 8, -100),
  (5, 0, 0, -10),
  (6, 0, 0, -10)
]

-- One flat list, in the same order as the Rust example: `w2` first, then
-- `spliceOffset` (`none` → `0`, `some n` → `n + 1`).
#eval ((cases.flatMap w2) ++
  (splices.map (fun (t, p, e, d) => (spliceOffset t p e d).elim 0 (fun n => n + 1))))
