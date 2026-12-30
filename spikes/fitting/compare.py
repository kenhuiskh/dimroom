"""Spike: how many pixels differ. python3 -I compare.py <out folder>"""
import json, sys
from pathlib import Path
import numpy as np
from PIL import Image
out = Path(sys.argv[1])
def px(n, w): return np.asarray(Image.open(out / f"{n}.{w}.png").convert("RGB")).astype(int)
def diff(a, b):
    if a.shape != b.shape: return None
    d = np.abs(a - b).max(axis=2) > 16
    return round(100 * d.mean(), 2)
print(f"{'screen':34}{'noise%':>8}{'frozen%':>9}{'recol.%':>9}{'changed%':>10}")
for r in sorted(json.loads((out / "results.json").read_text()), key=lambda r: r["name"]):
    n = r["name"]
    if "error" in r: print(n, "ERROR", r["error"][:150]); continue
    live, again, frozen, ln, fn = (px(n, w) for w in ("live", "again", "frozen", "live-new", "frozen-new"))
    print(f"{n:34}{diff(live, again):>8}{diff(live, frozen):>9}{diff(ln, fn):>9}{diff(live, ln):>10}")
    s = [Image.open(out / f"{n}.{w}.png").convert("RGB") for w in ("live", "frozen", "live-new", "frozen-new")]
    W, H = s[0].size; sheet = Image.new("RGB", (W * 4 + 30, H), "red")
    for i, im in enumerate(s): sheet.paste(im, (i * (W + 10), 0))
    sheet.thumbnail((2000, 2000)); sheet.save(out / f"{n}.sheet.png")
