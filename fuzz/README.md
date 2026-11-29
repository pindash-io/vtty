# Fuzzing

Differential fuzzing against reference parsers, plus a robustness target.

## Targets

| target              | comparison                                             | status |
| ---                 | ---                                                    | ---    |
| `differential`      | vtty (scalar) vs `vte`                                 | stable |
| `differential-simd` | vtty (SIMD) vs `vte`                                   | stable |
| `differential-rio`  | vtty vs `rio-vt`                                       | stable |
| `robustness`        | no-panic for vtty/vte/vt100/vtparse/rio-vt             | stable |
| `random`            | structured random VT bytes, vtty vs vte                | stable |
| `codec`             | event/parser/state encode→decode round-trip + no-panic | stable |
| `screen`            | `Screen` invariants after every chunk                  | stable |

## Setup

```bash
cargo install cargo-fuzz
rustup toolchain install nightly
```

## Run

```bash
cargo fuzz run differential
cargo fuzz run differential-simd
cargo fuzz run differential-rio
cargo fuzz run robustness
cargo fuzz run random
cargo fuzz run codec
cargo fuzz run screen
```

## Seed corpus

`fuzz/seeds/` holds hand-picked VT streams (truecolor repaint, OSC clipboard, DCS/Sixel, bracketed paste, UTF-8 runs, CSI param edge cases) to give the byte-mutation targets a head start. Seed a target's corpus before running:

```bash
mkdir -p fuzz/corpus/differential
cp fuzz/seeds/* fuzz/corpus/differential/
cargo fuzz run differential
```

## Known divergences (filtered)

Shared by the `vte`/`rio-vt` targets (`fuzz/src/lib.rs`):

- `0x7f` `DEL`: vtty dispatches it as a C0 control, vte prints it.
- Raw 8-bit C1 (`0x80..=0x9f`): vtty follows DEC's "anywhere" rule; vte drops them inside escape sequences (ground-state introducers diverge too).
- `ESC X` / `ESC ^` / `ESC _` (`SOS`/`PM`/`APC`): vtty dispatches hook/put/unhook (kitty graphics), vte drops them.
- rio-vt allows four intermediates; vtty/vte cap at two (filtered only in the `differential-rio` target).
- rio-vt's SIMD UTF-8 decoder (the C++ `simdutf` backend) decodes malformed ground-state UTF-8 wrongly on x86_64; it reports a wrong error offset, corrupting the decode of valid glyphs *before* the error. vtty and vte (and rio-vt's own scalar path) decode these correctly, so the `differential-rio` target skips inputs with malformed ground-state UTF-8 (`has_rio_utf8_simd_divergence`). Root cause: rio-vt bundles `simdutf` 7.7.1, whose SIMD error-offset recovery (`rewind_and_*`) reports the error position wrongly; this was fixed in the 9.x series (ghostty vendors 9.0.0 with the same `convert_utf8_to_utf32_with_errors` + `MaximalSubpart` call pattern and is unaffected).

UTF-8 decode is otherwise **not** filtered: vtty, vte and rio-vt all implement W3C "Substitution of Maximal Subparts" (each invalid maximal subpart becomes one U+FFFD; a standalone C1 byte keeps `execute` semantics), so well-formed UTF-8 (and, on non-x86_64 targets, malformed UTF-8 too) decodes identically across all three and needs no special-casing.

`vtparse` is not used as a differential baseline: its state machine diverges from DEC/vte (`CsiParam::P` fuses separators/private markers/intermediates, invalid UTF-8 is dropped instead of U+FFFD-replaced, a leading `:` enters CsiIgnore, empty OSC/CSI params differ). It is still run in `robustness` as a no-panic check only.
