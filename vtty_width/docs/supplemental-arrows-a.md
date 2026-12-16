# Supplemental Arrows-A

`U+27F0..U+27FF`, 16 arrows. East Asian Width **Neutral** across the whole block,
so `vtty_width` assigns **1 cell** to every one — matching `wcwidth`, fish, and Pi.
The wide visual ink is a *font* property, not a width-model one.

Advance measured at 28px (cell = 17px); `cells` is advance ÷ 17.

| char | codepoint | cell width | STIX Two Math gid | advance | cells | Apple Symbols adv |
| ---  | ---       | ---        | ---               | ---     | ---   | ---               |
| `⟰`  | U+27F0    | 1          | 2516              | 29.62px | 1.74  | 18.20px           |
| `⟱`  | U+27F1    | 1          | 2518              | 29.62px | 1.74  | 18.20px           |
| `⟲`  | U+27F2    | 1          | 2519              | 27.92px | 1.64  | 19.03px           |
| `⟳`  | U+27F3    | 1          | 2520              | 27.92px | 1.64  | 19.03px           |
| `⟴`  | U+27F4    | 1          | 2521              | 34.41px | 2.02  | 29.75px           |
| `⟵`  | U+27F5    | 1          | 2522              | 45.14px | 2.655 | 29.75px           |
| `⟶`  | U+27F6    | 1          | 2523              | 45.14px | 2.655 | 29.75px           |
| `⟷`  | U+27F7    | 1          | 2524              | 45.14px | 2.655 | 29.76px           |
| `⟸`  | U+27F8    | 1          | 2525              | 45.14px | 2.655 | 29.85px           |
| `⟹`  | U+27F9    | 1          | 2526              | 45.14px | 2.655 | 29.85px           |
| `⟺`  | U+27FA    | 1          | 2527              | 45.14px | 2.655 | 31.64px           |
| `⟻`  | U+27FB    | 1          | 2528              | 45.14px | 2.655 | 29.87px           |
| `⟼`  | U+27FC    | 1          | 2529              | 45.14px | 2.655 | 29.87px           |
| `⟽`  | U+27FD    | 1          | 2530              | 45.14px | 2.655 | 29.75px           |
| `⟾`  | U+27FE    | 1          | 2531              | 45.14px | 2.655 | 29.75px           |
| `⟿`  | U+27FF    | 1          | 2532              | 45.14px | 2.655 | 28.93px           |

## Grid vs visual

The width model's job ends at **1 cell** (the grid contract: cursor, DSR, edit,
DECAWM). The *visual* advance is the rendering concern, and it diverges sharply:

- circles `⟲⟳` → 1.64 cells
- vertical arrows `⟰⟱` → 1.74 cells
- `⟴` → 2.02 cells
- long/bar arrows `⟵…⟿` → 2.655 cells

So the grid must stay at 1 while the visual layer decides how the 1.6–2.7 cells
of ink fit the slot (overflow, soft-wrap, or a natural-width grid). Restoring a
`Some(2)` override would corrupt the column model that fish/Pi rely on.

## References

- [Unicode nameslist](https://www.unicode.org/Public/18.0.0/charts/nameslist/27f0/)
