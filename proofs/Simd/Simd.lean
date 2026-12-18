/-
Copyright © Fangdun Tsai <fundon@pindash.io>
SPDX-License-Identifier: Apache-2.0 OR MIT
-/

import Simd.Swar

/-!
# vtty_simd SIMD lane verification

The `classify_scan` arms in `vtty_simd/src/simd.rs` are per-lane vector ops
with no cross-lane borrow, so each is modeled as a `BitVec 8` formula and
proved *exact* against the shared scalar predicates from `Swar.lean`.

The vector kernels are:

- `NonPrintable`:   `(b - SPACE) > DEL - SPACE - 1` (wrapping subtract, unsigned `>`).
- `NonAscii`:       `b <s 0` (signed less-than, i.e. the high bit).
- `NonPlainAscii`:  non-printable, or a digit `(b - b'0') < 10`, or `#`/`*`.
- `Esc`:            `b == ESC`.
- `OscBoundary`:    `(b & C0_C1_MASK) == 0`, or `b == ';'`.
- `DcsBoundary`:    `b >= DEL`, `b == CAN`, or `(b & 0xfe) == SUB` (fuses SUB/ESC).
-/

namespace Simd

-- Per-lane formulas (simd.rs `classify_scan`).
def laneNonPrintable (b : BitVec 8) : Bool := (b - 0x20#8) > 0x5e#8
def laneDigits (b : BitVec 8) : Bool := (b - 0x30#8) < 10#8
def laneNonPlain (b : BitVec 8) : Bool :=
  laneNonPrintable b ∨ laneDigits b ∨ b = 0x23#8 ∨ b = 0x2a#8
def laneNonAscii (b : BitVec 8) : Bool := b.slt 0#8
def laneEsc (b : BitVec 8) : Bool := b = 0x1b#8
def laneOsc (b : BitVec 8) : Bool := (b &&& 0x60#8) = 0#8 ∨ b = 0x3b#8
def laneDcs (b : BitVec 8) : Bool := b ≥ 0x7f#8 ∨ b = 0x18#8 ∨ (b &&& 0xfe#8) = 0x1a#8

-- Each lane formula is exactly its scalar predicate.

theorem laneNonPrintable_correct (b : BitVec 8) :
    laneNonPrintable b = isNonPrintable b := by
  unfold laneNonPrintable isNonPrintable
  bv_decide

theorem laneDigits_correct (b : BitVec 8) :
    laneDigits b = isDigit b := by
  unfold laneDigits isDigit
  bv_decide

theorem laneNonPlain_correct (b : BitVec 8) :
    laneNonPlain b = isNonPlainAscii b := by
  unfold laneNonPlain laneNonPrintable laneDigits isNonPlainAscii isNonPrintable isKeycapBase isDigit
  bv_decide

theorem laneNonAscii_correct (b : BitVec 8) :
    laneNonAscii b = isNonAscii b := by
  unfold laneNonAscii isNonAscii
  bv_decide

theorem laneEsc_correct (b : BitVec 8) :
    laneEsc b = isEsc b := by
  unfold laneEsc isEsc
  bv_decide

theorem laneOsc_correct (b : BitVec 8) :
    laneOsc b = isOscBoundary b := by
  unfold laneOsc isOscBoundary isC0orC1
  bv_decide

theorem laneDcs_correct (b : BitVec 8) :
    laneDcs b = isDcsBoundary b := by
  unfold laneDcs isDcsBoundary
  bv_decide

end Simd
