package com.ccrstech.openandroiddex.wmd;

/**
 * The size of the picture of the phone's screen (ScreenSize.java), on a
 * computer's JVM, for test/phone-screen-test.mjs: one line per check,
 * "ok <name>" or "FAIL <name> — <detail>".
 */
public final class ScreenSizeCheck {

    /** Screens of phones and tablets, upright. */
    private static final int[][] SCREENS = {{720, 1600}, {720, 1612}, {1080, 1920}, {1080, 2340}, {1080, 2400}, {1080, 2408},
            {1080, 2424}, {1220, 2712}, {1280, 2856}, {1344, 2992}, {1440, 3088}, {1440, 3120}, {1600, 2560}, {1812, 2176}, {1968, 2184}};

    private static int failed;

    private static void check(String name, String wrong) {
        if (wrong == null) {
            System.out.println("ok " + name);
        } else {
            failed++;
            System.out.println("FAIL " + name + " — " + wrong);
        }
    }

    public static void main(String[] args) {
        String odd = null, large = null, small = null, shape = null, black = null, over = null, again = null;
        int tried = 0;
        for (int[] s : SCREENS) {
            for (int turned = 0; turned < 2; turned++) {
                int sw = s[turned], sh = s[1 - turned];
                for (int side = 200; side <= 3600; side += 7) {
                    // A window's room: the screen's shape, rounded to a pixel.
                    double scale = side / (double) Math.max(sw, sh);
                    int rw = (int) Math.round(sw * scale), rh = (int) Math.round(sh * scale);
                    ScreenSize p = ScreenSize.of(sw, sh, rw, rh);
                    String at = sw + "x" + sh + " in " + rw + "x" + rh + ": " + p.width + "x" + p.height
                            + ", shown " + p.shownWidth + "x" + p.shownHeight;
                    tried++;
                    if ((p.width & 1) != 0 || (p.height & 1) != 0) odd = at;
                    if (p.width > rw + 1 || p.height > rh + 1) large = at;
                    if (p.width > sw || p.height > sh) over = at;
                    if (scale <= 1 && (p.width < rw - 2 || p.height < rh - 2 * Math.max(1, sh / sw + 1))) small = at;
                    // Within a pixel of the screen's shape.
                    if (Math.abs(p.shownWidth * (long) sh - p.shownHeight * (long) sw) > Math.max(sw, sh)) shape = at;
                    // Where Android puts the screen in it: from the top left, and as large as is said.
                    int[] r = android(sw, sh, p.width, p.height);
                    if (r[0] != 0 || r[1] != 0 || r[2] != p.shownWidth || r[3] != p.shownHeight) {
                        black = at + ", but Android draws it at " + r[0] + "," + r[1] + " " + r[2] + "x" + r[3];
                    }
                    // Asked again with the picture's own size, or what is shown of it, as the room.
                    ScreenSize own = ScreenSize.of(sw, sh, p.width, p.height);
                    ScreenSize seen = ScreenSize.of(sw, sh, p.shownWidth, p.shownHeight);
                    if (!own.same(p) || !seen.same(p)) {
                        again = at + "; then " + own.width + "x" + own.height + " and " + seen.width + "x" + seen.height;
                    }
                }
            }
        }
        check("size: both sides are even (" + tried + " rooms)", odd);
        check("size: it fits the room, to a pixel", large);
        check("size: never larger than the screen", over);
        check("size: and no smaller than it has to be", small);
        check("size: it has the screen's shape", shape);
        check("size: what is over is one line at the right or the bottom, and is said", black);
        check("size: its own size as the room gives it again", again);
        ScreenSize flat = ScreenSize.of(1080, 2400, 1900, 500);
        check("size: a room of another shape is filled in height only", flat.height <= 500 && flat.height >= 496 && flat.width <= 226 ? null
                : flat.width + "x" + flat.height);
        System.out.println("done " + (failed == 0 ? "ok" : failed + " failed"));
        System.exit(failed == 0 ? 0 : 1);
    }

    /** Where Android's LogicalDisplay.configureDisplayLocked puts a screen of sw x sh in a display of w x h: x, y, w, h. */
    private static int[] android(int sw, int sh, int w, int h) {
        int rw, rh;
        if (w * sh < h * sw) {
            rw = w;
            rh = sh * w / sw;
        } else {
            rw = sw * h / sh;
            rh = h;
        }
        return new int[]{(w - rw) / 2, (h - rh) / 2, rw, rh};
    }
}
