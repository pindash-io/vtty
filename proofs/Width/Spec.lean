/-
Copyright © Fangdun Tsai <fundon@pindash.io>
SPDX-License-Identifier: Apache-2.0 OR MIT
-/

/-
  Formal Specification & Proofs for `vtty_width` Three-Layer Width Model
  Compatible with Lean 4 (std-free, self-contained).
-/

namespace Width

/-! ## 1. Layer 1: Cell Width & ASCII Fast Path -/

/-- Valid terminal cell advance width: 0 (combining/control), 1 (narrow), or 2 (wide). -/
abbrev CellWidth := { w : Nat // w ≤ 2 }

def wZero : CellWidth := ⟨0, by decide⟩
def wOne  : CellWidth := ⟨1, by decide⟩
def wTwo  : CellWidth := ⟨2, by decide⟩

/-- Layer 1 character classification abstraction. -/
inductive CharClass where
  | plainAscii      -- 0x20..=0x7e minus keycap bases ('0'..'9', '#', '*')
  | keycapBase      -- '0'..'9', '#', '*'
  | control         -- C0 / C1 controls
  | wide            -- CJK / Emoji_Presentation / isolated skin-tone modifier
  | zeroMark        -- Combining marks, selectors, ZWJ, tag specs
  | narrowOther     -- Latin-1, ambiguous (non-CJK mode), halfwidth sound marks
  deriving DecidableEq, Repr

/-- Layer 1 intrinsic single-codepoint width `w₁`. -/
def layer1Width : CharClass → CellWidth
  | .plainAscii  => wOne
  | .keycapBase  => wOne
  | .control     => wZero
  | .wide        => wTwo
  | .zeroMark    => wZero
  | .narrowOther => wOne

/-- Theorem 1 (ASCII Fast Path Soundness):
    Any run of `plainAscii` characters yields a list of `1`s of the exact same length,
    and its total width equals its byte/char length. -/
theorem plain_ascii_run_widths (n : Nat) :
    (List.replicate n (layer1Width .plainAscii).val).sum = n := by
  induction n with
  | zero => rfl
  | succ k _ =>
    simp [List.replicate, List.sum_cons, layer1Width, wOne, Nat.add_comm]

/-! ## 2. Layer 2: Multi-Codepoint Sequence (UTS #51 / Grapheme) -/

/-- A closed grapheme/emoji run has a finalized lead width (`1` or `2`, or `0` for
    controls/lone selectors) followed by `k` zero-width continuation codepoints. -/
structure ClosedRun where
  leadWidth : CellWidth
  continuations : Nat

/-- Layer 2 emitted widths for a closed run: `[leadWidth, 0, 0, ...]`. -/
def ClosedRun.widths (r : ClosedRun) : List Nat :=
  r.leadWidth.val :: List.replicate r.continuations 0

/-- Theorem 2a (Char-Count Conservation):
    Every codepoint in a run receives exactly one width entry (`1 + continuations`). -/
theorem closed_run_length (r : ClosedRun) :
    r.widths.length = 1 + r.continuations := by
  simp [ClosedRun.widths, List.length_replicate, Nat.add_comm]

/-- Theorem 2b (Cluster Width Collapse):
    All continuation codepoints contribute 0 cells; total cluster width equals `leadWidth ≤ 2`. -/
theorem closed_run_sum (r : ClosedRun) :
    r.widths.sum = r.leadWidth.val ∧ r.widths.sum ≤ 2 := by
  have hrep : (List.replicate r.continuations 0).sum = 0 := by
    induction r.continuations with
    | zero => rfl
    | succ k ih => simp [List.replicate, List.sum_cons, ih]
  constructor
  · simp [ClosedRun.widths, List.sum_cons, hrep]
  · simp [ClosedRun.widths, List.sum_cons, hrep, r.leadWidth.property]

/-! ## 3. Layer 3: Write-Order Boundary Splicing (`write_order.rs`) -/

/-- Exact Lean translation of `vtty_width::write_order::splice_offset`.
    Splices offset `t` across an edit over `[pos, endPos)` with signed shift `diff`. -/
def spliceOffset (t pos endPos : Nat) (diff : Int) : Option Nat :=
  if t < pos then
    some t
  else if t ≥ endPos then
    some (((t : Int) + diff).toNat)
  else
    none

/-- Theorem 3a (Prefix Preservation):
    Offsets strictly before the edit start `pos` are invariant. -/
theorem spliceOffset_prefix {t pos endPos : Nat} {diff : Int} (h : t < pos) :
    spliceOffset t pos endPos diff = some t := by
  simp [spliceOffset, h]

/-- Theorem 3b (Erased-Span Annihilation):
    Offsets inside `[pos, endPos)` are dropped (`none`). -/
theorem spliceOffset_erased {t pos endPos : Nat} {diff : Int}
    (h1 : pos ≤ t) (h2 : t < endPos) :
    spliceOffset t pos endPos diff = none := by
  have hnot1 : ¬ (t < pos) := Nat.not_lt.mpr h1
  have hnot2 : ¬ (t ≥ endPos) := Nat.not_le.mpr h2
  simp [spliceOffset, hnot1, hnot2]

/-- Theorem 3c (Strict Monotonicity Preservation):
    For any valid edit `diff ≥ -(endPos - pos)` (i.e. removing at most `endPos - pos` bytes),
    `spliceOffset` preserves strict ordering `t₁ < t₂ → t₁' < t₂'`.
    This proves `SplitBoundaries.markers` remains strictly sorted without re-sorting.

    The `hdiff` hypothesis is essential: without it, the `toNat` clamp at 0 makes
    the map non-injective (two offsets can both map to 0). -/
theorem spliceOffset_strict_mono
    {t₁ t₂ pos endPos : Nat} {diff : Int}
    (hdiff : (endPos : Int) + diff ≥ (pos : Int))
    (hlt : t₁ < t₂)
    {r₁ r₂ : Nat}
    (hs₁ : spliceOffset t₁ pos endPos diff = some r₁)
    (hs₂ : spliceOffset t₂ pos endPos diff = some r₂) :
    r₁ < r₂ := by
  unfold spliceOffset at hs₁ hs₂
  split at hs₁
  · -- Case 1: t₁ < pos
    rename_i h₁_lt
    injection hs₁ with hr₁
    subst hr₁
    split at hs₂
    · -- Subcase 1a: t₂ < pos
      injection hs₂ with hr₂
      subst hr₂
      exact hlt
    · -- Subcase 1b: t₂ ≥ endPos
      split at hs₂
      · rename_i _ h₂_ge
        injection hs₂ with hr₂
        subst hr₂
        have hnn : 0 ≤ (t₂ : Int) + diff := by omega
        have hlti : (t₁ : Int) < (t₂ : Int) + diff := by omega
        have hlti' : (t₁ : Int) < (((t₂ : Int) + diff).toNat : Int) := by
          rw [Int.toNat_of_nonneg hnn]
          exact hlti
        exact Int.ofNat_lt.mp hlti'
      · contradiction
  · -- Case 2: t₁ ≥ endPos
    split at hs₁
    · rename_i _ h₁_ge
      injection hs₁ with hr₁
      subst hr₁
      have h₂_not_lt : ¬ (t₂ < pos) := by omega
      have h₂_ge : t₂ ≥ endPos := by omega
      simp [h₂_not_lt, h₂_ge] at hs₂
      subst r₂
      have hnn₁ : 0 ≤ (t₁ : Int) + diff := by omega
      have hnn₂ : 0 ≤ (t₂ : Int) + diff := by omega
      have hlti : (t₁ : Int) + diff < (t₂ : Int) + diff := by omega
      have hlti' :
          (((t₁ : Int) + diff).toNat : Int) < (((t₂ : Int) + diff).toNat : Int) := by
        rw [Int.toNat_of_nonneg hnn₁, Int.toNat_of_nonneg hnn₂]
        exact hlti
      exact Int.ofNat_lt.mp hlti'
    · contradiction

/-- Theorem 3d (No Clamp in the Safe Region):
    A valid edit (`hdiff`) keeps every shifted offset `t + diff` non-negative for
    `t ≥ endPos`, so `toNat` is the identity — the clamp at 0 never fires. -/
theorem spliceOffset_nonneg
    {t pos endPos : Nat} {diff : Int}
    (hdiff : (endPos : Int) + diff ≥ (pos : Int))
    (h_ge : t ≥ endPos) :
    0 ≤ (t : Int) + diff := by
  omega

/-- Counterexamples: without `hdiff`, the `toNat` clamp at 0 makes `spliceOffset`
    non-injective — two distinct offsets (`5` and `6`) both map to `0`. -/
example : spliceOffset 5 0 0 (-10) = some 0 := by native_decide
example : spliceOffset 6 0 0 (-10) = some 0 := by native_decide

end Width
