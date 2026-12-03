#!/usr/bin/env python3
"""Build maarse-client/regions-dk.json (simplified borders of the five Danish regions).

The data is used by the guided radio setup (PC web client and Android app) to suggest the
region names for a radio from its place, looked up on the device. Nothing is sent anywhere.

Source:  Natural Earth, "Admin 1 - States, Provinces" 1:10m, features with adm0_a3 = DNK
         (the five regions DK-81 .. DK-85).
         https://github.com/nvkelso/natural-earth-vector, file geojson/ne_10m_admin_1_states_provinces.geojson,
         commit 117488dc884bad03366ff727eca013e434615127 (v5.1.0, 2022-05-05).
Licence: Natural Earth is in the public domain (https://www.naturalearthdata.com/about/terms-of-use/).
Method:  Douglas-Peucker simplification (tolerance TOL_DEG, about 1.1 km), coordinates rounded to 3 decimals
         (about 100 m). The result is an approximation for choosing a region name, not a legal border.

Usage:
  python tools/make_regions_dk.py [--src ne_admin1.geojson]   build the JSON and refresh the inline copy in
                                                              maarse-client/index.html (downloads the source
                                                              when --src is not given)
  python tools/make_regions_dk.py --check                     fail when the inline copy differs from the JSON
"""
import json, math, os, re, sys, urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "maarse-client", "regions-dk.json")
HTML = os.path.join(ROOT, "maarse-client", "index.html")
COMMIT = "117488dc884bad03366ff727eca013e434615127"
URL = f"https://raw.githubusercontent.com/nvkelso/natural-earth-vector/{COMMIT}/geojson/ne_10m_admin_1_states_provinces.geojson"
TOL_DEG = 0.01
NAMES = {"DK-81": "nordjylland", "DK-82": "midtjylland", "DK-83": "syddanmark", "DK-84": "hovedstaden", "DK-85": "sjaelland"}
BEGIN, END = "// <regions-dk>", "// </regions-dk>"


def dp(pts, tol):
    """Douglas-Peucker on a closed ring (lon scaled by cos 56 degrees so the tolerance is the same in both axes)."""
    k = math.cos(math.radians(56))
    p = [(x * k, y) for x, y in pts[:-1]]
    n = len(p)
    if n <= 4:
        return pts
    # split the ring at the two points farthest apart so that the recursion has stable end points
    i0 = 0
    i1 = max(range(n), key=lambda i: (p[i][0] - p[0][0]) ** 2 + (p[i][1] - p[0][1]) ** 2)
    keep = {i0, i1}

    def seg(a, b):
        if b - a < 2:
            return
        ax, ay = p[a % n]; bx, by = p[b % n]
        dx, dy = bx - ax, by - ay
        L = math.hypot(dx, dy) or 1e-12
        best, bi = -1.0, -1
        for i in range(a + 1, b):
            qx, qy = p[i % n]
            d = abs(dy * (qx - ax) - dx * (qy - ay)) / L
            if d > best:
                best, bi = d, i
        if best > tol:
            keep.add(bi % n)
            seg(a, bi); seg(bi, b)

    seg(i0, i1); seg(i1, i0 + n)
    out = [pts[i] for i in sorted(keep)]
    if len(out) < 3:
        return pts
    return out + [out[0]]


def build(src):
    gj = json.load(open(src, encoding="utf8"))
    regs = {}
    for f in gj["features"]:
        pr = f["properties"]
        if pr.get("adm0_a3") != "DNK" or pr.get("iso_3166_2") not in NAMES:
            continue
        g = f["geometry"]
        polys = g["coordinates"] if g["type"] == "MultiPolygon" else [g["coordinates"]]
        out = []
        for poly in polys:
            ring = dp(poly[0], TOL_DEG * math.cos(math.radians(56)))
            out.append([[round(x, 3), round(y, 3)] for x, y in ring[:-1]])  # closing point is implied
        regs[NAMES[pr["iso_3166_2"]]] = out
    assert sorted(regs) == sorted(NAMES.values()), sorted(regs)
    return {
        "source": "Natural Earth admin-1 1:10m, Denmark (DK-81..DK-85), natural-earth-vector " + COMMIT + " (v5.1.0, 2022-05-05)",
        "licence": "Public domain (naturalearthdata.com/about/terms-of-use)",
        "generated": "2026-12-03", "method": "Douglas-Peucker, 1.1 km, 3 decimals; coordinates are [lon, lat], rings are open (closing point implied)",
        "regions": {k: regs[k] for k in sorted(regs)},
    }


def inline_text(data):
    body = json.dumps(data["regions"], separators=(",", ":"))
    return (BEGIN + "\n"
            "// Simplified borders of the five Danish regions, used to suggest the region names of a radio from its place.\n"
            "// Source: Natural Earth admin-1 1:10m (natural-earth-vector " + COMMIT[:7] + ", v5.1.0, 2022-05-05). Licence: public domain.\n"
            "// Generated from maarse-client/regions-dk.json by tools/make_regions_dk.py: do not edit by hand.\n"
            "const REGIONS_DK = " + body + ";\n" + END)


def main():
    if "--check" in sys.argv:
        data = json.load(open(OUT, encoding="utf8"))
        html = open(HTML, encoding="utf8").read()
        m = re.search(re.escape(BEGIN) + r".*?" + re.escape(END), html, re.S)
        if not m or m.group(0) != inline_text(data):
            print("maarse-client/index.html does not match maarse-client/regions-dk.json: run tools/make_regions_dk.py")
            return 1
        print("regions-dk inline copy is in sync")
        return 0
    if "--src" in sys.argv:
        src = sys.argv[sys.argv.index("--src") + 1]
    else:
        src = os.path.join(os.environ.get("TEMP", "."), "ne_admin1.geojson")
        if not os.path.exists(src):
            urllib.request.urlretrieve(URL, src)
    data = build(src)
    with open(OUT, "w", encoding="utf8", newline="\n") as f:
        json.dump(data, f, separators=(",", ":"), ensure_ascii=False)
        f.write("\n")
    print("wrote", OUT, os.path.getsize(OUT), "bytes,", sum(len(r) for v in data["regions"].values() for r in v), "points")
    html = open(HTML, encoding="utf8", newline="").read()
    crlf = "\r\n" in html
    txt = inline_text(data)
    if crlf:
        txt = txt.replace("\n", "\r\n")
    m = re.search(re.escape(BEGIN) + r".*?" + re.escape(END), html, re.S)
    if m:
        html = html[:m.start()] + txt + html[m.end():]
        open(HTML, "w", encoding="utf8", newline="").write(html)
        print("refreshed the inline copy in index.html")
    else:
        print("no", BEGIN, "block in index.html yet: add the markers first")
    return 0


if __name__ == "__main__":
    sys.exit(main())
