"""The tray program's icons, drawn from the app's own mark.

    python draw.py [sheet.png]

writes, beside this file:

  phone.ico   a folder with the mark in its corner: a phone's folder in
              Explorer, at the left, in the address bar and on the disk
  tray.ico    the mark alone, for the icon by the clock

and, when asked, a sheet of every size on a light and a dark ground, to look at.

From 48 pixels on the mark is the app's icon itself (open-android-dex-tauri/
scripts/brand.py draws that one). Below, its small parts would run together, so
only the two that say what it is are left: the phone, and the computer behind it.
Needs Pillow.
"""
import os
import sys

from PIL import Image, ImageChops, ImageDraw

HERE = os.path.dirname(os.path.abspath(__file__))
MARK = os.path.join(HERE, "..", "..", "open-android-dex-tauri", "src-tauri", "icons", "icon.png")
FINE = 16  # everything is drawn this many times larger, and then brought down

TILE = ("#2f4170", "#141d38")  # lighter than the real one, which a dark window would swallow
MINT = ("#86f5c0", "#22b573")
BLUE = ("#86c8ff", "#2f6bf0")
BASE = "#dfe6f0"
BACK = ("#eaab35", "#d98f16")
FRONT = ("#ffe08c", "#f6bd45")


def rgb(c):
    return tuple(int(c[i : i + 2], 16) for i in (1, 3, 5))


def rounded(size, box, r, colours):
    """A rounded rectangle on a sheet of its own, its colour running from top to bottom."""
    im = Image.new("RGBA", size)
    x0, y0, x1, y1 = [round(v * FINE) for v in box]
    if x1 <= x0 or y1 <= y0:
        return im
    top, bottom = (rgb(c) for c in (colours if isinstance(colours, tuple) else (colours, colours)))
    ramp = Image.new("RGBA", (1, y1 - y0))
    for y in range(y1 - y0):
        t = y / max(1, y1 - y0 - 1)
        ramp.putpixel((0, y), tuple(round(a + (b - a) * t) for a, b in zip(top, bottom)) + (255,))
    mask = Image.new("L", (x1 - x0, y1 - y0))
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, x1 - x0 - 1, y1 - y0 - 1), r * FINE, fill=255)
    im.paste(ramp.resize((x1 - x0, y1 - y0)), (x0, y0), mask)
    return im


def mark(px, size, at):
    """The mark, `px` wide, at a place on a sheet of `size` (in fine pixels)."""
    im = Image.new("RGBA", size)
    x, y = at
    if px >= 26:
        m = Image.open(MARK).convert("RGBA").resize((round(px * FINE), round(px * FINE)), Image.LANCZOS)
        im.paste(m, (round(x * FINE), round(y * FINE)))
        return im
    u = px / 16  # the drawing below is on a grid of 16

    def part(a, b, w, h, r, c):
        im.alpha_composite(rounded(size, (x + a * u, y + b * u, x + (a + w) * u, y + (b + h) * u), r * u, c))

    part(0, 0, 16, 16, 3.6, TILE)
    part(5.2, 3.6, 8.8, 6.9, 1.1, BLUE)  # the computer's screen
    part(4.4, 11.3, 10.4, 1.3, 0.6, BASE)  # and what it stands on
    part(1.2, 4.0, 5.8, 10.0, 1.7, TILE)  # the gap around the phone
    part(2.0, 4.8, 4.2, 8.4, 1.0, MINT)
    return im


def tray(px):
    n = px * FINE
    return mark(px, (n, n), (0, 0)).resize((px, px), Image.LANCZOS)


def folder(px):
    n = px * FINE
    size = (n, n)
    u = px / 16
    snap = lambda v: round(v * u * 2) / 2 if px < 48 else v * u  # sharp edges where a pixel is a lot
    im = Image.new("RGBA", size)
    left, right = snap(0.5), px - snap(0.5)
    top, lid, foot = snap(2), snap(4), snap(13.5)
    r = 1.3 * u
    im.alpha_composite(rounded(size, (left, top, left + 6.6 * u, lid + 3 * u), r, BACK))  # the tab
    im.alpha_composite(rounded(size, (left, lid - 0.6 * u, right, foot), r, BACK))
    im.alpha_composite(rounded(size, (left, lid + 1.4 * u, right, foot), r, FRONT))
    # The mark in the corner, with a gap around it so that it does not run into the folder.
    m = round(9.6 * u) if px < 48 else 8.8 * u
    x, y = px - m, px - m - (0 if px < 48 else 0.2 * u)
    gap = max(0.75, 0.55 * u)
    hole = rounded(size, (x - gap, y - gap, px + gap, px + gap), 3.6 * m / 16 + gap, "#ffffff").getchannel("A")
    im.putalpha(ImageChops.subtract(im.getchannel("A"), hole))
    im.alpha_composite(mark(m, size, (x, y)))
    return im.resize((px, px), Image.LANCZOS)


def save(name, draw, sizes):
    all_ = [draw(s) for s in sizes]
    all_[-1].save(os.path.join(HERE, name), format="ICO", sizes=[(s, s) for s in sizes], append_images=all_[:-1])
    return all_


if __name__ == "__main__":
    f = save("phone.ico", folder, [16, 20, 24, 32, 40, 48, 64, 96, 128, 256])
    t = save("tray.ico", tray, [16, 20, 24, 32, 40, 48])
    if len(sys.argv) > 1:
        sheet = Image.new("RGB", (1180, 620), "#ffffff")
        ImageDraw.Draw(sheet).rectangle((0, 310, 1180, 620), fill="#202020")
        for y0 in (0, 310):
            x = 12
            for im in f + t:
                if im.width <= 128:
                    sheet.paste(im, (x, y0 + 12), im)
                    x += im.width + 10
            x = 12
            for im in (f[0], f[1], f[2], f[3], t[0], t[2]):
                big = im.resize((im.width * 6, im.height * 6), Image.NEAREST)
                sheet.paste(big, (x, y0 + 150), big)
                x += big.width + 12
        sheet.save(sys.argv[1])
