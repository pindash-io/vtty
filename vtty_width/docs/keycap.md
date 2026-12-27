# Keycap sequences: VS16 on keycap bases

A keycap emoji is `base` + `U+FE0F` (VS16) + `U+20E3` (combining enclosing
keycap). `Selector::is_attachable_to` lets VS16 attach to the keycap bases
`#`, `*`, and `0`–`9` via ICU4X's `EmojiSegmentationCategory::KeycapBase`, so
the whole sequence resolves to one **2-cell** emoji instead of three cells.

| char | codepoint | name        |
| ---  | ---       | ---         |
| `#`  | U+0023    | number sign |
| `*`  | U+002A    | asterisk    |
| `0`  | U+0030    | digit zero  |
| `1`  | U+0031    | digit one   |
| `2`  | U+0032    | digit two   |
| `3`  | U+0033    | digit three |
| `4`  | U+0034    | digit four  |
| `5`  | U+0035    | digit five  |
| `6`  | U+0036    | digit six   |
| `7`  | U+0037    | digit seven |
| `8`  | U+0038    | digit eight |
| `9`  | U+0039    | digit nine  |

The bases are ASCII, East Asian Width **Narrow**, so each is **1 cell** as a
standalone char. Without the VS16 attach the sequence would shape as
`base` (1) + VS16 (0) + keycap (0) = 1 cell; with it, the whole sequence is
one **2-cell** emoji.

## References

- [emoji data](https://www.unicode.org/Public/emoji/latest/emoji-sequences.txt)
