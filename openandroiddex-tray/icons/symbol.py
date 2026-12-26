"""Our mark as a symbol of one colour, for Finder's sidebar.

    python symbol.py

writes ../mac/files/Symbols.xcassets/openandroiddex.symbolset: a custom SF
Symbol, which macOS sizes and colours itself. The shapes are those of the icon
in the menu bar (mac/bar/Drawing.swift, `mark`), on the same grid of 20 by 18
with y upwards; only outlines are allowed in such a file, so the screen's frame
is one closed line around what the phone in front of it leaves.
"""
import json
import os

HERE = os.path.dirname(os.path.abspath(__file__))
SET = os.path.join(HERE, "..", "mac", "files", "Symbols.xcassets", "openandroiddex.symbolset")
K = 0.5523  # how far a curve's handles go for a quarter of a circle
SCALE = 5.5  # the grid's unit in the symbol's: 100 is the size of the letters beside it
LEFT, MIDDLE = 1.2, 8.65  # the mark's left edge, and what lies on the middle of a capital letter


def p(x, y):
    # A symbol's y goes down from the line the letters stand on; a capital letter is 70.459 high.
    return f"{(x - LEFT) * SCALE:.3f} {-((y - MIDDLE) * SCALE + 70.459 / 2):.3f}"


def turn(x0, y0, cx, cy, x1, y1):
    """A quarter of a circle from one point to another, around the corner (cx, cy)."""
    return f"C{p(x0 + (cx - x0) * K, y0 + (cy - y0) * K)} {p(x1 + (cx - x1) * K, y1 + (cy - y1) * K)} {p(x1, y1)}"


def rounded(x, y, w, h, r):
    a, b = x + w, y + h
    return " ".join([
        f"M{p(x + r, y)}", f"L{p(a - r, y)}", turn(a - r, y, a, y, a, y + r), f"L{p(a, b - r)}", turn(a, b - r, a, b, a - r, b),
        f"L{p(x + r, b)}", turn(x + r, b, x, b, x, b - r), f"L{p(x, y + r)}", turn(x, y + r, x, y, x + r, y), "Z"])


def screen(x, y, w, h, r, line, cut_x, cut_y):
    """A frame `line` thick, without what is left of `cut_x` and below `cut_y`."""
    a, b, i = x + w, y + h, r - line
    ix, iy, ia, ib = x + line, y + line, a - line, b - line
    return " ".join([
        f"M{p(x, cut_y)}", f"L{p(x, b - r)}", turn(x, b - r, x, b, x + r, b), f"L{p(a - r, b)}", turn(a - r, b, a, b, a, b - r),
        f"L{p(a, y + r)}", turn(a, y + r, a, y, a - r, y), f"L{p(cut_x, y)}", f"L{p(cut_x, iy)}",
        f"L{p(ia - i, iy)}", turn(ia - i, iy, ia, iy, ia, iy + i), f"L{p(ia, ib - i)}", turn(ia, ib - i, ia, ib, ia - i, ib),
        f"L{p(ix + i, ib)}", turn(ix + i, ib, ix, ib, ix, ib - i), f"L{p(ix, cut_y)}", "Z"])


MARK = " ".join([screen(4, 4.9, 15.2, 11.2, 2.2, 1.4, 8.6, 12.2), rounded(9.8, 2, 7.4, 1.4, 0.7), rounded(1.2, 1.2, 6, 9.6, 1.6)])
WIDE = (19.2 - LEFT) * SCALE
X, MARGIN = 1400, 8

GUIDES = "".join(
    f'<line id="{n}-{s}" style="fill:none;stroke:#27AAE1;stroke-width:0.5" x1="263" x2="3036" y1="{y}" y2="{y}"/>'
    for s, base in (("S", 696), ("M", 1126), ("L", 1556)) for n, y in (("Baseline", base), ("Capline", round(base - 70.459, 3))))
SVG = f"""<?xml version="1.0" encoding="UTF-8"?>
<!-- Made by icons/symbol.py -->
<svg version="1.1" xmlns="http://www.w3.org/2000/svg" width="3300" height="2200">
<g id="Notes"><text id="template-version" style="font-family:sans-serif;font-size:13;text-anchor:end" transform="matrix(1 0 0 1 3036 1933)">Template v.3.0</text></g>
<g id="Guides">{GUIDES}
<line id="left-margin-Regular-M" style="fill:none;stroke:#00AEEF;stroke-width:0.5" x1="{X}" x2="{X}" y1="1030.79" y2="1150.12"/>
<line id="right-margin-Regular-M" style="fill:none;stroke:#00AEEF;stroke-width:0.5" x1="{X + WIDE + 2 * MARGIN:.3f}" x2="{X + WIDE + 2 * MARGIN:.3f}" y1="1030.79" y2="1150.12"/></g>
<g id="Symbols"><g id="Regular-M" transform="matrix(1 0 0 1 {X + MARGIN} 1126)"><path d="{MARK}"/></g></g>
</svg>
"""

if __name__ == "__main__":
    os.makedirs(SET, exist_ok=True)
    with open(os.path.join(SET, "openandroiddex.svg"), "w", encoding="utf-8", newline="\n") as f:
        f.write(SVG)
    about = {"info": {"author": "xcode", "version": 1}}
    with open(os.path.join(SET, "Contents.json"), "w", newline="\n") as f:
        json.dump({**about, "symbols": [{"filename": "openandroiddex.svg", "idiom": "universal"}]}, f, indent=2)
    with open(os.path.join(SET, "..", "Contents.json"), "w", newline="\n") as f:
        json.dump(about, f, indent=2)
