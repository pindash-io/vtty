<div align="center">

# vtty_core

**Perform contract and terminal model types**

[![crates.io](https://img.shields.io/crates/v/vtty_core.svg)](https://crates.io/crates/vtty_core)
[![docs.rs](https://docs.rs/vtty_core/badge.svg)](https://docs.rs/vtty_core)
[![Apache 2.0 or MIT license.](https://img.shields.io/badge/license-Apache--2.0_OR_MIT-blue.svg)](#license)
[![Build status](https://github.com/pindash-io/vtty/workflows/CI/badge.svg)](https://github.com/pindash-io/vtty/actions)
[![dependency status](https://deps.rs/crate/vtty_core/latest/status.svg)](https://deps.rs/crate/vtty_core)

</div>

<!-- cargo-rdme start -->

`Perform` contract, terminal model types and the `State` sink.

Every `vtty` crate speaks these types: the [`Perform`](https://docs.rs/vtty_core/latest/vtty_core/perform/trait.Perform.html) callback contract a
parser dispatches into, the owned [`Event`](https://docs.rs/vtty_core/latest/vtty_core/event/enum.Event.html)/[`Recording`](https://docs.rs/vtty_core/latest/vtty_core/event/struct.Recording.html) mirror of it, the
model enums and bitflags (`ColorId`, `SgrFlags`, `Charset`, `TermFlags`,
`KittyFlags`, `MouseButton`, …), the reply formatters, and the reference
byte-cursor [`State`](https://docs.rs/vtty_core/latest/vtty_core/state/struct.State.html) sink.

There is no parser here: `vtty` supplies that.

## Features

- `reply`: DECRQSS/DECRQM/XTGETTCAP answer formatting (`Reply`).
- `termcap`: XTGETTCAP terminfo capability table (`Cap`/`CapValue`);
  implies `reply`.

## Usage

[`Recording`](https://docs.rs/vtty_core/latest/vtty_core/event/struct.Recording.html) is a [`Perform`](https://docs.rs/vtty_core/latest/vtty_core/perform/trait.Perform.html) sink that keeps the events instead of drawing
them:

```rust
use vtty_core::{Event, Perform, Recording};

let mut rec = Recording::default();
rec.print_bytes(b"hi");
rec.execute(b'\n');

assert_eq!(
    rec.events,
    vec![Event::PrintBytes(b"hi".to_vec()), Event::Execute(b'\n')],
);
```

## Stability

`#[non_exhaustive]` marks enums that mirror a still-growing external
vocabulary, so a future variant cannot break a downstream `match` in
silence. Closed sets such as [`ColorSpec`](https://docs.rs/vtty_core/latest/vtty_core/style/enum.ColorSpec.html) and [`SgrEffect`](https://docs.rs/vtty_core/latest/vtty_core/style/enum.SgrEffect.html) stay
exhaustive. Types with public fields stay constructible by struct
literal, so they are never `#[non_exhaustive]`.

<!-- cargo-rdme end -->

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](../../LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](../../LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.
