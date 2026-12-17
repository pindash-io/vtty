/-
Copyright © Fangdun Tsai <fundon@pindash.io>
SPDX-License-Identifier: Apache-2.0 OR MIT
-/

/- Layer 1 of the width model: per-char base width `w₁ : Σ → {0,1,2,⊥}`.

   Mirrors `vtty_width::Properties::cell_width` / `vtty_width::cell_width`.
   The baked ICU4X composite (`wc`, `EP`, EAW `Ambiguous`) is abstracted as the
   final fallback; everything above it — the ASCII partition and the four
   terminal overrides — is formalized exactly. -/

namespace Width

/-- A cell width: `⊥` (no width), `0`, `1`, or `2`. -/
inductive W1 where
  | none
  | zero
  | one
  | two
  deriving DecidableEq, Repr, Inhabited

/-- ASCII control: C0 (`0x00..=0x1F`) or DEL (`0x7F`). -/
def is_ctrl (cp : Nat) : Bool := cp < 0x20 || cp = 0x7F

/-- Printable ASCII (`0x20..=0x7E`). -/
def is_print (cp : Nat) : Bool := 0x20 ≤ cp && cp ≤ 0x7E

/-- Fitzpatrick skin-tone modifiers (`U+1F3FB..=U+1F3FF`). -/
def is_skin (cp : Nat) : Bool := 0x1F3FB ≤ cp && cp ≤ 0x1F3FF

/-- Tag characters and cancel tag (`U+E0020..=U+E007F`). -/
def is_tag (cp : Nat) : Bool := 0xE0020 ≤ cp && cp ≤ 0xE007F

/-- Halfwidth katakana sound marks (`U+FF9E`, `U+FF9F`). -/
def is_dakuten (cp : Nat) : Bool := cp = 0xFF9E || cp = 0xFF9F

/-- Regional indicators (`U+1F1E6..=U+1F1FF`). -/
def is_ri (cp : Nat) : Bool := 0x1F1E6 ≤ cp && cp ≤ 0x1F1FF

/-- Layer 1: ASCII, then the terminal overrides, then the composite fallback
    (abstracted as `one` here; the baked ICU4X table is not formalized). -/
def w1 (cp : Nat) : W1 :=
  if is_ctrl cp then W1.none
  else if is_print cp then W1.one
  else if is_skin cp || is_tag cp then W1.zero
  else if is_dakuten cp then W1.one
  else if is_ri cp then W1.two
  else W1.one

/-- Every override class is non-ASCII, so it is neither a control nor
    printable. -/
theorem non_ascii_not_ctrl (cp : Nat) (h : 0x80 ≤ cp) : is_ctrl cp = false := by
  unfold is_ctrl
  simp
  omega

theorem non_ascii_not_print (cp : Nat) (h : 0x80 ≤ cp) : is_print cp = false := by
  unfold is_print
  simp
  omega

/-- A control char has no width. -/
theorem w1_ctrl (cp : Nat) (h : is_ctrl cp = true) : w1 cp = W1.none := by
  unfold w1
  simp [h]

/-- A printable ASCII char is one cell. -/
theorem w1_print (cp : Nat) (h : is_print cp = true) : w1 cp = W1.one := by
  unfold w1
  have hc : is_ctrl cp = false := by
    unfold is_print at h
    simp at h
    unfold is_ctrl
    simp
    omega
  simp [hc, h]

/-- A skin-tone modifier is zero-width. -/
theorem w1_skin (cp : Nat) (h : is_skin cp = true) : w1 cp = W1.zero := by
  unfold w1
  have h80 : 0x80 ≤ cp := by
    unfold is_skin at h
    simp at h
    omega
  have hc := non_ascii_not_ctrl cp h80
  have hp := non_ascii_not_print cp h80
  simp [hc, hp, h]

/-- A tag character is zero-width. -/
theorem w1_tag (cp : Nat) (h : is_tag cp = true) : w1 cp = W1.zero := by
  unfold w1
  have h80 : 0x80 ≤ cp := by
    unfold is_tag at h
    simp at h
    omega
  have hc := non_ascii_not_ctrl cp h80
  have hp := non_ascii_not_print cp h80
  simp [hc, hp, h]

/-- A halfwidth sound mark is one cell (the override beats its
    `Grapheme_Extend` class). -/
theorem w1_dakuten (cp : Nat) (h : is_dakuten cp = true) : w1 cp = W1.one := by
  unfold w1
  have h80 : 0x80 ≤ cp := by
    unfold is_dakuten at h
    simp at h
    omega
  have hc := non_ascii_not_ctrl cp h80
  have hp := non_ascii_not_print cp h80
  have hst : (is_skin cp || is_tag cp) = false := by
    unfold is_dakuten at h
    simp at h
    unfold is_skin is_tag
    simp
    omega
  simp [hc, hp, hst, h]

/-- A regional indicator is two cells even when isolated. -/
theorem w1_ri (cp : Nat) (h : is_ri cp = true) : w1 cp = W1.two := by
  unfold w1
  have h80 : 0x80 ≤ cp := by
    unfold is_ri at h
    simp at h
    omega
  have hc := non_ascii_not_ctrl cp h80
  have hp := non_ascii_not_print cp h80
  have hst : (is_skin cp || is_tag cp) = false := by
    unfold is_ri at h
    simp at h
    unfold is_skin is_tag
    simp
    omega
  have hd : is_dakuten cp = false := by
    unfold is_ri at h
    simp at h
    unfold is_dakuten
    simp
    omega
  simp [hc, hp, hst, hd, h]

/-- A non-control width is always `0`, `1`, or `2`. -/
theorem w1_valid (cp : Nat) (h : w1 cp ≠ W1.none) :
    w1 cp = W1.zero ∨ w1 cp = W1.one ∨ w1 cp = W1.two := by
  cases hw : w1 cp
  · simp [hw] at h
  · simp
  · simp
  · simp

/-- The five override classes are pairwise disjoint with ASCII, so the `if`
    chain can never shadow an override. -/
theorem skin_not_ascii (cp : Nat) (h : is_skin cp = true) :
    is_ctrl cp = false ∧ is_print cp = false := by
  unfold is_skin at h
  simp at h
  have h80 : 0x80 ≤ cp := by omega
  exact ⟨non_ascii_not_ctrl cp h80, non_ascii_not_print cp h80⟩

theorem dakuten_not_skin_or_tag (cp : Nat) (h : is_dakuten cp = true) :
    (is_skin cp || is_tag cp) = false := by
  unfold is_dakuten at h
  simp at h
  unfold is_skin is_tag
  simp
  omega

theorem ri_not_skin_or_tag (cp : Nat) (h : is_ri cp = true) :
    (is_skin cp || is_tag cp) = false := by
  unfold is_ri at h
  simp at h
  unfold is_skin is_tag
  simp
  omega

theorem ri_not_dakuten (cp : Nat) (h : is_ri cp = true) : is_dakuten cp = false := by
  unfold is_ri at h
  simp at h
  unfold is_dakuten
  simp
  omega

/-- Concrete golden checks (evaluated by `decide`). -/
example : w1 0x1F3FB = W1.zero := by decide
example : w1 0x1F3FF = W1.zero := by decide
example : w1 0x1F1FA = W1.two := by decide
example : w1 0x1F1FF = W1.two := by decide
example : w1 0xFF9E = W1.one := by decide
example : w1 0xFF9F = W1.one := by decide
example : w1 0xE007F = W1.zero := by decide
example : w1 0x41 = W1.one := by decide     -- 'A'
example : w1 0x0A = W1.none := by decide    -- LF
example : w1 0x7F = W1.none := by decide    -- DEL

end Width
