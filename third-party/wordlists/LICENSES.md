# Word list licences

These word lists are separate data files. They are not part of Må:rse's own code and are not covered by Må:rse's
code licence. Each list keeps its own licence, given below. Shipping them next to the program (as files that the
game reads at run time) does not change the licence of the program.

## da.txt (Danish)

- Source: Stavekontrolden, Danish hunspell dictionary `da_DK`, version 2.9.101 (07-06-2026), from
  https://github.com/LibreOffice/dictionaries/tree/master/da_DK (commit cdaeab266e35c0f1ce367629c7f2079c64fe9351,
  the LibreOffice mirror of http://www.stavekontrolden.dk). Based on data from Det Danske Sprog- og
  Litteraturselskab (https://dsl.dk).
- Copyright (C) 2026 Foreningen for frit tilgængelige sprogværktøjer, http://www.stavekontrolden.dk
- Upstream licence: GPL 2.0 / LGPL 2.1 / MPL 1.1 tri-licence. **Chosen licence for `da.txt`: Mozilla Public
  License 1.1** (full text: `licenses/MPL-1.1.txt`, also https://www.mozilla.org/MPL/1.1/).
- `da.txt` is a Modification of the original files: all word forms were produced from `da_DK.dic` and `da_DK.aff`
  with an own affix expander (`expand.py`), then filtered (see README.md). Under MPL 1.1 section 3.2 the
  source of this Modification is available: the original files (URLs and SHA-256 in README.md) plus the scripts
  in this folder. Section 3.4 notice: this file is a modified derivative of Stavekontrolden 2.9.101.
- Notice (MPL 1.1 Exhibit A style, kept with the file as `licenses/da.txt.NOTICE`):
  see that file. The upstream README is in `licenses/Stavekontrolden-README_da_DK.txt`.
- The list is provided "as is", without warranty of any kind.

## en.txt (English)

- Source: SCOWL (Spell Checker Oriented Word Lists) version 2026.02.25, hunspell `en_US` dictionary
  (corresponds to SCOWL size 60, American spelling), from
  https://github.com/en-wl/wordlist/releases/tag/rel-2026.02.25 and http://wordlist.aspell.net.
- Copyright 2000-2026 by Kevin Atkinson. Licence: MIT-like permission notice, reproduced in
  `licenses/SCOWL-Copyright.txt`. The notice requires that the copyright notice and the permission notice appear
  in all copies and in supporting documentation. That is why `licenses/SCOWL-Copyright.txt` must ship with
  `en.txt`. SCOWL is derived mostly from public-domain sources (12dicts, ENABLE2K) and from COCA 3-gram data used
  under the author's agreement (see the notice).
- The affix rules in `en_US.aff` carry the Geoff Kuenning 1993 notice (BSD-style, clause 4 removed); it is
  contained in `licenses/SCOWL-README_en_US.txt`, which also ships.
- Words marked with the SCOWL offensive or vulgar usage note (flag `!`, NOSUGGEST) were removed from the list.
- The list is provided "as is", without warranty of any kind.

## What must ship with the files

| File | Required next to it |
|---|---|
| `da.txt` | `licenses/MPL-1.1.txt`, `licenses/da.txt.NOTICE`, `licenses/Stavekontrolden-README_da_DK.txt` |
| `en.txt` | `licenses/SCOWL-Copyright.txt`, `licenses/SCOWL-README_en_US.txt` |

This is a practical summary and not legal advice.
