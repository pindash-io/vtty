/-
Copyright © Fangdun Tsai <fundon@pindash.io>
SPDX-License-Identifier: Apache-2.0 OR MIT
-/

/- Layer 2 emoji categories and the key conformance signatures of `w₂`.

   The abstract categories stand in for the concrete code points so the
   UTS #51 merge rules can be stated and checked without a Unicode table. A
   `List Cat` is a code-point string; `w2` yields one cell width per char. -/
import Width.W1

namespace Width

/-- The UTS #51 segmentation categories the merge rules key on. -/
inductive Cat where
  | emoji        -- Emoji / Emoji_Presentation / Emoji_Modifier_Base lead
  | zwj          -- U+200D
  | vs16         -- U+FE0F
  | vs15         -- U+FE0E
  | skin         -- Fitzpatrick skin tone
  | keycapBase   -- `0-9`, `#`, `*`
  | keycapEnd    -- U+20E3
  | ri           -- regional indicator
  | other        -- any plain char
  deriving DecidableEq, Repr, Inhabited

open Cat

/-- `w₂` over categories: the emoji DFA plus the lone-mark fix, restricted to
    the sequences the conformance signatures exercise. The recursive tail
    (`w2 cs`) makes it compositional over the segments Theorem 1 splits. -/
def w2 : List Cat → List Nat
  | [] => []
  -- Complete ZWJ family: lead 2, ZWJ 0, joined member 0.
  | emoji :: zwj :: emoji :: cs => 2 :: 0 :: 0 :: w2 cs
  -- Emoji presentation widened/narrowed by a selector.
  | emoji :: vs16 :: cs => 2 :: 0 :: w2 cs
  | emoji :: vs15 :: cs => 1 :: 0 :: w2 cs
  -- Skin-tone modifier attaches to an emoji base.
  | emoji :: skin :: cs => 2 :: 0 :: w2 cs
  -- A trailing ZWJ after an emoji stays a 0-cell joiner.
  | emoji :: zwj :: cs => 2 :: 0 :: w2 cs
  -- Keycap: complete `base VS16 U+20E3` is 2 cells, partial forms stay 1.
  | keycapBase :: vs16 :: keycapEnd :: cs => 2 :: 0 :: 0 :: w2 cs
  | keycapBase :: vs16 :: cs => 1 :: 0 :: w2 cs
  | keycapBase :: keycapEnd :: cs => 1 :: 0 :: w2 cs
  -- Regional-indicator flags pair up; an odd trailing RI recurses as a fresh
  -- base (2 cells).
  | ri :: ri :: cs => 2 :: 0 :: w2 cs
  -- Standalone / non-attaching leads.
  | emoji :: cs => 2 :: w2 cs
  | ri :: cs => 2 :: w2 cs
  | skin :: cs => 2 :: w2 cs
  -- Stray selectors / ZWJ are dropped.
  | zwj :: cs | vs16 :: cs | vs15 :: cs => 0 :: w2 cs
  -- Any other lead.
  | _ :: cs => 1 :: w2 cs

/-- A lone skin tone is a 2-cell swatch (the terminal override). -/
theorem lone_skin : w2 [skin] = [2] := by native_decide

/-- A skin tone attaches to an emoji base at zero cells. -/
theorem emoji_skin : w2 [emoji, skin] = [2, 0] := by native_decide

/-- A ZWJ family collapses to one 2-cell glyph. -/
theorem zwj_family : w2 [emoji, zwj, emoji] = [2, 0, 0] := by native_decide

/-- A regional-indicator pair is one 2-cell flag. -/
theorem ri_flag : w2 [ri, ri] = [2, 0] := by native_decide

/-- An odd third regional indicator is a fresh 2-cell base. -/
theorem ri_odd : w2 [ri, ri, ri] = [2, 0, 2] := by native_decide

/-- A complete keycap (`base VS16 U+20E3`) is 2 cells. -/
theorem keycap_complete : w2 [keycapBase, vs16, keycapEnd] = [2, 0, 0] := by native_decide

/-- A keycap base + VS16 without `U+20E3` stays text-default 1. -/
theorem keycap_incomplete_vs16 : w2 [keycapBase, vs16] = [1, 0] := by native_decide

/-- A keycap base + `U+20E3` without VS16 stays 1. -/
theorem keycap_no_vs16 : w2 [keycapBase, keycapEnd] = [1, 0] := by native_decide

/-- VS16 widens a text-default emoji to 2 cells. -/
theorem emoji_vs16 : w2 [emoji, vs16] = [2, 0] := by native_decide

/-- VS15 keeps a text-default emoji at 1 cell. -/
theorem emoji_vs15 : w2 [emoji, vs15] = [1, 0] := by native_decide

/-- A lone ZWJ is ignored (zero cells). -/
theorem lone_zwj : w2 [zwj] = [0] := by native_decide

end Width
