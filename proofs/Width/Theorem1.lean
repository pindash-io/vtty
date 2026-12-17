/-
Copyright © Fangdun Tsai <fundon@pindash.io>
SPDX-License-Identifier: Apache-2.0 OR MIT
-/

/- Theorem 1: width is not a function of the text alone.

   The same string `👍 ZWJ 👍` reads `[2,0,0]` when the DFA scans it whole, but
   `[2,0,2]` when a fresh-base boundary (a control) restarts the DFA at the
   second `👍`. The boundary set `B` is part of the input, so `W` is a function
   of `(s, B)`, not of `s`. -/
import Width.Emoji

namespace Width

open Cat

/-- `W(s, b)`: the split part of Layer 3. `b = []` scans whole; `b = [x]` splits
    at char index `x` and concatenates `w₂` of the two segments. (`correct_F`,
    the flush pass, does not affect this theorem.) -/
def W (s : List Cat) (b : List Nat) : List Nat :=
  match b with
  | [] => w2 s
  | [x] => w2 (s.take x) ++ w2 (s.drop x)
  | _ => w2 s

/-- `E₁`: no boundary; the DFA reads `👍 ZWJ 👍` as one family. -/
theorem e1 : W [emoji, zwj, emoji] [] = [2, 0, 0] := by native_decide

/-- `E₂`: a fresh base at the second `👍` (char index 2) restarts the DFA. -/
theorem e2 : W [emoji, zwj, emoji] [2] = [2, 0, 2] := by native_decide

/-- Theorem 1: the same text yields different widths, so `W` depends on `B`. -/
theorem theorem1_noncompositional :
    W [emoji, zwj, emoji] [] ≠ W [emoji, zwj, emoji] [2] := by
  native_decide

end Width
