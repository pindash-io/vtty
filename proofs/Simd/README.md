# proofs/Simd

Lean 4 formal verification of the `vtty_simd` byte scanners.

Build with:

```bash
lake build
```

## Library

- **`Simd`** — the SWAR/SIMD byte scanners (`Simd.Swar`, `Simd.Simd`), modeled
  as pure `BitVec 64` functions and proved exact, complete, first-hit-sound,
  and high-bits-only against their scalar predicates.

## Golden cross-check

`SimdGolden.lean` and `vtty_simd/examples/golden.rs` compute the same first-hit
indices; the outputs must match byte-for-byte:

```bash
# from the vtty_simd crate root:
cargo run --example golden -p vtty_simd --quiet > /tmp/simd.rs.txt
# from this directory:
lake env lean SimdGolden.lean > /tmp/simd.lean.txt
diff <(tr -d '[:space:]' < /tmp/simd.rs.txt) <(tr -d '[:space:]' < /tmp/simd.lean.txt)
```
