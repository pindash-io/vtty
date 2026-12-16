# DEC Special Graphics: control pictures

The six control pictures the DEC Special Graphics charset (`ESC ( 0`) maps onto
`b c d e h i`. All are East Asian Width **Neutral**, so `vtty_width` assigns them
**1 cell** — no override.

| char | codepoint | name | cell width | face   | gid  | advance (28px) |
| ---  | ---       | ---  | ---        | ---    | ---  | ---            |
| `␉`  | U+2409    | HT   | 1          | Monaco | 1645 | 16.80px        |
| `␊`  | U+240A    | LF   | 1          | Monaco | 1646 | 16.80px        |
| `␋`  | U+240B    | VT   | 1          | Monaco | 1647 | 16.80px        |
| `␌`  | U+240C    | FF   | 1          | Monaco | 1648 | 16.80px        |
| `␍`  | U+240D    | CR   | 1          | Monaco | 1649 | 16.80px        |
| `␤`  | U+2424    | NL   | 1          | Monaco | 1650 | 16.80px        |

Monaco is the one macOS face that carries them (`␉`/`⎺` and friends); the primary
font, the symbol fallback, and the generic monospace all miss them, so the
terminal's font stack must include the legacy mono faces (Monaco) for these to
render. Their advance is ~0.99 cell, so they do not overflow their slot.

The neighbouring scan lines are `⎺⎻─⎼⎽` (`U+23BA..=U+23BD`), also Neutral.

## References

- [Unicode nameslist](https://www.unicode.org/Public/18.0.0/charts/nameslist/2400/)
