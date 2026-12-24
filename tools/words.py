#!/usr/bin/env python3
"""Make assets/words/{th,en}.gz from PyThaiNLP's words_th.txt and tnc_freq.txt (CC0) and the
SCOWL-based en_US.dic/.aff. Usage: words.py <folder with those files>. Lines: word, tab, cost x10."""
import gzip, math, re, sys
from pathlib import Path

src, out = Path(sys.argv[1]), Path(__file__).parent.parent / "assets/words"
thai = re.compile(r"^[\u0e01-\u0e3a\u0e40-\u0e4e]+$")

freq = {}
for l in (src / "tnc_freq.txt").read_text().splitlines():
    w, _, n = l.partition("\t")
    if thai.match(w) and len(w) > 1:
        freq[w] = freq.get(w, 0) + int(n or 0)
total = sum(freq.values())
listed = {w for w in (src / "words_th.txt").read_text().split("\n") if thai.match(w) and len(w) > 1}
words = {w: freq.get(w, 0) for w in listed} | {w: n for w, n in freq.items() if n >= 400 and len(w) > 2}
words["ณ"] = freq.get("ณ", 3000)


def write(name, d):
    text = "".join(f"{w}\t{min(255, round(10 * c))}\n" for w, c in sorted(d.items()))
    (out / name).write_bytes(gzip.compress(text.encode(), 9, mtime=0))
    print(name, len(d))


write("th.gz", {w: -math.log(max(n, 0.7) / total) for w, n in words.items()})

rules = {}
for l in (src / "en_US.aff").read_text(errors="replace").splitlines():
    p = l.split()
    if len(p) >= 5 and p[0] in ("SFX", "PFX"):
        rules.setdefault(p[1], []).append((p[0], "" if p[2] == "0" else p[2], "" if p[3] == "0" else p[3].split("/")[0], p[4]))
en = {}
for l in (src / "en_US.dic").read_text(errors="replace").splitlines()[1:]:
    w, _, f = l.strip().partition("/")
    forms = {w}
    for x in f:
        for kind, cut, add, cond in rules.get(x, []):
            if kind == "SFX" and re.search(f"(?:{cond})$", w) and w.endswith(cut):
                forms.add(w[: len(w) - len(cut)] + add)
            elif kind == "PFX" and re.match(cond, w):
                forms.add(add + w[len(cut):])
    for y in forms:
        y = y.lower()
        if re.match(r"^[a-z]+$", y) and (len(y) > 2 or y in "a i an as at be by do go he if in is it me my no of ok on or pi so to up us we am".split()):
            en[y] = 9.0
common = "the of and to in is that it was for on are as with his they at be this from have or by one had not but what all were when we there can an your which their said if do will each about how up out them then she many some so these would other into has more her two like him see time could no make than first been its who now people my made over did down only way find use may water long little very after words called just where most know".split()
for w in common:
    en[w] = 5.0
write("en.gz", en)
