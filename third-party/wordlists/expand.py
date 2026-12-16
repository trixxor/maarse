"""Expand a hunspell .dic/.aff pair into full word forms and filter it for Tilewords.

Usage: python -I expand.py <lang da|en> <file.dic> <file.aff> <out.txt> [--raw raw_forms.txt]
Own small expander (no unmunch available). Handles FLAG num / single-char flags,
prefix and suffix rules with cross products, one extra level of continuation flags,
NEEDAFFIX, ONLYINCOMPOUND, FORBIDDENWORD and NOSUGGEST (used to drop offensive en entries).
Compounds (COMPOUND* rules) are NOT generated: only listed words and affixed forms.
"""
import re, sys, json, os

HERE = os.path.dirname(os.path.abspath(__file__))
LETTERS_JSON = os.path.join(HERE, "letters.json")  # copy of the game's letter sets (read only copy)


def parse_flags(s, numeric):
    if not s:
        return []
    return s.split(",") if numeric else list(s)


def load_aff(path):
    numeric = False
    special = {}
    rules = {"PFX": {}, "SFX": {}}
    cross = {}
    with open(path, encoding="utf-8") as f:
        lines = f.read().splitlines()
    for ln in lines:
        if ln.startswith("FLAG") and "num" in ln:
            numeric = True
    for ln in lines:
        ln = ln.split("\t#")[0]
        if not ln or ln.startswith("#"):
            continue
        p = ln.split()
        if not p:
            continue
        k = p[0]
        if k in ("NEEDAFFIX", "ONLYINCOMPOUND", "FORBIDDENWORD", "NOSUGGEST", "KEEPCASE"):
            special[k] = p[1]
        elif k in ("PFX", "SFX"):
            if len(p) == 4 and p[2] in ("Y", "N"):  # header
                cross[(k, p[1])] = p[2] == "Y"
                continue
            flag, strip, add = p[1], p[2], p[3]
            cond = p[4] if len(p) > 4 else "."
            if strip == "0":
                strip = ""
            cont = []
            if "/" in add:
                add, c = add.split("/", 1)
                cont = parse_flags(c, numeric)
            if add == "0":
                add = ""
            cre = re.compile(("^" + cond) if k == "PFX" else (cond + "$"))
            rules[k].setdefault(flag, []).append((strip, add, cre, cont))
    return numeric, special, rules, cross


def apply(kind, flag, word, rules):
    out = []
    for strip, add, cre, cont in rules[kind].get(flag, []):
        if not cre.search(word):
            continue
        if kind == "SFX":
            if strip and not word.endswith(strip):
                continue
            base = word[: len(word) - len(strip)] if strip else word
            out.append((base + add, cont))
        else:
            if strip and not word.startswith(strip):
                continue
            base = word[len(strip):] if strip else word
            out.append((add + base, cont))
    return out


def expand(dic, aff, drop_nosuggest=False):
    numeric, special, rules, cross = load_aff(aff)
    need = special.get("NEEDAFFIX")
    onlycomp = special.get("ONLYINCOMPOUND")
    forbid = special.get("FORBIDDENWORD")
    nosug = special.get("NOSUGGEST") if drop_nosuggest else None
    forms = {}  # word -> set of dropped reasons not needed; keep words only
    dropped_offensive = set()
    with open(dic, encoding="utf-8") as f:
        next(f)
        for ln in f:
            ln = ln.rstrip("\n")
            if not ln or ln.startswith("#"):
                continue
            entry = ln.split()[0] if "/" not in ln.split()[0] or True else ln
            entry = ln.split("\t")[0].split(" ")[0]
            if "/" in entry:
                stem, fl = entry.split("/", 1)
            else:
                stem, fl = entry, ""
            flags = parse_flags(fl, numeric)
            if forbid in flags or (onlycomp and onlycomp in flags):
                continue
            offensive = nosug is not None and nosug in flags
            results = []  # (word, only_in_compound)
            if not (need and need in flags):
                results.append(stem)
            sfx = [x for x in flags if x in rules["SFX"]]
            pfx = [x for x in flags if x in rules["PFX"]]
            sfx_forms = []  # (form, flag)
            for sf in sfx:
                for w, cont in apply("SFX", sf, stem, rules):
                    if onlycomp and onlycomp in cont:
                        continue
                    results.append(w)
                    sfx_forms.append((w, sf))
                    # one level of continuation: further suffixes
                    for c in cont:
                        if c in rules["SFX"]:
                            for w2, cont2 in apply("SFX", c, w, rules):
                                if not (onlycomp and onlycomp in cont2):
                                    results.append(w2)
            for pf in pfx:
                for w, cont in apply("PFX", pf, stem, rules):
                    if onlycomp and onlycomp in cont:
                        continue
                    results.append(w)
                    if cross.get(("PFX", pf)):
                        for w2, sf in sfx_forms:
                            if cross.get(("SFX", sf)):
                                for w3, cont3 in apply("PFX", pf, w2, rules):
                                    results.append(w3)
            for w in results:
                if offensive:
                    dropped_offensive.add(w)
                else:
                    forms.setdefault(w, stem)
    return forms, dropped_offensive


def main():
    lang, dic, aff, out = sys.argv[1:5]
    letters = json.load(open(LETTERS_JSON, encoding="utf-8"))
    allowed = set()
    for l in letters["languages"]:
        if l["key"] == lang:
            allowed = {x[0] for x in l["letters"]}
    # NOSUGGEST marks offensive/vulgar words in SCOWL (en); in Stavekontrolden it only means "do not suggest", so keep those
    forms, off = expand(dic, aff, drop_nosuggest=(lang == "en"))
    stats = {"expanded": len(forms), "offensive_dropped": len(off)}
    vowels = set("aeiouyæøå")
    keep = set()
    for w, stem in forms.items():
        if w in off and w not in forms:
            continue
        if not w or w[0].isupper() or stem[:1].isupper():
            stats["capitalised"] = stats.get("capitalised", 0) + 1
            continue
        if any(not c.isalpha() for c in w):
            stats["nonalpha"] = stats.get("nonalpha", 0) + 1
            continue
        u = w.upper()
        if not (2 <= len(u) <= 13):
            stats["length"] = stats.get("length", 0) + 1
            continue
        if any(c not in allowed for c in u):
            stats["letters"] = stats.get("letters", 0) + 1
            continue
        if not any(c in vowels for c in w):  # abbreviations such as "tlf", "pct"
            stats["novowel"] = stats.get("novowel", 0) + 1
            continue
        keep.add(u)
    # an offensive entry may also appear as a normal word elsewhere: only remove forms that came only from offensive stems
    keep -= {w.upper() for w in off if w not in forms}
    with open(out, "w", encoding="utf-8", newline="\n") as f:
        for w in sorted(keep):
            f.write(w + "\n")
    stats["kept"] = len(keep)
    print(json.dumps(stats))
    if "--raw" in sys.argv:
        rp = sys.argv[sys.argv.index("--raw") + 1]
        with open(rp, "w", encoding="utf-8", newline="\n") as f:
            for w in sorted(forms):
                f.write(w + "\n")


main()
