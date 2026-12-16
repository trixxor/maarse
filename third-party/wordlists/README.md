# Tilewords word lists

Word lists for the word tile game (Må:rse "Tilewords"). Generated 2026-12-11. The repository keeps the output gzipped in `words/` (`da.txt.gz`, `en.txt.gz`); the table describes the unpacked `.txt` files and the SHA-256 is of the unpacked text.

| File | Words | Raw size | Gzip -9 | SHA-256 |
|---|---|---|---|---|
| `words/da.txt` | 476,877 | 5,379,796 B (5.1 MiB) | 1,081,679 B | `33a1ceb0227d1c746be313659e5ff76954987a311198784f750c835538c9fedd` |
| `words/en.txt` | 76,637 | 712,837 B (0.68 MiB) | 203,231 B | `834d372e73f845338c2c6ef59dabfcaf476db7bf7838a05a8b21250b48eb445a` |

Format: UPPER CASE (the game upper-cases every line itself, and `letters.json` lists upper-case tiles, so Æ Ø Å
are plain upper-case UTF-8), one word per line, sorted by code point, unique, UTF-8, LF, no BOM. The game's loader
re-filters (2-13 letters, only letters of the language), so the files are safe to load as they are.

## Sources (downloaded into `downloads/`, treated as untrusted data, never executed)

| What | URL | SHA-256 |
|---|---|---|
| Stavekontrolden 2.9.101 `da_DK.dic` | https://raw.githubusercontent.com/LibreOffice/dictionaries/master/da_DK/da_DK.dic (commit cdaeab26, 2026-06-18) | `298aabeca362ee2c71836c5c7748d22080a460bd7193e6fbd2471f27a70d0fd3` |
| Stavekontrolden `da_DK.aff` | same folder | `ee4fe193d19b72aa64bc0d2b9bcdf44ee44f11d9b4e7dcf6da36fd0e91528561` |
| Stavekontrolden README (licence) | same folder, `README_da_DK.txt` | `9508f4ec9e14a3d2a3360dd694881440d0d73fe1fe076e547639e5fe33c7b42d` |
| MPL 1.1 text | https://www.mozilla.org/media/MPL/1.1/index.txt | `f849fc26a7a99981611a3a370e83078deb617d12a45776d6c4cada4d338be469` |
| SCOWL 2026.02.25 hunspell en_US (size 60) | https://github.com/en-wl/wordlist/releases/download/rel-2026.02.25/hunspell-en_US-2026.02.25.zip | `ac8e73310e951d88c52c2cf2ba54ceaca34f8486a81630ac8a75dc5f931179f9` |
| SCOWL en_US-large (size 70, only used for a count) | .../hunspell-en_US-large-2026.02.25.zip | `06ab5a2a12c29033f100988d3b0a5e53dcad40bf2473ccb78270619d1da99321` |
| SCOWL Copyright | https://raw.githubusercontent.com/en-wl/wordlist/rel-2026.02.25/Copyright | `090575a131b4260926c7a6b30a90aca0f5db5fbb5c46778e0c5855227bf6ebc3` |

stavekontrolden.dk itself did not serve a download link to the tool used here; the LibreOffice repository carries
the same release (README says version 2.9.101, 07-06-2026, the owner's copyright).

## Filter (expand.py)

1. Expand every stem with its prefix and suffix rules (cross products, one level of continuation flags). Stems
   flagged NEEDAFFIX are not output bare; ONLYINCOMPOUND and FORBIDDENWORD entries/forms are dropped. English:
   entries with the SCOWL offensive/vulgar flag `!` are dropped (66 forms in size 70, 59 in size 60).
2. Drop capitalised words and forms of capitalised stems (proper nouns).
3. Drop anything with a non-letter (digits, hyphen, apostrophe, dot).
4. Keep length 2-13 and only letters in `letters.json` (Danish has no Q or W tile; English no accents).
5. Drop words without any vowel (a, e, i, o, u, y, æ, ø, å): catches abbreviations such as "tlf" or "pct".
6. Upper-case, sort, unique.

Counts (Danish): 1,021,340 expanded forms, 303,793 capitalised, 15,644 with non-letters, 218,406 too long or
short, 6,467 with letters outside the set, 153 vowel-less; 476,877 kept. English size 60: 109,863 expanded, 76,637
kept (size 70 would give 120,226).

Not generated: productive compounds (Danish builds new words by joining words; hunspell checks those by rules,
and they cannot be listed). Only forms that the dictionary lists or derives by affix rules are in `da.txt`, so a
valid made-up compound may be refused by the game. Common compounds are mostly listed in the .dic.

## Regenerate

```
python -I expand.py da downloads/da/da_DK.dic downloads/da/da_DK.aff words/da.txt
python -I expand.py en downloads/en/x60/en_US.dic downloads/en/x60/en_US.aff words/en.txt
# then gzip -9 -n each file to words/<language>.txt.gz (no name, mtime 0)
```

(`letters.json` is a read-only copy of `maarse-hostrules/data/words/letters.json`; to unpack the English zip
extract `en_US.dic`, `en_US.aff` and the README by hand into `downloads/en/x60/`.) Requires only Python 3.

## How Må:rse ships them

- The repository keeps them gzipped (`words/da.txt.gz`, `words/en.txt.gz`; `gzip -9`, no name, mtime 0, so the
  bytes are reproducible from the `.txt` files above) next to their licences (`LICENSES.md`, `licenses/`).
- Host (PC and maarse-server): the two files are embedded in the program (`include_bytes!`, see
  `maarse-host/src/games.rs`). When `<data>/words/<language>.txt` does not exist, the embedded list is used. A file
  the user places there wins and is re-read when it changes.
- Android: the same `.gz` files and licence texts are copied into the app's assets (`assets/words/`,
  `assets/licenses/`) by `android/app/build.gradle.kts` and unpacked to `files/words/<language>.txt` on first use
  and whenever the shipped version changes. A file with a name the app did not write itself is never replaced.
- Both paths hand the same text to `maarse_hostrules::games::set_word_list`, which computes the list fingerprint
  (first 4 bytes of SHA-256 over the filtered, sorted words), so identical lists give identical fingerprints.
