# vtty_codec

<!-- cargo-rdme start -->

Compact `no_std` binary codec, `serde`-backed via `postcard`.

[`encode_to_vec`](https://docs.rs/vtty_codec/latest/vtty_codec/decoder/fn.encode_to_vec.html) turns a `serde` `Serialize` value into a canonical byte
stream and [`decode_from_slice`](https://docs.rs/vtty_codec/latest/vtty_codec/decoder/fn.decode_from_slice.html) turns it back. Any `serde` type
round-trips; `vtty_core` and `vtty_status` implement `Serialize`/
`Deserialize` behind their `serde` features (enabled here).

## Usage

```rust
use vtty_codec::{decode_from_slice, encode_to_vec};

let bytes = encode_to_vec(&vec![1u32, 2, 3])?;
assert_eq!(decode_from_slice::<Vec<u32>>(&bytes)?, vec![1, 2, 3]);
```

## Wire format

The [`postcard`](https://docs.rs/postcard/latest/postcard/) format:

- Integers: LEB128 varint (signed values zigzag-encoded).
- Floats: IEEE-754 bit patterns, little-endian.
- `bool`: one byte, `0` or `1`.
- `char`: its `u32` code point, varint.
- `()`: zero bytes.
- Slices, strings and collections: a varint item/byte count followed by
  the items.
- Enums: a varint variant index followed by the payload.
- `Option`: one byte tag (`0`/`1`) followed by the value.

## Guarantees

Encoding never allocates beyond the encoded size or panics. Decoding
allocates only in proportion to the bytes actually read, so a bogus length
prefix cannot force a large allocation: `postcard` fails on the truncated
input instead.

<!-- cargo-rdme end -->

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.
