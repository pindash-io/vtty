<div align="center">

# vtty

**DEC VT500 terminal parser**

[![crates.io](https://img.shields.io/crates/v/vtty.svg)](https://crates.io/crates/vtty)
[![docs.rs](https://docs.rs/vtty/badge.svg)](https://docs.rs/vtty)
[![Apache 2.0 or MIT license.](https://img.shields.io/badge/license-Apache--2.0_OR_MIT-blue.svg)](#license)
[![Build status](https://github.com/pindash-io/vtty/workflows/CI/badge.svg)](https://github.com/pindash-io/vtty/actions)
[![dependency status](https://deps.rs/crate/vtty/latest/status.svg)](https://deps.rs/crate/vtty)

</div>

<!-- cargo-rdme start -->

Zero-allocation, panic-free DEC VT500 terminal parser with SIMD scanning,
UTF-8 decoding, and `no_std` support.

`vtty` turns bytes into typed events via the `Perform` callback trait and
re-exports the terminal model types (`ColorId`, `SgrFlags`, `Charset`, …)
from `vtty_core`. The companion `vtty_codec` crate provides the compact
binary `Encode`/`Decode` implementations for the owned types.

The parser implements the DEC VT500 state machine from Paul Flo Williams'
[A parser for DEC's ANSI-compatible video terminals].

[A parser for DEC's ANSI-compatible video terminals]: https://vt100.net/emu/dec_ansi_parser

## Usage

```rust
use vtty::{Parser, Perform};

struct Screen;

impl Perform for Screen {
    fn print_bytes(&mut self, _s: &[u8]) { /* printable ASCII run */ }
    fn print(&mut self, _c: char) { /* non-ASCII code point */ }
    fn execute(&mut self, _b: u8) { /* \n \t \x1b … */ }
    fn csi_dispatch(&mut self, _params: &[i32], _sep: u16, _intermediates: &[u8], _final_byte: u8) {
        /* CSI Ps ; Ps final */
    }
    fn osc_dispatch(&mut self, _params: &[&[u8]], _bell: bool) { /* OSC */ }
}

let mut screen = Screen;
let mut parser = Parser::new();
parser.advance(&mut screen, b"\x1b[1;31mhello\x1b[0m");
```

With `simd` (default), the parser uses SIMD scanning and UTF-8
validation.

Fused callbacks ([`print_line`](https://docs.rs/vtty_core/latest/vtty_core/perform/trait.Perform.html#tymethod.print_line),
[`print_crlf_line`](https://docs.rs/vtty_core/latest/vtty_core/perform/trait.Perform.html#tymethod.print_crlf_line), and
[`print_cup`](https://docs.rs/vtty_core/latest/vtty_core/perform/trait.Perform.html#tymethod.print_cup)) collapse a printable run with its
trailing `\n`/`\r\n`/CUP into one callback; override them when the fused
form renders differently from the split one.

## Features

- Safety: `#![forbid(unsafe_code)]`; malformed PTY input never crashes.
- Zero-allocation: one `print_bytes` per ASCII run, one `print_codepoints`
  per non-ASCII run; CSI/OSC/DCS state is inline.
- `no_std`: `simd` (default) enables SIMD scanning and UTF-8 validation;
  `simd_transcode` adds the SIMD UTF-8 to UTF-32 path.
- UTF-8: maximal-subpart substitution; 8-bit C1 controls (DEC "anywhere").
- Wire protocols (on by default, opt out with `default-features = false`):
  `reply` (DECRQSS/DECRQM/XTGETTCAP), `termcap` (`Cap`/`CapValue`, implies
  `reply`), `status` (`OSC 7501` `ProgramStatus`).

## Test

```bash
cargo test -p vtty
cargo test -p vtty --test vt_differential -- --nocapture     # parity vs vte
cargo test -p vtty --test vt_differential_rio -- --nocapture # parity vs rio-vt
```

<!-- cargo-rdme end -->

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](../../LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](../../LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.
