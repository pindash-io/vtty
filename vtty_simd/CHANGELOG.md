# Changelog

## [0.3.1] - 2026-12-14

### Changed

- Sped up the UTF-8 to UTF-32 transcode fast paths: pure-ASCII, 2-byte, 3-byte, and 4-byte streak decoders; 4-byte and 2-byte block fast paths; 8/12/16-byte ASCII widening; and a SIMD ASCII tail before the scalar fallback.
- Hoisted the 3-byte unpack masks in `decode_3byte_run` so the masks stay in vector registers across the run.
- Inlined `decode_utf8_simd` and `widen_ascii8` so their vector ops fold into the block loop.
- Gated the block-loop widen dispatch on eight leading ASCII bytes, skipping the `cttz` for short ASCII runs, and named the consume limit `BLOCK_MAX_CONSUMED`.

### Fixed

- Fixed `decode_utf8_12` decoding a 6-code-point window as 3 code points when fewer than six output slots were free (the catch-all arm used the 4-byte arithmetic), silently corrupting the output buffer.

## [0.3.0] - 2026-12-13

### Added

- Initial release: SWAR and SIMD byte scanning and UTF-8 transcoding primitives, with runtime SIMD level detection and compile-time lookup tables adapted from simdutf.

[0.3.1]: https://github.com/pindash-io/vtty/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/pindash-io/vtty/releases/tag/v0.3.0
