# vtty_codec

<!-- cargo-rdme start -->

Compact `no_std` binary `Encode` and `Decode`.

[`Encode`](https://docs.rs/vtty_codec/latest/vtty_codec/traits/trait.Encode.html) turns a value into a canonical byte stream and [`Decode`](https://docs.rs/vtty_codec/latest/vtty_codec/traits/trait.Decode.html) turns
that stream back into a value. The codec is generic: any type that
implements the two traits round-trips, including the `vtty_core` model
types, the reference `State` sink, and `vtty_status::ProgramStatus`.

## Usage

```rust
use vtty_codec::{decode_from_slice, encode_to_vec};

let bytes = encode_to_vec(&vec![1u32, 2, 3])?;
assert_eq!(decode_from_slice::<Vec<u32>>(&bytes)?, vec![1, 2, 3]);
```

## Wire format

- Integers: fixed-width little-endian.
- Floats: IEEE-754 bit patterns, little-endian (`f32`/`u32`, `f64`/`u64`).
- `bool`: one byte, `0` or `1`.
- `char`: its `u32` code point, little-endian.
- `()`: zero bytes.
- Slices, strings and collections: an LEB128 item/byte count followed by
  the items.
- Enums: one discriminant byte followed by the variant payload.

## Guarantees

Encoding never allocates or panics. Decoding allocates only in proportion to
the bytes actually read, so a bogus length prefix cannot force a large
allocation: it fails with [`DecodeError::UnexpectedEof`](https://docs.rs/vtty_codec/latest/vtty_codec/error/enum.DecodeError.html#variant.UnexpectedEof) instead.

<!-- cargo-rdme end -->

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](../../LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](../../LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.
