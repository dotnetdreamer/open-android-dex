package com.ccrstech.openandroiddex.wmd;

/**
 * The size of the picture of the phone's screen: the largest of the screen's
 * shape that fits the room there is for it on the computer, and never larger
 * than the screen itself, whose pixels are all there is to show.
 *
 * <p>Both sides are even, as every encoder wants them, so the shape does not
 * always come out to the pixel. Android fits the screen into the picture and
 * leaves what is over black, half of it on each side. Only sizes where a single
 * line is over are taken: that one it leaves at the right or the bottom.
 * {@link #shownWidth} and {@link #shownHeight} say how much is screen, and the
 * computer shows no more than that.
 *
 * <p>Plain numbers, so that it can be tried without a phone
 * (test/phone-screen/ScreenSizeCheck.java).
 */
final class ScreenSize {

    /** The picture. */
    final int width;
    final int height;
    /** How much of it the screen fills, from the top left. */
    final int shownWidth;
    final int shownHeight;

    private ScreenSize(int width, int height, int shownWidth, int shownHeight) {
        this.width = width;
        this.height = height;
        this.shownWidth = shownWidth;
        this.shownHeight = shownHeight;
    }

    /**
     * For a screen of {@code sw}x{@code sh} in a room of {@code rw}x{@code rh}.
     * The room has the screen's shape too, rounded to a pixel, so a picture a
     * single pixel larger still fits it: one a size smaller would be stretched
     * to fill the window, and blurred.
     */
    static ScreenSize of(int sw, int sh, int rw, int rh) {
        int mostW = Math.min(sw, rw + 1), mostH = Math.min(sh, rh + 1);
        for (int w = mostW & ~1; w > 2; w -= 2) {
            int below = (int) ((long) sh * w / sw) & ~1;
            for (int h = below + 2; h >= below; h -= 2) {
                ScreenSize s = h > mostH || h < 2 ? null : placed(sw, sh, w, h);
                if (s != null) return s;
            }
        }
        return new ScreenSize(2, 2, 2, 2);
    }

    /**
     * The screen in a picture of {@code w}x{@code h}, as Android puts it there
     * (LogicalDisplay.configureDisplayLocked); null if it leaves a line black
     * before it.
     */
    private static ScreenSize placed(int sw, int sh, int w, int h) {
        long across = (long) w * sh, down = (long) h * sw;
        int shownW = across < down ? w : (int) (down / sh);
        int shownH = across < down ? (int) (across / sw) : h;
        return w - shownW > 1 || h - shownH > 1 ? null : new ScreenSize(w, h, shownW, shownH);
    }

    /**
     * The same picture. One of two pixels less is not as good: the computer's
     * window is as large as the best one for its room, and would stretch it over
     * its whole width, which takes half of the finest detail.
     */
    boolean same(ScreenSize s) {
        return s != null && s.width == width && s.height == height && s.shownWidth == shownWidth && s.shownHeight == shownHeight;
    }
}
