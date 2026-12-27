# Myanmar: zero-width combining marks

Myanmar vowel signs, anusvara/dot-below/visarga, and medials combine with the
base consonant, so the terminal grid assigns them **0 cells**. The override
lives in `Properties::cell_width_cjk`, the grid layer, keeping `raw_width`
aligned with `unicode-width` for the differential test.

| char | codepoint | name               | cell width |
| ---  | ---       | ---                | ---        |
| `ါ`  | U+102B    | vowel sign tall AA | 0          |
| `ာ`  | U+102C    | vowel sign AA      | 0          |
| `ိ`  | U+102D    | vowel sign I       | 0          |
| `ီ`  | U+102E    | vowel sign II      | 0          |
| `ု`  | U+102F    | vowel sign U       | 0          |
| `ူ`  | U+1030    | vowel sign UU      | 0          |
| `ေ`  | U+1031    | vowel sign E       | 0          |
| `ဲ`  | U+1032    | vowel sign AI      | 0          |
| `ံ`  | U+1036    | anusvara           | 0          |
| `့`  | U+1037    | dot below          | 0          |
| `း`  | U+1038    | visarga            | 0          |
| `ျ`  | U+103B    | medial ya          | 0          |
| `ြ`  | U+103C    | medial ra          | 0          |
| `ွ`  | U+103D    | medial wa          | 0          |
| `ှ`  | U+103E    | medial ha          | 0          |

The asat/virama (`U+1039`/`U+103A`) are Mn and already zero via the baked
width. A base consonant stays 1 cell, so `တ` + `ေ` + `ာ`
(`U+1010 U+1031 U+102C`) packs to **1 cell**, not 3.

## References

- [Unicode nameslist](https://www.unicode.org/Public/18.0.0/charts/nameslist/1000/)
