/-
Copyright © Fangdun Tsai <fundon@pindash.io>
SPDX-License-Identifier: Apache-2.0 OR MIT
-/

import Std.Tactic.BVDecide

/-!
# vtty_simd SWAR scanner verification

The byte scanners in `vtty_simd/src/swar.rs` are modeled here as pure
`BitVec 64` functions, and each is proved correct against its scalar predicate.
The shared byte predicates and the SIMD per-lane formulas live in `Simd.lean`
(the SIMD path), which imports this module.

## Summary of the properties

- **Exactness** (`maskCorrect`): every byte lane is `0x80` iff the predicate
  holds there. Holds for `ge_mask` (for `K < 0x80`), `non_ascii_mask`, and
  `non_printable_mask`.
- **Completeness** (`maskComplete`): every byte that satisfies the predicate
  is flagged. Holds for all masks.
- **First-hit soundness** (`firstHitSound`): the *lowest-index* flagged byte is
  always a real match. Holds for all masks.
- **High-bits-only** (`maskHighBitsOnly`): the `first_stop_word` invariant
  (`stop & !0x80 = 0`), so `trailing_zeros >> 3` recovers the byte index.

The SWAR masks other than `ge_mask`/`non_ascii_mask`/`non_printable_mask` are
*complete and first-hit-sound but not exact*: their `wrapping_sub` borrows
across byte boundaries, so a control/zero byte can set a false-positive high
bit on the *following* byte. This is harmless for the scanners because
`first_stop_word` recovers the first hit as `trailing_zeros >> 3`, and a false
positive is always preceded (in the same word) by a real hit. The SIMD path
(`Simd.lean`) has no such borrows and is exact.
-/

namespace Simd

-- 64-bit splats (constants.rs)
abbrev splat01 : BitVec 64 := 0x0101010101010101#64
abbrev splat80 : BitVec 64 := 0x8080808080808080#64
abbrev splatSpace : BitVec 64 := 0x2020202020202020#64
abbrev splatC0C1 : BitVec 64 := 0x6060606060606060#64

-- Little-endian byte-lane extraction.
def byte (w : BitVec 64) (i : Nat) : BitVec 8 := (w >>> (8 * i)).extractLsb 7 0

-- Splat a byte into all eight lanes.
def splat (b : BitVec 8) : BitVec 64 := splat01 * b.zeroExtend 64

-- Scalar byte predicates (byte.rs), as `Bool` so `bv_decide` sees bit-level terms.
def isNonPrintable (b : BitVec 8) : Bool := b < 0x20#8 ∨ b ≥ 0x7f#8
def isNonAscii (b : BitVec 8) : Bool := b ≥ 0x80#8
def isDigit (b : BitVec 8) : Bool := 0x30#8 ≤ b ∧ b ≤ 0x39#8
def isKeycapBase (b : BitVec 8) : Bool := isDigit b ∨ b = 0x23#8 ∨ b = 0x2a#8
def isNonPlainAscii (b : BitVec 8) : Bool := isNonPrintable b ∨ isKeycapBase b
def isC0orC1 (b : BitVec 8) : Bool := (b &&& 0x60#8) = 0#8
def isOscBoundary (b : BitVec 8) : Bool := isC0orC1 b ∨ b = 0x3b#8
def isDcsBoundary (b : BitVec 8) : Bool := b ≥ 0x7f#8 ∨ b = 0x18#8 ∨ b = 0x1a#8 ∨ b = 0x1b#8
def isEsc (b : BitVec 8) : Bool := b = 0x1b#8

-- SWAR masks (swar.rs)
def swarByteEq (w : BitVec 64) (b : BitVec 8) : BitVec 64 :=
  let x := w ^^^ splat b
  (x - splat01) &&& ~~~x &&& splat80

def geMask (w : BitVec 64) (k : BitVec 8) : BitVec 64 :=
  (w &&& splat80) ||| (((w ||| splat80) - splat k) &&& splat80)

def nonPrintableMask (w : BitVec 64) : BitVec 64 :=
  let low := w &&& ~~~splat80
  let lt20 := ~~~((low ||| splat80) - splatSpace)
  let eq7f := low + splat01
  (w ||| lt20 ||| eq7f) &&& splat80

def nonAsciiMask (w : BitVec 64) : BitVec 64 :=
  w &&& splat80

def keycapBaseMask (w : BitVec 64) : BitVec 64 :=
  let digits := geMask w 0x30#8 &&& ~~~geMask w 0x3a#8
  digits ||| swarByteEq w 0x23#8 ||| swarByteEq w 0x2a#8

def nonPlainAsciiMask (w : BitVec 64) : BitVec 64 :=
  nonPrintableMask w ||| keycapBaseMask w

def oscStopMask (w : BitVec 64) : BitVec 64 :=
  swarByteEq (w &&& splatC0C1) 0#8 ||| swarByteEq w 0x3b#8

def dcsStopMask (w : BitVec 64) : BitVec 64 :=
  let low := w &&& ~~~splat80
  let eq7f := low + splat01
  ((w ||| eq7f) &&& splat80)
    ||| swarByteEq w 0x18#8
    ||| swarByteEq (w &&& ~~~splat01) 0x1a#8

-- Exactness: every lane is `0x80` iff the predicate holds there.
def maskCorrect (mask : BitVec 64 → BitVec 64) (pred : BitVec 8 → Bool)
    (w : BitVec 64) : Prop :=
  (byte (mask w) 0 = if pred (byte w 0) then 0x80#8 else 0#8) ∧
  (byte (mask w) 1 = if pred (byte w 1) then 0x80#8 else 0#8) ∧
  (byte (mask w) 2 = if pred (byte w 2) then 0x80#8 else 0#8) ∧
  (byte (mask w) 3 = if pred (byte w 3) then 0x80#8 else 0#8) ∧
  (byte (mask w) 4 = if pred (byte w 4) then 0x80#8 else 0#8) ∧
  (byte (mask w) 5 = if pred (byte w 5) then 0x80#8 else 0#8) ∧
  (byte (mask w) 6 = if pred (byte w 6) then 0x80#8 else 0#8) ∧
  (byte (mask w) 7 = if pred (byte w 7) then 0x80#8 else 0#8)

-- Completeness: every matching byte is flagged.
def maskComplete (mask : BitVec 64 → BitVec 64) (pred : BitVec 8 → Bool)
    (w : BitVec 64) : Prop :=
  (pred (byte w 0) → byte (mask w) 0 = 0x80#8) ∧
  (pred (byte w 1) → byte (mask w) 1 = 0x80#8) ∧
  (pred (byte w 2) → byte (mask w) 2 = 0x80#8) ∧
  (pred (byte w 3) → byte (mask w) 3 = 0x80#8) ∧
  (pred (byte w 4) → byte (mask w) 4 = 0x80#8) ∧
  (pred (byte w 5) → byte (mask w) 5 = 0x80#8) ∧
  (pred (byte w 6) → byte (mask w) 6 = 0x80#8) ∧
  (pred (byte w 7) → byte (mask w) 7 = 0x80#8)

-- The mask only sets byte high bits (the `first_stop_word` invariant, so
-- `trailing_zeros >> 3` recovers the byte index).
def maskHighBitsOnly (mask : BitVec 64 → BitVec 64) (w : BitVec 64) : Prop :=
  (mask w &&& ~~~splat80) = 0#64

-- First-hit soundness: the lowest-index flagged byte is a real match (so the
-- scan never stops at a borrow false positive).
def firstHitSound (mask : BitVec 64 → BitVec 64) (pred : BitVec 8 → Bool)
    (w : BitVec 64) : Prop :=
  (byte (mask w) 0 = 0x80#8 → pred (byte w 0)) ∧
  (byte (mask w) 0 = 0#8 → byte (mask w) 1 = 0x80#8 → pred (byte w 1)) ∧
  (byte (mask w) 0 = 0#8 → byte (mask w) 1 = 0#8 → byte (mask w) 2 = 0x80#8 → pred (byte w 2)) ∧
  (byte (mask w) 0 = 0#8 → byte (mask w) 1 = 0#8 → byte (mask w) 2 = 0#8 →
    byte (mask w) 3 = 0x80#8 → pred (byte w 3)) ∧
  (byte (mask w) 0 = 0#8 → byte (mask w) 1 = 0#8 → byte (mask w) 2 = 0#8 →
    byte (mask w) 3 = 0#8 → byte (mask w) 4 = 0x80#8 → pred (byte w 4)) ∧
  (byte (mask w) 0 = 0#8 → byte (mask w) 1 = 0#8 → byte (mask w) 2 = 0#8 →
    byte (mask w) 3 = 0#8 → byte (mask w) 4 = 0#8 → byte (mask w) 5 = 0x80#8 → pred (byte w 5)) ∧
  (byte (mask w) 0 = 0#8 → byte (mask w) 1 = 0#8 → byte (mask w) 2 = 0#8 →
    byte (mask w) 3 = 0#8 → byte (mask w) 4 = 0#8 → byte (mask w) 5 = 0#8 →
    byte (mask w) 6 = 0x80#8 → pred (byte w 6)) ∧
  (byte (mask w) 0 = 0#8 → byte (mask w) 1 = 0#8 → byte (mask w) 2 = 0#8 →
    byte (mask w) 3 = 0#8 → byte (mask w) 4 = 0#8 → byte (mask w) 5 = 0#8 →
    byte (mask w) 6 = 0#8 → byte (mask w) 7 = 0x80#8 → pred (byte w 7))

-- Exact masks.

theorem geMask_correct (w : BitVec 64) (k : BitVec 8) :
    k < 0x80#8 → maskCorrect (fun w => geMask w k) (fun x => k ≤ x) w := by
  intro hk
  unfold maskCorrect geMask byte splat
  bv_decide

theorem nonAsciiMask_correct (w : BitVec 64) :
    maskCorrect nonAsciiMask isNonAscii w := by
  unfold maskCorrect nonAsciiMask isNonAscii byte
  bv_decide

theorem nonPrintableMask_correct (w : BitVec 64) :
    maskCorrect nonPrintableMask isNonPrintable w := by
  unfold maskCorrect nonPrintableMask isNonPrintable byte
  bv_decide

-- Completeness: every matching byte is flagged (all masks).

theorem swarByteEq_complete (w : BitVec 64) (b : BitVec 8) :
    maskComplete (fun w => swarByteEq w b) (fun x => x = b) w := by
  unfold maskComplete swarByteEq byte splat
  bv_decide

theorem geMask_complete (w : BitVec 64) (k : BitVec 8) :
    k < 0x80#8 → maskComplete (fun w => geMask w k) (fun x => k ≤ x) w := by
  intro hk
  unfold maskComplete geMask byte splat
  bv_decide

theorem nonPrintableMask_complete (w : BitVec 64) :
    maskComplete nonPrintableMask isNonPrintable w := by
  unfold maskComplete nonPrintableMask isNonPrintable byte
  bv_decide

theorem nonAsciiMask_complete (w : BitVec 64) :
    maskComplete nonAsciiMask isNonAscii w := by
  unfold maskComplete nonAsciiMask isNonAscii byte
  bv_decide

theorem keycapBaseMask_complete (w : BitVec 64) :
    maskComplete keycapBaseMask isKeycapBase w := by
  unfold maskComplete keycapBaseMask geMask swarByteEq isKeycapBase isDigit byte splat
  bv_decide

theorem nonPlainAsciiMask_complete (w : BitVec 64) :
    maskComplete nonPlainAsciiMask isNonPlainAscii w := by
  unfold maskComplete nonPlainAsciiMask nonPrintableMask keycapBaseMask
    geMask swarByteEq isNonPlainAscii isNonPrintable isKeycapBase isDigit byte splat
  bv_decide

theorem oscStopMask_complete (w : BitVec 64) :
    maskComplete oscStopMask isOscBoundary w := by
  unfold maskComplete oscStopMask swarByteEq isOscBoundary isC0orC1 byte splat
  bv_decide

theorem dcsStopMask_complete (w : BitVec 64) :
    maskComplete dcsStopMask isDcsBoundary w := by
  unfold maskComplete dcsStopMask swarByteEq isDcsBoundary byte splat
  bv_decide

-- First-hit soundness: the first flagged byte is real (borrow-prone masks).

theorem swarByteEq_firstHit (w : BitVec 64) (b : BitVec 8) :
    firstHitSound (fun w => swarByteEq w b) (fun x => x = b) w := by
  unfold firstHitSound swarByteEq byte splat
  bv_decide

theorem nonPrintableMask_firstHit (w : BitVec 64) :
    firstHitSound nonPrintableMask isNonPrintable w := by
  unfold firstHitSound nonPrintableMask isNonPrintable byte
  bv_decide

theorem keycapBaseMask_firstHit (w : BitVec 64) :
    firstHitSound keycapBaseMask isKeycapBase w := by
  unfold firstHitSound keycapBaseMask geMask swarByteEq isKeycapBase isDigit byte splat
  bv_decide

theorem nonPlainAsciiMask_firstHit (w : BitVec 64) :
    firstHitSound nonPlainAsciiMask isNonPlainAscii w := by
  unfold firstHitSound nonPlainAsciiMask nonPrintableMask keycapBaseMask
    geMask swarByteEq isNonPlainAscii isNonPrintable isKeycapBase isDigit byte splat
  bv_decide

theorem oscStopMask_firstHit (w : BitVec 64) :
    firstHitSound oscStopMask isOscBoundary w := by
  unfold firstHitSound oscStopMask swarByteEq isOscBoundary isC0orC1 byte splat
  bv_decide

theorem dcsStopMask_firstHit (w : BitVec 64) :
    firstHitSound dcsStopMask isDcsBoundary w := by
  unfold firstHitSound dcsStopMask swarByteEq isDcsBoundary byte splat
  bv_decide

-- High-bits-only invariant (all masks).

theorem swarByteEq_highBits (w : BitVec 64) (b : BitVec 8) :
    maskHighBitsOnly (fun w => swarByteEq w b) w := by
  unfold maskHighBitsOnly swarByteEq splat
  bv_decide

theorem geMask_highBits (w : BitVec 64) (k : BitVec 8) :
    maskHighBitsOnly (fun w => geMask w k) w := by
  unfold maskHighBitsOnly geMask splat
  bv_decide

theorem nonPrintableMask_highBits (w : BitVec 64) :
    maskHighBitsOnly nonPrintableMask w := by
  unfold maskHighBitsOnly nonPrintableMask
  bv_decide

theorem nonAsciiMask_highBits (w : BitVec 64) :
    maskHighBitsOnly nonAsciiMask w := by
  unfold maskHighBitsOnly nonAsciiMask
  bv_decide

theorem keycapBaseMask_highBits (w : BitVec 64) :
    maskHighBitsOnly keycapBaseMask w := by
  unfold maskHighBitsOnly keycapBaseMask geMask swarByteEq splat
  bv_decide

theorem nonPlainAsciiMask_highBits (w : BitVec 64) :
    maskHighBitsOnly nonPlainAsciiMask w := by
  unfold maskHighBitsOnly nonPlainAsciiMask nonPrintableMask keycapBaseMask geMask swarByteEq splat
  bv_decide

theorem oscStopMask_highBits (w : BitVec 64) :
    maskHighBitsOnly oscStopMask w := by
  unfold maskHighBitsOnly oscStopMask swarByteEq splat
  bv_decide

theorem dcsStopMask_highBits (w : BitVec 64) :
    maskHighBitsOnly dcsStopMask w := by
  unfold maskHighBitsOnly dcsStopMask swarByteEq splat
  bv_decide

end Simd
