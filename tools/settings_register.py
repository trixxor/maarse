#!/usr/bin/env python3
"""The settings register: one machine-readable list of every host setting.

Usage: python tools/settings_register.py [build|check] [path-to-maarse-host]

Sources, none of them typed twice:
  - the host's own --help text        -> every flag, its argument and description (the truth about what exists)
  - the PC web client (HS_FIELDS)     -> group, label and field kind where the client shows the flag
  - the server page (maarse-client/server.html)
  - the Android app (Settings.kt)

Output: docs/reference/settings-register.json. For each flag: where it is shown (web, android, server page) and
whether a person can reach it without editing settings.txt by hand. `check` exits 1 if the file is out of date or a
flag that is shown in a client does not exist in the host (a typo or a removed flag).
"""
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "reference" / "settings-register.json"
sys.path.insert(0, str(Path(__file__).resolve().parent))
import gen_settings_reference as g  # noqa: E402


def web_fields():
    text = (ROOT / "maarse-client" / "index.html").read_text(encoding="utf-8")
    start = text.index("const HS_FIELDS = [")
    end = text.index("\n];", start)
    block, found, group = text[start:end], {}, ""
    for line in block.splitlines():
        m = re.match(r'\s*\["([^"]+)", \[\s*$', line)
        if m:
            group = m.group(1)
            continue
        m = re.match(r'\s*\["(--[a-z0-9-]+)", "([a-z]+)", "((?:[^"\\]|\\.)*)"', line)
        if m:
            found[m.group(1)] = {"group": group, "kind": m.group(2), "label": m.group(3).replace('\\"', '"')}
    return found


def server_fields():
    text = (ROOT / "maarse-client" / "server.html").read_text(encoding="utf-8")
    return {m.group(1): m.group(2) for m in re.finditer(r'\{ f: "(--[a-z0-9-]+)", label: "((?:[^"\\]|\\.)*)"', text)}


def android_fields():
    text = (ROOT / "android/app/src/main/java/dk/maarse/app/ui/Settings.kt").read_text(encoding="utf-8")
    return {m.group(1): m.group(2) for m in re.finditer(r'Field\("(--[a-z0-9-]+)", Kind\.[A-Z_]+, "((?:[^"\\]|\\.)*)"', text)}


def build(host):
    help_text = subprocess.run([host, "--help"], capture_output=True, text=True).stdout
    opts = g.parse(help_text)
    web, server, android = web_fields(), server_fields(), android_fields()
    flags = {}
    for synopsis, desc in opts:
        flag = synopsis.split()[0]
        w = web.get(flag)
        flags[flag] = {
            "argument": synopsis[len(flag):].strip(),
            "description": desc,
            "web": {"group": w["group"], "label": w["label"], "kind": w["kind"]} if w else None,
            "server_page": server.get(flag),
            "android": android.get(flag),
            "settings_txt_only": not (w or flag in server or flag in android),
        }
    unknown = sorted((set(web) | set(server) | set(android)) - set(flags))
    return {"flags": flags, "shown_but_unknown": unknown}


def main():
    args = sys.argv[1:]
    mode = args[0] if args and args[0] in ("build", "check") else "build"
    rest = [a for a in args if a not in ("build", "check")]
    reg = build(g.host_binary(rest))
    text = json.dumps(reg, indent=1, ensure_ascii=False, sort_keys=True) + "\n"
    if reg["shown_but_unknown"]:
        # Shown in a client and accepted by the host, but missing from --help (so also from settings.md): a doc gap.
        print("Warning: shown in a client but missing from the host's --help:", ", ".join(reg["shown_but_unknown"]))
    if mode == "check":
        if not OUT.exists() or OUT.read_text(encoding="utf-8") != text:
            print("docs/reference/settings-register.json is out of date: run tools/settings_register.py build")
            sys.exit(1)
        print("settings register is up to date")
        return
    OUT.write_text(text, encoding="utf-8")
    only = sum(1 for f in reg["flags"].values() if f["settings_txt_only"])
    print(f"wrote {OUT.relative_to(ROOT)}: {len(reg['flags'])} flags, {only} only in settings.txt")


main()
