# Word list for the word tile game: licences

Status: research, 2026-12-11. Nothing is bundled except a tiny test list (about 70 English words, written for
the tests). The game loads real lists from files: `<data>/words/<language>.txt` (`da.txt`, `en.txt`), one word
per line. Letters and tile values are data in `maarse-hostrules/data/words/letters.json`.

This is a quick web check, not legal advice. Items marked "unverified" must be read at the source first.

| Candidate | Licence found | Can it ship inside an MIT/Apache-2.0 project and the Android app? |
|---|---|---|
| Stavekontrolden (hunspell `da_DK`, Foreningen for frit tilgaengelige sprogvaerktojer) | The 2015 `da.aff` header says GPL 2.0 / LGPL 2.1 / MPL 1.1 tri-licence; packagers list the same three. A 2007 version names the same owner (tri-licence there: unverified). | Probably yes as a separate data file that keeps its own notice and licence (choose MPL 1.1 or LGPL; file-level copyleft only touches the list, not the code). It is not MIT/Apache itself, so the repo and the apps must say so. The `.dic` holds stems plus affix rules: a plain word list must be made with `unmunch`, and that output is a derivative under the same licence. |
| Den Danske Ordbog / ordnet.dk / DSL (`ddo_fullforms`) | No licence text found. Unverified. | No, until the terms are read at dsl.dk / korpus.dsl.dk. Do not bundle. |
| "Big Danish Word List" / DSDO (SSLUG, Debian `wdanish`) | Old GPL list (unverified for the current version). | GPL data in an Apache app: unclear and not worth it; skip. |
| DanNet (Danish WordNet) | CC BY-SA 4.0 | Share-alike is awkward for an Apache app. It also is not a game list. Skip. |
| Leipzig frequency lists | CC BY 4.0 | Licence is fine, but these are corpus frequencies: they hold names, typos and no inflection checks. Not suitable as a legal-move list. |
| English: ENABLE, SCOWL (from memory, unverified here) | ENABLE is public domain; SCOWL has a permissive licence | Likely fine; verify before shipping. |

## Recommendation

1. Do not bundle anything yet. The game works with a file the user (or a download step) provides.
2. For Danish, the best candidate is the Stavekontrolden dictionary under its MPL 1.1 / LGPL option, shipped as a
   separate file (or downloaded on first use) with its notice, expanded with `unmunch`. Ask the Foreningen or read
   the licence file in the release you take, to confirm the option and the notice wording.
3. Leave DDO/DSL alone unless DSL confirms in writing that the word forms may be redistributed.
4. Both players must use the same list: the challenge carries a 4-byte fingerprint of the list and the other side
   cannot accept when its list differs ("Your word list is not the same as your friend's").
