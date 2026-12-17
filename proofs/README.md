# proofs

Lean 4 formal verification of the `vtty` workspace's byte scanners and width
model. One Lake project, two libraries.

Build with:

```bash
lake build
```

## Libraries

- **`Simd`** — the SWAR/SIMD byte scanners from `vtty_simd` (`Simd.Swar`,
  `Simd.Lanes`), modeled as pure `BitVec 64` functions and proved exact,
  complete, first-hit-sound, and high-bits-only against their scalar
  predicates.
- **`Width`** — the three-layer width model from `vtty_width` (`WIDTH-MODEL.md`):
  - `Width.W1` — Layer 1 (`w₁`): ASCII partition and the four terminal
    overrides, proved disjoint and exact.
  - `Width.Emoji` — Layer 2 (`w₂`): the UTS #51 merge rules and conformance
    signatures.
  - `Width.Theorem1` — the non-compositionality theorem (`W` depends on
    `(text, B)`, not `text` alone).
  - `Width.Spec` — a self-contained re-statement, including `spliceOffset`
    with prefix preservation, erased-span annihilation, and strict
    monotonicity (under `hdiff`).

## Golden cross-check

Two cross-checks, each a Rust example + a Lean module computing the same
numbers; the outputs must match byte-for-byte:

```bash
# SIMD first-hit indices (Rust side in vtty_simd/examples/golden.rs):
cargo run --example golden -p vtty_simd --quiet > /tmp/simd.rs.txt
lake env lean SimdGolden.lean > /tmp/simd.lean.txt
diff <(tr -d '[:space:]' < /tmp/simd.rs.txt) <(tr -d '[:space:]' < /tmp/simd.lean.txt)

# Width cell widths (Rust side in vtty_width/examples/golden.rs):
cargo run --example golden -p vtty_width --quiet > /tmp/width.rs.txt
lake env lean WidthGolden.lean > /tmp/width.lean.txt
diff <(tr -d '[:space:]' < /tmp/width.rs.txt) <(tr -d '[:space:]' < /tmp/width.lean.txt)
```
