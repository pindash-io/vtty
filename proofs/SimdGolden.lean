/-
Copyright © Fangdun Tsai <fundon@pindash.io>
SPDX-License-Identifier: Apache-2.0 OR MIT
-/

import Simd.Swar

/-!
# Golden cross-check against `vtty_simd/examples/golden.rs`

Computes the first-hit index of each SWAR mask over the same 8-byte words as
the Rust example, as one flat `List Nat` (non-printable, non-ASCII,
non-plain-ASCII, OSC boundary, DCS boundary — per word, in order).

Run both and `diff`:

```bash
# from the vtty_simd crate root:
cargo run --example golden -p vtty_simd --quiet > /tmp/simd.rs.txt
# from this directory:
lake env lean SimdGolden.lean > /tmp/simd.lean.txt
diff <(tr -d '[:space:]' < /tmp/simd.rs.txt) <(tr -d '[:space:]' < /tmp/simd.lean.txt)
```
-/

open Simd

-- First-hit byte index of a mask (0..7), or 8 when no byte is flagged; this
-- is exactly `first_stop_word`'s `trailing_zeros >> 3` on a high-bits-only mask.
def firstHit (m : BitVec 64) : Nat :=
  if byte m 0 = 0x80#8 then 0
  else if byte m 1 = 0x80#8 then 1
  else if byte m 2 = 0x80#8 then 2
  else if byte m 3 = 0x80#8 then 3
  else if byte m 4 = 0x80#8 then 4
  else if byte m 5 = 0x80#8 then 5
  else if byte m 6 = 0x80#8 then 6
  else if byte m 7 = 0x80#8 then 7
  else 8

-- The same words as `simd_golden.rs`, little-endian.
def cases : List (BitVec 64) := [
  0x2020202020202020#64,
  0x7f20202020202020#64,
  0x2020202020312020#64,
  0x2020202020232020#64,
  0x20202020202a2020#64,
  0x2020202020802020#64,
  0x20202020203b2020#64,
  0x2020202020182020#64,
  0x20202020201a2020#64,
  0x20202020201b2020#64,
  0x2020202020202001#64,
  0x1318181818181819#64
]

-- One flat list, in the same order as the Rust example.
#eval (cases.flatMap fun w =>
  [firstHit (nonPrintableMask w), firstHit (nonAsciiMask w), firstHit (nonPlainAsciiMask w),
   firstHit (oscStopMask w), firstHit (dcsStopMask w)])
