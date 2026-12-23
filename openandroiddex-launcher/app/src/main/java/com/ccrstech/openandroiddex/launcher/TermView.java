package com.ccrstech.openandroiddex.launcher;

import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.Rect;
import android.graphics.Typeface;
import android.net.Uri;
import android.text.InputType;
import android.util.TypedValue;
import android.view.ActionMode;
import android.view.GestureDetector;
import android.view.HapticFeedbackConstants;
import android.view.InputDevice;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.Menu;
import android.view.MenuItem;
import android.view.MotionEvent;
import android.view.PointerIcon;
import android.view.ScaleGestureDetector;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import android.widget.OverScroller;

import java.nio.charset.StandardCharsets;
import java.util.HashMap;
import java.util.Map;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * A terminal on the screen: {@link Term}'s cells, drawn, and everything typed,
 * pasted, tapped and dragged on them, sent to the program.
 *
 * <p>One view that draws text on a grid, with no layout and no spans, because
 * what it shows may be new sixty times a second. Characters of the phone's own
 * monospaced font are drawn a run at a time; the ones that font has to borrow
 * from another are fitted into their cells one by one; and lines, blocks and
 * dots, which only look right when they meet, are not text at all but
 * rectangles ({@link #figure}).
 *
 * <p>It knows nothing of processes. What is typed goes to its {@link Owner}.
 */
final class TermView extends View {

    interface Owner {
        /** For the program on the terminal. */
        void send(byte[] data);

        /** So many cells fit now. */
        void resized(int rows, int cols);

        /** {@link #CTRL} and {@link #ALT} as the row of keys has them. Asking uses them up. */
        int held();

        /** Pinched to this size, in sp. */
        void sized(float sp);
    }

    static final int CTRL = 1;
    static final int ALT = 2;

    static final float SIZE_DEFAULT = 13;
    static final float SIZE_MIN = 6;
    static final float SIZE_MAX = 30;

    private static final int CURSOR = 0xffffb547;
    private static final int SELECTED = 0xff3a4a78;
    /** How long half a frame is waited for before what there is of it is shown. */
    private static final long HOLD_MS = 150;

    private final Owner owner;
    private Term term;

    /** Regular, bold, italic, bold italic: {@link Term#BOLD} and half of {@link Term#ITALIC}. */
    private final Paint[] text = new Paint[4];
    /** Flat colour: backgrounds, the cursor, figures. */
    private final Paint flat = new Paint();
    /** Lines that are not straight up or across. */
    private final Paint line = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path path = new Path();

    private float size = SIZE_DEFAULT;
    /** A cell, in whole pixels, so that nothing drawn by the cell ever falls between two. */
    private int cellW = 1;
    private int cellH = 1;
    private int baseline;
    private final int pad;

    /** The newest rows are shown, and stay shown as more come. */
    private boolean following = true;
    /** Otherwise: the row number at the top of the view, times {@link #cellH}, in pixels. */
    private long viewTop;

    TermView(Context context, Owner owner) {
        super(context);
        this.owner = owner;
        pad = dp(6);
        for (int i = 0; i < text.length; i++) {
            Paint p = new Paint(Paint.ANTI_ALIAS_FLAG);
            p.setTypeface(Typeface.create(Typeface.MONOSPACE, i)); // Typeface.BOLD is 1, ITALIC 2
            // Two letters that join into one would leave a cell empty.
            p.setFontFeatureSettings("'liga' 0, 'clig' 0, 'calt' 0");
            text[i] = p;
        }
        line.setStyle(Paint.Style.STROKE);
        measureCell();
        setFocusable(true);
        setFocusableInTouchMode(true);
        // Android's own highlight of what has the focus would tint the screen.
        setDefaultFocusHighlightEnabled(false);
        setImportantForAutofill(IMPORTANT_FOR_AUTOFILL_NO);
        setPointerIcon(PointerIcon.getSystemIcon(context, PointerIcon.TYPE_TEXT));

        scroller = new OverScroller(context);
        gestures = new GestureDetector(context, new Fingers());
        pinch = new ScaleGestureDetector(context, new Pinch());
        pinch.setQuickScaleEnabled(false); // a double tap and drag is not a pinch here
        slop = ViewConfiguration.get(context).getScaledTouchSlop();
    }

    private int dp(float v) {
        return Math.round(v * getResources().getDisplayMetrics().density);
    }

    /** Show this terminal; null for none. */
    void show(Term t) {
        if (t == term) return;
        clearSelection();
        term = t;
        following = true;
        scroller.forceFinished(true);
        fit();
        invalidate();
    }

    /** Its program printed something. Any thread. */
    void printed() {
        Term t = term;
        if (t == null) return;
        if (t.holding()) {
            // Half a frame: the other half is what draws it, or time is up.
            if (!waiting) {
                waiting = true;
                postDelayed(letGo, HOLD_MS);
            }
            return;
        }
        postInvalidateOnAnimation();
    }

    private volatile boolean waiting;
    private final Runnable letGo = () -> {
        waiting = false;
        Term t = term;
        if (t != null && t.holding()) t.release();
        invalidate();
    };

    // ── the size of things ──

    float textSize() {
        return size;
    }

    void setTextSize(float sp) {
        sp = Math.max(SIZE_MIN, Math.min(SIZE_MAX, sp));
        if (sp == size) return;
        size = sp;
        measureCell();
        fit();
        invalidate();
    }

    /** The window went to another screen, or the phone's text size was changed. */
    void densityChanged() {
        measureCell();
        fit();
        invalidate();
    }

    /**
     * A cell as wide as the font's own characters, to the nearest whole pixel,
     * and the text sized to match exactly: a run of a hundred characters then
     * ends on the pixel the hundredth cell ends on.
     */
    private void measureCell() {
        float px = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, size, getResources().getDisplayMetrics());
        String many = "MMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMM";
        Paint p = text[0];
        p.setLetterSpacing(0);
        p.setTextSize(px);
        float wide = p.measureText(many) / many.length();
        cellW = Math.max(1, Math.round(wide));
        px *= cellW / Math.max(0.1f, wide);
        for (Paint each : text) {
            each.setLetterSpacing(0);
            each.setTextSize(px);
            // A bold made out of the regular one may be a little wider, and a
            // phone may round widths of its own: made up between the letters.
            float off = cellW - each.measureText(many) / many.length();
            if (Math.abs(off) > 0.002f) each.setLetterSpacing(off / px);
        }
        Paint.FontMetrics m = p.getFontMetrics();
        cellH = Math.max(1, (int) Math.ceil(m.descent - m.ascent));
        baseline = Math.round((cellH - (m.descent - m.ascent)) / 2 - m.ascent);
        widths.clear();
        // The phone's font may have been replaced by one that is not
        // monospaced after all: then every character goes into its own cell.
        even = Math.abs(p.measureText("i") - cellW) < 0.5f && Math.abs(p.measureText("W") - cellW) < 0.5f;
    }

    private boolean even = true;

    @Override
    protected void onSizeChanged(int w, int h, int oldW, int oldH) {
        super.onSizeChanged(w, h, oldW, oldH);
        fit();
    }

    /** Tell the terminal how many cells there are, if that has changed. */
    private void fit() {
        int w = getWidth() - 2 * pad;
        int h = getHeight() - pad;
        if (term == null || w <= 0 || h <= 0) return;
        int cols = Math.max(4, w / cellW);
        int rows = Math.max(2, h / cellH);
        if (rows == term.rows() && cols == term.cols()) return;
        clearSelection(); // the rows it was in have other numbers now
        following = true;
        owner.resized(rows, cols);
        invalidate();
    }

    /** Rows and columns this view has room for, for a terminal still to be opened; null before layout. */
    int[] room() {
        int w = getWidth() - 2 * pad;
        int h = getHeight() - pad;
        if (w <= 0 || h <= 0) return null;
        return new int[]{Math.max(2, h / cellH), Math.max(4, w / cellW)};
    }

    // ── drawing ──

    private final char[] run = new char[1024];
    /** Widths of characters the monospaced font may not have, by character and paint. */
    private final Map<Integer, Float> widths = new HashMap<>();

    @Override
    protected void onDraw(Canvas c) {
        Term t = term;
        if (t == null) {
            c.drawColor(Term.BACKGROUND);
            return;
        }
        // The reader waits for this, and this for the reader: both for as long
        // as it takes to note down a screen of text, a millisecond or two.
        synchronized (t) {
            boolean reversed = t.reversed();
            c.drawColor(reversed ? Term.FOREGROUND : Term.BACKGROUND);
            long max = t.screenTop() * cellH;
            long at = following ? max : Math.max(t.firstRow() * cellH, Math.min(max, viewTop));
            long row = Math.floorDiv(at, (long) cellH);
            int y = pad / 2 - (int) (at - row * cellH);
            long cursorRow = t.cursorShown() ? t.screenTop() + t.cursorY() : -1;
            long[] sel = selection();
            for (; y < getHeight(); row++, y += cellH) {
                Term.Line l = t.row(row);
                if (l == null) break;
                drawRow(c, t, l, row, y, reversed, sel);
                if (row == cursorRow) drawCursor(c, t, l, y, reversed);
            }
            if (sel != null && !dragging) drawHandles(c, t, at, sel);
            if (!following && max > t.firstRow() * cellH) drawBar(c, t, at, max);
        }
    }

    private void drawRow(Canvas c, Term t, Term.Line l, long row, int y, boolean reversed, long[] sel) {
        int cols = t.cols();
        int from = -1;
        int to = -1;
        if (sel != null && row >= sel[0] && row <= sel[2]) {
            from = row == sel[0] ? (int) sel[1] : 0;
            to = row == sel[2] ? (int) sel[3] : cols - 1;
        }
        // What is behind the text, in as few rectangles as it takes.
        int own = reversed ? Term.FOREGROUND : Term.BACKGROUND;
        int start = 0;
        int last = own;
        for (int i = 0; i <= cols; i++) {
            int b = i == cols ? own : i >= from && i <= to ? SELECTED : back(l.style(i), reversed);
            if (b == last && i < cols) continue;
            if (last != own) fill(c, last, pad + start * cellW, y, pad + i * cellW, y + cellH);
            start = i;
            last = b;
        }

        int n = Math.min(cols, l.cp.length);
        int i = 0;
        while (i < n) {
            int cp = l.cell(i);
            long style = l.style(i);
            if (cp == Term.TAIL || cp <= ' ' && !lined(style) || (Term.flags(style) & Term.HIDDEN) != 0) {
                i++;
                continue;
            }
            int color = i >= from && i <= to ? 0xffffffff : front(style, reversed);
            Paint p = paint(style);
            if (!runs(l, i)) {
                int cells = l.cell(i + 1) == Term.TAIL ? 2 : 1;
                glyph(c, cp, l.mark(i), pad + i * cellW, y, cells, color, p, style);
                i += cells;
                continue;
            }
            int first = i;
            int len = 0;
            int end = 0; // the run up to its last character that is not a space
            while (i < n && len < run.length && l.style(i) == style && runs(l, i)
                    && (i >= from && i <= to) == (first >= from && first <= to)) {
                int ch = l.cell(i++);
                run[len++] = ch == 0 ? ' ' : (char) ch;
                if (ch > ' ') end = len;
            }
            if (end > 0) {
                p.setColor(color);
                c.drawTextRun(run, 0, end, 0, end, pad + first * cellW, y + baseline, false, p);
            }
            if (lined(style)) under(c, style, color, pad + first * cellW, y, len * cellW);
        }
    }

    /** Characters that are drawn together: the font's own, or nothing at all. */
    private boolean runs(Term.Line l, int i) {
        int cp = l.cell(i);
        if (cp == 0 || cp == ' ') return true;
        return even && cp > ' ' && l.mark(i) == null
                && (cp < 0x7f || cp > 0xa0 && cp < 0x250 && Math.abs(width(cp, text[0]) - cellW) < 0.05f);
    }

    private Paint paint(long style) {
        int f = Term.flags(style);
        return text[((f & Term.BOLD) != 0 ? 1 : 0) + ((f & Term.ITALIC) != 0 ? 2 : 0)];
    }

    private static boolean lined(long style) {
        return (Term.flags(style) & (Term.UNDERLINE | Term.STRIKE)) != 0;
    }

    private void under(Canvas c, long style, int color, int x, int y, int w) {
        int thick = Math.max(1, cellH / 16);
        int f = Term.flags(style);
        if ((f & Term.UNDERLINE) != 0) {
            int at = Math.min(y + cellH - thick, y + baseline + thick * 2);
            fill(c, color, x, at, x + w, at + thick);
        }
        if ((f & Term.STRIKE) != 0) {
            int at = y + baseline - Math.round(cellH * 0.27f);
            fill(c, color, x, at, x + w, at + thick);
        }
    }

    private float width(int cp, Paint p) {
        int key = cp << 2 | (p == text[0] ? 0 : p == text[1] ? 1 : p == text[2] ? 2 : 3);
        Float w = widths.get(key);
        if (w == null) {
            w = p.measureText(new String(Character.toChars(cp)));
            if (widths.size() > 4000) widths.clear();
            widths.put(key, w);
        }
        return w;
    }

    /** One character by itself, kept inside its cells whatever font it came from. */
    private void glyph(Canvas c, int cp, String marks, int x, int y, int cells, int color, Paint p, long style) {
        int room = cells * cellW;
        if (lined(style)) under(c, style, color, x, y, room);
        if (cp <= ' ' || marks == null && figure(c, cp, x, y, color)) return;
        String s = new String(Character.toChars(cp));
        float w = width(cp, p);
        if (marks != null) s += marks;
        p.setColor(color);
        if (w > room + 0.5f) {
            int was = c.save();
            c.translate(x, 0);
            c.scale(room / w, 1);
            c.drawText(s, 0, y + baseline, p);
            c.restoreToCount(was);
        } else {
            c.drawText(s, x + (room - w) / 2, y + baseline, p);
        }
    }

    // ── colours ──

    private static int front(long style, boolean reversed) {
        int f = Term.flags(style);
        boolean swap = (f & Term.INVERSE) != 0 != reversed;
        int color = swap ? color(Term.bg(style), Term.BACKGROUND, false)
                : color(Term.fg(style), Term.FOREGROUND, (f & Term.BOLD) != 0);
        if ((f & Term.DIM) != 0) {
            color = 0xff000000 | (color >> 16 & 0xff) * 2 / 3 << 16 | (color >> 8 & 0xff) * 2 / 3 << 8
                    | (color & 0xff) * 2 / 3;
        }
        return color;
    }

    private static int back(long style, boolean reversed) {
        int f = Term.flags(style);
        boolean swap = (f & Term.INVERSE) != 0 != reversed;
        return swap ? color(Term.fg(style), Term.FOREGROUND, false)
                : color(Term.bg(style), Term.BACKGROUND, false);
    }

    private static int color(int c, int own, boolean bright) {
        if (c == 0) return own;
        if ((c & Term.RGB) != 0) return 0xff000000 | c & 0xffffff;
        // Bold text in one of the eight colours is in its bright one, as ever.
        return Term.palette(bright && c <= 8 ? c + 7 : c - 1);
    }

    private void fill(Canvas c, int color, float x0, float y0, float x1, float y1) {
        flat.setColor(color);
        c.drawRect(x0, y0, x1, y1, flat);
    }

    // ── the cursor, and what else is over the text ──

    private void drawCursor(Canvas c, Term t, Term.Line l, int y, boolean reversed) {
        int col = t.cursorX();
        if (l.cell(col) == Term.TAIL && col > 0) col--;
        int cells = l.cell(col + 1) == Term.TAIL ? 2 : 1;
        int x = pad + col * cellW;
        int w = cells * cellW;
        int thick = Math.max(2, dp(1.5f));
        if (!hasWindowFocus() || !isFocused()) {
            // Not the one that is typed into: only its outline.
            int o = Math.max(1, dp(1));
            fill(c, CURSOR, x, y, x + w, y + o);
            fill(c, CURSOR, x, y + cellH - o, x + w, y + cellH);
            fill(c, CURSOR, x, y, x + o, y + cellH);
            fill(c, CURSOR, x + w - o, y, x + w, y + cellH);
            return;
        }
        int shape = t.cursorShape();
        if (shape >= 5) {
            fill(c, CURSOR, x, y, x + thick, y + cellH);
        } else if (shape >= 3) {
            fill(c, CURSOR, x, y + cellH - thick, x + w, y + cellH);
        } else {
            fill(c, CURSOR, x, y, x + w, y + cellH);
            int cp = l.cell(col);
            long style = l.style(col);
            if (cp > ' ' && (Term.flags(style) & Term.HIDDEN) == 0) {
                glyph(c, cp, l.mark(col), x, y, cells, Term.BACKGROUND, paint(style), 0);
            }
        }
    }

    /** Where in the scrollback this is. */
    private void drawBar(Canvas c, Term t, long at, long max) {
        long min = t.firstRow() * cellH;
        float all = max - min + t.rows() * (float) cellH;
        float h = Math.max(dp(28), getHeight() * (t.rows() * cellH / all));
        float y = (getHeight() - h) * ((at - min) / (float) Math.max(1, max - min));
        flat.setColor(0x66b4bfcf);
        c.drawRoundRect(getWidth() - dp(4), y, getWidth() - dp(1), y + h, dp(2), dp(2), flat);
    }

    // ── figures: characters that are lines, blocks and dots ──

    /**
     * U+2500 to U+257F, two hexadecimal digits each: how the line goes from
     * the middle of the cell up, right, down and left, two bits a direction
     * (0 not at all, 1 light, 2 heavy, 3 double). Made from the characters' own
     * names in the Unicode tables.
     */
    private static final String BOX = "112244881122448811224488142418280506090a506090a0414281825464945898a468a8"
            + "4546854989864a8a15162526191a292a515261629192a1a25556656695599996a55a69a66a9aa9aa1122448833cc341c3c"
            + "070d0f70d0f043c1c374dcfc47cdcf371d3f73d1f377ddff14054150000000014010040280200821481284";
    /** U+2596 to U+259F, which quarters each has: see {@link #block}. */
    private static final String QUARTERS = "481d97b26e";

    /**
     * Lines, blocks and dot patterns, drawn to fill their cell to its edges, so
     * that a box is closed and a bar has no gaps whatever the font.
     *
     * @return false for a character that is not one of these
     */
    private boolean figure(Canvas c, int cp, int x, int y, int color) {
        if (cp >= 0x2500 && cp < 0x2580) {
            box(c, cp, x, y, color);
        } else if (cp >= 0x2580 && cp < 0x25a0) {
            block(c, cp, x, y, color);
        } else if (cp >= 0x2800 && cp < 0x2900) {
            flat.setColor(color);
            flat.setAntiAlias(true);
            float r = Math.max(1, Math.min(cellW / 5f, cellH / 10f));
            for (int i = 0; i < 8; i++) {
                if ((cp >> i & 1) == 0) continue;
                // Dots 1 to 3 go down the left, 4 to 6 the right, 7 and 8 are under them.
                int dx = i < 6 ? i / 3 : i - 6;
                int dy = i < 6 ? i % 3 : 3;
                c.drawCircle(x + cellW * (1 + 2 * dx) / 4f, y + cellH * (1 + 2 * dy) / 8f, r, flat);
            }
            flat.setAntiAlias(false);
        } else {
            return false;
        }
        return true;
    }

    private void block(Canvas c, int cp, int x, int y, int color) {
        int r = x + cellW;
        int b = y + cellH;
        int n = cp - 0x2580;
        if (n == 0) { // the upper half
            fill(c, color, x, y, r, y + cellH / 2);
        } else if (n <= 8) { // the lower eighths
            fill(c, color, x, b - Math.round(cellH * n / 8f), r, b);
        } else if (n < 0x10) { // the left ones, from seven down to one
            fill(c, color, x, y, x + Math.max(1, Math.round(cellW * (0x10 - n) / 8f)), b);
        } else if (n == 0x10) { // the right half
            fill(c, color, x + cellW / 2, y, r, b);
        } else if (n <= 0x13) { // a quarter, a half and three quarters of the colour
            fill(c, (n - 0x10) * 64 << 24 | color & 0xffffff, x, y, r, b);
        } else if (n == 0x14) {
            fill(c, color, x, y, r, y + Math.max(1, cellH / 8));
        } else if (n == 0x15) {
            fill(c, color, r - Math.max(1, cellW / 8), y, r, b);
        } else { // quarters of the cell: upper left 1, upper right 2, lower left 4, lower right 8
            int q = Character.digit(QUARTERS.charAt(n - 0x16), 16);
            int mx = x + cellW / 2;
            int my = y + cellH / 2;
            if ((q & 1) != 0) fill(c, color, x, y, mx, my);
            if ((q & 2) != 0) fill(c, color, mx, y, r, my);
            if ((q & 4) != 0) fill(c, color, x, my, mx, b);
            if ((q & 8) != 0) fill(c, color, mx, my, r, b);
        }
    }

    private void box(Canvas c, int cp, int x, int y, int color) {
        int n = cp - 0x2500;
        int t = Math.max(1, Math.round(cellH / 16f)); // a light line
        int mx = x + (cellW - t) / 2; // where the light lines cross
        int my = y + (cellH - t) / 2;
        int code = Character.digit(BOX.charAt(n * 2), 16) << 4 | Character.digit(BOX.charAt(n * 2 + 1), 16);
        int up = code >> 6;
        int right = code >> 4 & 3;
        int down = code >> 2 & 3;
        int left = code & 3;

        if (n >= 0x6d && n <= 0x73) {
            bend(c, n, x, y, t, mx + t / 2f, my + t / 2f, color);
            return;
        }
        int dashes = n >= 4 && n < 8 ? 3 : n >= 8 && n < 12 ? 4 : n >= 0x4c && n < 0x50 ? 2 : 0;
        int h = Math.max(1, t / 2); // a heavy line has this much more on both sides
        if (dashes > 0) {
            boolean across = left != 0;
            int more = (across ? left : up) == 2 ? h : 0;
            float len = (across ? cellW : cellH) / (float) dashes;
            for (int i = 0; i < dashes; i++) {
                float a = i * len + len / 6;
                float b = (i + 1) * len - len / 6;
                if (across) fill(c, color, x + a, my - more, x + b, my + t + more);
                else fill(c, color, mx - more, y + a, mx + t + more, y + b);
            }
            return;
        }
        // Each of the four, from its edge of the cell to where it meets the rest.
        int r = x + cellW;
        int b = y + cellH;
        if (up == 3) {
            fill(c, color, mx - t - 1, y, mx - 1, my + stop(left, right, down, t));
            fill(c, color, mx + t + 1, y, mx + 2 * t + 1, my + stop(right, left, down, t));
        } else if (up > 0) {
            int o = up == 2 ? h : 0;
            fill(c, color, mx - o, y, mx + t + o, my + stop1(left, right, down, t, h));
        }
        if (down == 3) {
            fill(c, color, mx - t - 1, my + t - stop(left, right, up, t), mx - 1, b);
            fill(c, color, mx + t + 1, my + t - stop(right, left, up, t), mx + 2 * t + 1, b);
        } else if (down > 0) {
            int o = down == 2 ? h : 0;
            fill(c, color, mx - o, my + t - stop1(left, right, up, t, h), mx + t + o, b);
        }
        if (left == 3) {
            fill(c, color, x, my - t - 1, mx + stop(up, down, right, t), my - 1);
            fill(c, color, x, my + t + 1, mx + stop(down, up, right, t), my + 2 * t + 1);
        } else if (left > 0) {
            int o = left == 2 ? h : 0;
            fill(c, color, x, my - o, mx + stop1(up, down, right, t, h), my + t + o);
        }
        if (right == 3) {
            fill(c, color, mx + t - stop(up, down, left, t), my - t - 1, r, my - 1);
            fill(c, color, mx + t - stop(down, up, left, t), my + t + 1, r, my + 2 * t + 1);
        } else if (right > 0) {
            int o = right == 2 ? h : 0;
            fill(c, color, mx + t - stop1(up, down, left, t, h), my - o, r, my + t + o);
        }
    }

    /**
     * How far one of the two lines of a double one goes, counted from the near
     * side of the middle, so that corners close and crossings stay open.
     *
     * @param side what leaves the cell on this line's own side, {@code other}
     *             on the other side, {@code on} straight ahead
     */
    private static int stop(int side, int other, int on, int t) {
        if (side == 3) return -1; // joins the nearer line of that one
        if (side != 0 || on != 0 || other != 3) return t; // to the middle
        return 2 * t + 1; // round the outside of the corner
    }

    /** The same for a single line, light or heavy. */
    private static int stop1(int a, int b, int on, int t, int h) {
        if (a != 3 && b != 3) return t + (a == 2 || b == 2 ? h : 0);
        if (on != 0) return t;
        return a != 0 && b != 0 ? -1 : 2 * t + 1;
    }

    /** The round corners, and the three diagonals. */
    private void bend(Canvas c, int n, int x, int y, int t, float mx, float my, int color) {
        line.setColor(color);
        line.setStrokeWidth(t);
        int r = x + cellW;
        int b = y + cellH;
        if (n >= 0x71) {
            if (n != 0x72) c.drawLine(x, b, r, y, line);
            if (n != 0x71) c.drawLine(x, y, r, b, line);
            return;
        }
        boolean down = n <= 0x6e;
        boolean right = n == 0x6d || n == 0x70;
        float turn = Math.min(cellW, cellH) / 2f;
        path.rewind();
        path.moveTo(mx, down ? b : y);
        path.lineTo(mx, down ? my + turn : my - turn);
        path.quadTo(mx, my, right ? mx + turn : mx - turn, my);
        path.lineTo(right ? r : x, my);
        c.drawPath(path, line);
    }

    // ── scrolling ──

    private final OverScroller scroller;
    private int scrolled;
    /** Pixels, or turns of the wheel, not yet worth a whole row. */
    private float part;

    /**
     * Move by this many pixels, down for more: through the scrollback, or, for
     * a program that has the whole screen, by turning its wheel or pressing its
     * arrow keys.
     *
     * @return false when there was nowhere left to go
     */
    private boolean scroll(float px, float x, float y) {
        Term t = term;
        if (t == null) return false;
        if (t.wantsMouse() || t.scrollsWithArrows()) {
            part += px / cellH;
            int n = (int) part;
            part -= n;
            turn(t, n, x, y);
            return true;
        }
        long max = t.screenTop() * cellH;
        long min = t.firstRow() * cellH;
        long was = following ? max : viewTop;
        part += px;
        int whole = (int) part;
        part -= whole;
        long at = Math.max(min, Math.min(max, was + whole));
        following = at >= max;
        viewTop = at;
        if (at != was) {
            invalidate();
            if (mode != null) mode.invalidateContentRect();
        }
        return at == was + whole;
    }

    private void turn(Term t, int rows, float x, float y) {
        for (int i = Math.min(Math.abs(rows), 100); i > 0; i--) {
            byte[] b = t.wantsMouse()
                    ? t.mouse(rows < 0 ? Term.WHEEL_UP : Term.WHEEL_DOWN, col(x), (int) (row(y) - t.screenTop()),
                    true, false, false, false, false)
                    : t.key(rows < 0 ? Term.UP : Term.DOWN, false, false, false);
            if (b != null) owner.send(b);
        }
    }

    /** By rows of the scrollback, for the keyboard. */
    private void scrollRows(int rows) {
        scroll(rows * (float) cellH, 0, 0);
    }

    @Override
    public void computeScroll() {
        if (!scroller.computeScrollOffset()) return;
        int at = scroller.getCurrY();
        if (scroll(at - scrolled, downX, downY)) postInvalidateOnAnimation();
        else scroller.forceFinished(true);
        scrolled = at;
    }

    /** To the newest row: what typing does. */
    private void follow() {
        scroller.forceFinished(true);
        if (following) return;
        following = true;
        invalidate();
    }

    /** The cell under a point, held inside the text. */
    private int col(float x) {
        return Math.max(0, Math.min(term.cols() - 1, (int) Math.floor((x - pad) / cellW)));
    }

    private long row(float y) {
        long top = following ? term.screenTop() * cellH : viewTop;
        long r = Math.floorDiv(top + (long) Math.floor(y - pad / 2f), (long) cellH);
        return Math.max(term.firstRow(), Math.min(term.screenTop() + term.rows() - 1, r));
    }

    // ── fingers ──

    private final GestureDetector gestures;
    private final ScaleGestureDetector pinch;
    private final int slop;
    private float downX;
    private float downY;

    @Override
    public boolean onTouchEvent(MotionEvent e) {
        if (term == null) return false;
        if (e.getActionMasked() == MotionEvent.ACTION_DOWN) {
            downX = e.getX();
            downY = e.getY();
            part = 0;
            scroller.forceFinished(true);
        }
        if (e.isFromSource(InputDevice.SOURCE_MOUSE)) return byMouse(e);
        pinch.onTouchEvent(e);
        if (e.getPointerCount() > 1 || pinch.isInProgress()) {
            MotionEvent stop = MotionEvent.obtain(e);
            stop.setAction(MotionEvent.ACTION_CANCEL);
            gestures.onTouchEvent(stop);
            stop.recycle();
            return true;
        }
        if (dragSelection(e)) return true;
        gestures.onTouchEvent(e);
        return true;
    }

    private final class Fingers extends GestureDetector.SimpleOnGestureListener {
        @Override
        public boolean onDown(MotionEvent e) {
            return true;
        }

        @Override
        public boolean onSingleTapUp(MotionEvent e) {
            performClick();
            requestFocus();
            if (selected || mode != null) {
                clearSelection();
                return true;
            }
            // In a program with buttons a tap is a click; the keyboard has a
            // button of its own in the bar.
            if (!click(e.getX(), e.getY())) keyboard(true);
            return true;
        }

        @Override
        public boolean onScroll(MotionEvent from, MotionEvent e, float dx, float dy) {
            scroll(dy, e.getX(), e.getY());
            return true;
        }

        @Override
        public boolean onFling(MotionEvent from, MotionEvent e, float vx, float vy) {
            scrolled = 0;
            downX = e.getX();
            downY = e.getY();
            scroller.fling(0, 0, 0, Math.round(-vy), 0, 0, Integer.MIN_VALUE / 2, Integer.MAX_VALUE / 2);
            postInvalidateOnAnimation();
            return true;
        }

        @Override
        public void onLongPress(MotionEvent e) {
            if (pinch.isInProgress()) return;
            performHapticFeedback(HapticFeedbackConstants.LONG_PRESS);
            requestFocus();
            selectWord(e.getX(), e.getY());
            dragging = selected;
            anchored = selected ? selection() : null;
            if (!dragging) showMode();
        }
    }

    private final class Pinch extends ScaleGestureDetector.SimpleOnScaleGestureListener {
        private float began;

        @Override
        public boolean onScaleBegin(ScaleGestureDetector d) {
            began = size;
            return true;
        }

        @Override
        public boolean onScale(ScaleGestureDetector d) {
            // Whole steps: each one lays every row out again, and tells the
            // program it has another size.
            began *= d.getScaleFactor();
            setTextSize(Math.round(began));
            return true;
        }

        @Override
        public void onScaleEnd(ScaleGestureDetector d) {
            owner.sized(size);
        }
    }

    /** A click with the left button, for a program that has asked for the mouse. */
    private boolean click(float x, float y) {
        byte[] down = report(0, x, y, true, false, 0);
        if (down == null) return false;
        owner.send(down);
        byte[] up = report(0, x, y, false, false, 0);
        if (up != null) owner.send(up);
        return true;
    }

    private byte[] report(int button, float x, float y, boolean down, boolean moved, int meta) {
        return term.mouse(button, col(x), (int) (row(y) - term.screenTop()), down, moved,
                (meta & KeyEvent.META_SHIFT_ON) != 0, (meta & KeyEvent.META_ALT_ON) != 0,
                (meta & KeyEvent.META_CTRL_ON) != 0);
    }

    @Override
    public boolean performClick() {
        return super.performClick();
    }

    // ── a mouse ──

    /** The button that went down in a program that wants the mouse; -1 for none. */
    private int held = -1;
    private long clickedAt;
    /** The cell the program was last told the pointer is over. */
    private int toldCol = -1;
    private long toldRow = -1;

    /**
     * A mouse or a touchpad. Its left button selects, the right one opens the
     * menu, the middle one pastes; a program that asked for the mouse gets all
     * three, and Shift takes them back, as in any terminal.
     */
    private boolean byMouse(MotionEvent e) {
        float x = e.getX();
        float y = e.getY();
        lastWasMouse = true;
        switch (e.getActionMasked()) {
            case MotionEvent.ACTION_DOWN: {
                requestFocus();
                int buttons = e.getButtonState();
                int b = (buttons & MotionEvent.BUTTON_SECONDARY) != 0 ? 2
                        : (buttons & MotionEvent.BUTTON_TERTIARY) != 0 ? 1 : 0;
                boolean mine = (e.getMetaState() & KeyEvent.META_SHIFT_ON) != 0;
                byte[] r = mine ? null : report(b, x, y, true, false, e.getMetaState());
                if (r != null) {
                    held = b;
                    owner.send(r);
                    return true;
                }
                if (b == 2) {
                    showMode();
                    return true;
                }
                clearSelection();
                if (b == 1) {
                    paste();
                    return true;
                }
                if (e.getEventTime() - clickedAt < ViewConfiguration.getDoubleTapTimeout()) selectWord(x, y);
                clickedAt = e.getEventTime();
                anchored = selected ? selection() : new long[]{row(y), col(x), row(y), col(x)};
                dragging = true;
                return true;
            }
            case MotionEvent.ACTION_MOVE:
                if (held >= 0) {
                    tellMoved(held, x, y, e.getMetaState());
                } else if (dragging && (selected || Math.hypot(x - downX, y - downY) > slop / 2f)) {
                    extend(x, y);
                }
                return true;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_CANCEL:
                if (held >= 0) {
                    byte[] r = report(held, x, y, false, false, e.getMetaState());
                    if (r != null) owner.send(r);
                    held = -1;
                }
                stopDragging();
                return true;
            default:
                return true;
        }
    }

    /** The pointer is over another cell. Within one there is nothing to tell. */
    private void tellMoved(int button, float x, float y, int meta) {
        int c = col(x);
        long r = row(y);
        if (c == toldCol && r == toldRow) return;
        toldCol = c;
        toldRow = r;
        byte[] b = report(button, x, y, true, true, meta);
        if (b != null) owner.send(b);
    }

    /** A mouse with nothing pressed, for the few programs that follow it. */
    @Override
    public boolean onHoverEvent(MotionEvent e) {
        if (term != null && term.wantsMouse() && e.getActionMasked() == MotionEvent.ACTION_HOVER_MOVE) {
            tellMoved(3, e.getX(), e.getY(), e.getMetaState());
        }
        return super.onHoverEvent(e);
    }

    @Override
    public boolean onGenericMotionEvent(MotionEvent e) {
        if (term != null && e.getActionMasked() == MotionEvent.ACTION_SCROLL) {
            scroller.forceFinished(true);
            scroll(-e.getAxisValue(MotionEvent.AXIS_VSCROLL) * 3 * cellH, e.getX(), e.getY());
            return true;
        }
        return super.onGenericMotionEvent(e);
    }

    // ── selecting ──

    private boolean selected;
    /** The two ends, both included, in the order they were made. */
    private long fromRow;
    private int fromCol;
    private long toRow;
    private int toCol;
    /** What the selection grows from while a finger or the mouse drags it. */
    private long[] anchored;
    private boolean dragging;
    /** Which end's handle a finger has: 0 the first, 1 the last, -1 neither. */
    private int handle = -1;
    private ActionMode mode;

    /** First cell and last, in reading order; null when nothing is selected. */
    private long[] selection() {
        if (!selected) return null;
        if (fromRow < toRow || fromRow == toRow && fromCol <= toCol) {
            return new long[]{fromRow, fromCol, toRow, toCol};
        }
        return new long[]{toRow, toCol, fromRow, fromCol};
    }

    private void select(long[] s) {
        selected = true;
        fromRow = s[0];
        fromCol = (int) s[1];
        toRow = s[2];
        toCol = (int) s[3];
        invalidate();
    }

    private void selectWord(float x, float y) {
        long[] w = term.word(row(y), col(x));
        if (term.text(w[0], (int) w[1], w[2], (int) w[3]).trim().isEmpty()) clearSelection();
        else select(w);
    }

    void selectAll() {
        if (term == null) return;
        select(new long[]{term.firstRow(), 0, term.screenTop() + term.rows() - 1, term.cols() - 1});
        showMode();
    }

    private void clearSelection() {
        dragging = false;
        handle = -1;
        removeCallbacks(edge);
        if (mode != null) mode.finish();
        if (!selected) return;
        selected = false;
        invalidate();
    }

    /** From where it began to this point. */
    private void extend(float x, float y) {
        long r = row(y);
        int c = col(x);
        long[] a = anchored;
        boolean before = r < a[0] || r == a[0] && c < a[1];
        select(before ? new long[]{r, c, a[2], a[3]} : r > a[2] || r == a[2] && c > a[3]
                ? new long[]{a[0], a[1], r, c} : a);
        dragX = x;
        dragY = y;
        removeCallbacks(edge);
        if (y < 0 || y > getHeight()) postDelayed(edge, 40);
    }

    private float dragX;
    private float dragY;

    /** Held past the edge, the text comes to it. */
    private final Runnable edge = () -> {
        if (!dragging || term == null) return;
        scroll(dragY < 0 ? -cellH : cellH, dragX, dragY);
        extend(dragX, dragY);
    };

    private void stopDragging() {
        boolean was = dragging;
        dragging = false;
        handle = -1;
        removeCallbacks(edge);
        invalidate();
        // With the mouse there is a right button for it.
        if (was && selected && !lastWasMouse) showMode();
    }

    private boolean lastWasMouse;

    /**
     * A finger on one of the two handles, or still down after the long press
     * that selected a word.
     */
    private boolean dragSelection(MotionEvent e) {
        lastWasMouse = false;
        switch (e.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                if (!selected) return false;
                handle = handleAt(e.getX(), e.getY());
                if (handle < 0) return false;
                long[] s = selection();
                // The other end stays where it is.
                anchored = handle == 0 ? new long[]{s[2], s[3], s[2], s[3]} : new long[]{s[0], s[1], s[0], s[1]};
                dragging = true;
                if (mode != null) mode.finish();
                return true;
            case MotionEvent.ACTION_MOVE:
                if (!dragging) return false;
                // The finger is under the handle, and the handle under the text.
                extend(e.getX(), handle >= 0 ? e.getY() - cellH : e.getY());
                return true;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_CANCEL:
                if (!dragging) return false;
                stopDragging();
                MotionEvent stop = MotionEvent.obtain(e);
                stop.setAction(MotionEvent.ACTION_CANCEL);
                gestures.onTouchEvent(stop);
                stop.recycle();
                return true;
            default:
                return dragging;
        }
    }

    /** Where an end of the selection has its handle: just under the outer corner of its cell. */
    private float[] handleSpot(long[] s, int which, long at) {
        long r = which == 0 ? s[0] : s[2];
        long c = which == 0 ? s[1] : s[3] + 1;
        return new float[]{pad + c * cellW, pad / 2f + (r + 1) * cellH - at};
    }

    private long top() {
        return following ? term.screenTop() * cellH : viewTop;
    }

    private int handleAt(float x, float y) {
        long[] s = selection();
        float reach = dp(26);
        int best = -1;
        for (int i = 0; i < 2; i++) {
            float[] p = handleSpot(s, i, top());
            float d = (float) Math.hypot(x - p[0], y - p[1] - dp(8));
            if (d < reach) {
                reach = d;
                best = i;
            }
        }
        return best;
    }

    private void drawHandles(Canvas c, Term t, long at, long[] s) {
        if (lastWasMouse) return;
        flat.setColor(CURSOR);
        flat.setAntiAlias(true);
        for (int i = 0; i < 2; i++) {
            float[] p = handleSpot(s, i, at);
            if (p[1] < 0 || p[1] > getHeight()) continue;
            c.drawRect(p[0] - dp(1), p[1] - cellH, p[0] + dp(1), p[1] + dp(2), flat);
            c.drawCircle(p[0], p[1] + dp(8), dp(7), flat);
        }
        flat.setAntiAlias(false);
    }

    // ── copy and paste ──

    private static final Pattern LINK = Pattern.compile("https?://[^\\s<>\"'`]+");

    private static final int COPY = 1;
    private static final int PASTE = 2;
    private static final int ALL = 3;
    private static final int OPEN = 4;

    private String selectedText() {
        long[] s = selection();
        return s == null ? "" : term.text(s[0], (int) s[1], s[2], (int) s[3]);
    }

    private String selectedLink() {
        Matcher m = LINK.matcher(selectedText());
        return m.find() ? m.group() : null;
    }

    /** Copy, Paste and the rest, floating beside what is selected, or beside the pointer. */
    private void showMode() {
        if (mode != null) mode.finish();
        mode = startActionMode(new ActionMode.Callback2() {
            @Override
            public boolean onCreateActionMode(ActionMode m, Menu menu) {
                if (selected) menu.add(0, COPY, 0, android.R.string.copy);
                if (canPaste()) menu.add(0, PASTE, 1, android.R.string.paste);
                if (selectedLink() != null) menu.add(0, OPEN, 2, R.string.lx_open);
                menu.add(0, ALL, 3, android.R.string.selectAll);
                for (int i = 0; i < menu.size(); i++) {
                    menu.getItem(i).setShowAsAction(MenuItem.SHOW_AS_ACTION_ALWAYS);
                }
                return true;
            }

            @Override
            public boolean onPrepareActionMode(ActionMode m, Menu menu) {
                return false;
            }

            @Override
            public boolean onActionItemClicked(ActionMode m, MenuItem item) {
                switch (item.getItemId()) {
                    case COPY: copy(); break;
                    case PASTE: paste(); break;
                    case OPEN: open(selectedLink()); break;
                    case ALL: post(TermView.this::selectAll); return true;
                    default: return false;
                }
                clearSelection();
                return true;
            }

            @Override
            public void onDestroyActionMode(ActionMode m) {
                if (mode == m) mode = null;
            }

            @Override
            public void onGetContentRect(ActionMode m, View v, Rect out) {
                long[] s = selection();
                if (s == null) {
                    out.set((int) downX, (int) downY - cellH, (int) downX + 1, (int) downY + cellH);
                    return;
                }
                long top = top();
                int y0 = (int) Math.max(0, s[0] * cellH - top);
                int y1 = (int) Math.min(getHeight(), (s[2] + 1) * cellH - top + dp(18));
                boolean one = s[0] == s[2];
                out.set(one ? pad + (int) s[1] * cellW : 0, y0,
                        one ? pad + (int) (s[3] + 1) * cellW : getWidth(), Math.max(y0 + 1, y1));
            }
        }, ActionMode.TYPE_FLOATING);
    }

    private ClipboardManager clipboard() {
        return getContext().getSystemService(ClipboardManager.class);
    }

    /** There is something on the clipboard. */
    boolean canPaste() {
        ClipboardManager cm = clipboard();
        return cm != null && cm.hasPrimaryClip();
    }

    /** @return false when nothing is selected */
    boolean copy() {
        String s = selectedText();
        if (s.isEmpty()) return false;
        try {
            ClipboardManager cm = clipboard();
            if (cm != null) cm.setPrimaryClip(ClipData.newPlainText("Linux", s));
        } catch (RuntimeException e) {
            DexLog.warn("linux", "clipboard", e); // too much for one Binder call, or refused
        }
        return true;
    }

    void paste() {
        if (term == null) return;
        try {
            ClipboardManager cm = clipboard();
            ClipData clip = cm == null ? null : cm.getPrimaryClip();
            if (clip == null || clip.getItemCount() == 0) return;
            CharSequence s = clip.getItemAt(0).coerceToText(getContext());
            if (s != null && s.length() > 0) type(term.paste(s.toString()));
        } catch (RuntimeException e) {
            DexLog.warn("linux", "clipboard", e);
        }
    }

    private void open(String link) {
        if (link == null) return;
        try {
            getContext().startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(link))
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        } catch (ActivityNotFoundException | SecurityException e) {
            DexLog.warn("linux", "nothing opens " + Uri.parse(link).getScheme(), e);
        }
    }

    // ── typing ──

    /** To the program, with the newest rows back in view. */
    private void type(byte[] b) {
        if (b == null || b.length == 0) return;
        follow();
        owner.send(b);
    }

    /** One of {@link Term}'s keys, from the row of keys. */
    void press(int key) {
        if (term == null) return;
        int mods = owner.held();
        type(term.key(key, false, (mods & ALT) != 0, (mods & CTRL) != 0));
    }

    /** Text from a keyboard on the screen, or a character from the row of keys. */
    void text(String s) {
        if (term == null || s.isEmpty()) return;
        if (s.length() > 1 && s.indexOf('\n') >= 0) { // the keyboard's own clipboard
            type(term.paste(s));
            return;
        }
        int mods = owner.held();
        int cp = s.codePointAt(0);
        if (mods != 0 && Character.charCount(cp) == s.length()) {
            character(cp, (mods & CTRL) != 0, (mods & ALT) != 0);
        } else {
            type(s.replace('\n', '\r').getBytes(StandardCharsets.UTF_8));
        }
    }

    private void character(int cp, boolean ctrl, boolean alt) {
        int c = ctrl && cp < 0x80 ? Term.control((char) cp) : -1;
        byte[] b = c >= 0 ? new byte[]{(byte) c}
                : new String(Character.toChars(cp == '\n' ? '\r' : cp)).getBytes(StandardCharsets.UTF_8);
        if (alt) {
            byte[] with = new byte[b.length + 1];
            with[0] = 0x1b;
            System.arraycopy(b, 0, with, 1, b.length);
            b = with;
        }
        type(b);
    }

    void keyboard(boolean show) {
        InputMethodManager imm = getContext().getSystemService(InputMethodManager.class);
        if (imm == null) return;
        if (show) {
            requestFocus();
            imm.showSoftInput(this, 0);
        } else {
            imm.hideSoftInputFromWindow(getWindowToken(), 0);
        }
    }

    @Override
    public boolean onCheckIsTextEditor() {
        return true;
    }

    /**
     * What keyboards are told: plain visible text that is nobody's to correct,
     * suggest or learn. A visible password is the one kind of field in which
     * they all leave what is typed alone, and most add a row of digits to it.
     */
    @Override
    public InputConnection onCreateInputConnection(EditorInfo out) {
        out.inputType = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
                | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
        out.imeOptions = EditorInfo.IME_ACTION_NONE | EditorInfo.IME_FLAG_NO_FULLSCREEN
                | EditorInfo.IME_FLAG_NO_EXTRACT_UI | EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING;
        out.initialSelStart = 0;
        out.initialSelEnd = 0;
        return new Typing();
    }

    /**
     * A keyboard writes into a field and goes back over it; a terminal only
     * takes keys, one after another. So a word the keyboard is still changing
     * is sent as it stands, and each change to it as backspaces and what is
     * new.
     */
    private final class Typing extends BaseInputConnection {
        private String composing = "";

        Typing() {
            super(TermView.this, true);
        }

        private void replace(String now) {
            int same = 0;
            int least = Math.min(composing.length(), now.length());
            while (same < least && composing.charAt(same) == now.charAt(same)) same++;
            if (same > 0 && Character.isHighSurrogate(now.charAt(same - 1))) same--;
            for (int i = composing.codePointCount(same, composing.length()); i > 0; i--) back();
            composing = "";
            text(now.substring(same));
        }

        private void back() {
            type(term == null ? null : term.key(Term.BACKSPACE, false, false, false));
        }

        @Override
        public boolean commitText(CharSequence s, int at) {
            replace(s.toString());
            return true;
        }

        @Override
        public boolean setComposingText(CharSequence s, int at) {
            String now = s.toString();
            replace(now);
            composing = now;
            return true;
        }

        @Override
        public boolean setComposingRegion(int from, int to) {
            return true; // there is no text behind the cursor to go back to
        }

        @Override
        public boolean finishComposingText() {
            composing = "";
            return true;
        }

        @Override
        public boolean deleteSurroundingText(int before, int after) {
            for (int i = Math.min(before, 1000); i > 0; i--) back();
            for (int i = Math.min(after, 1000); i > 0 && term != null; i--) {
                type(term.key(Term.DELETE, false, false, false));
            }
            if (composing.length() > before) composing = composing.substring(0, composing.length() - before);
            else composing = "";
            return true;
        }

        @Override
        public boolean deleteSurroundingTextInCodePoints(int before, int after) {
            return deleteSurroundingText(before, after);
        }

        @Override
        public boolean performEditorAction(int action) {
            press(Term.ENTER);
            return true;
        }

        @Override
        public boolean performContextMenuAction(int id) {
            if (id == android.R.id.paste || id == android.R.id.pasteAsPlainText) paste();
            else if (id == android.R.id.copy) copy();
            else if (id == android.R.id.selectAll) selectAll();
            else return false;
            return true;
        }
    }

    // ── a keyboard with keys ──

    /** An accent waiting for its letter (a dead key). */
    private int accent;

    /** {@link Term}'s name for a key that is not a character; -1 for the rest. */
    private static int named(int code) {
        switch (code) {
            case KeyEvent.KEYCODE_DPAD_UP: return Term.UP;
            case KeyEvent.KEYCODE_DPAD_DOWN: return Term.DOWN;
            case KeyEvent.KEYCODE_DPAD_LEFT: return Term.LEFT;
            case KeyEvent.KEYCODE_DPAD_RIGHT: return Term.RIGHT;
            case KeyEvent.KEYCODE_MOVE_HOME: return Term.HOME;
            case KeyEvent.KEYCODE_MOVE_END: return Term.END;
            case KeyEvent.KEYCODE_INSERT: return Term.INSERT;
            case KeyEvent.KEYCODE_FORWARD_DEL: return Term.DELETE;
            case KeyEvent.KEYCODE_PAGE_UP: return Term.PAGE_UP;
            case KeyEvent.KEYCODE_PAGE_DOWN: return Term.PAGE_DOWN;
            case KeyEvent.KEYCODE_ENTER:
            case KeyEvent.KEYCODE_NUMPAD_ENTER:
            case KeyEvent.KEYCODE_DPAD_CENTER: return Term.ENTER;
            case KeyEvent.KEYCODE_TAB: return Term.TAB;
            case KeyEvent.KEYCODE_ESCAPE: return Term.ESCAPE;
            case KeyEvent.KEYCODE_DEL: return Term.BACKSPACE;
            default:
                return code >= KeyEvent.KEYCODE_F1 && code <= KeyEvent.KEYCODE_F12
                        ? Term.F1 + code - KeyEvent.KEYCODE_F1 : -1;
        }
    }

    @Override
    public boolean onKeyPreIme(int code, KeyEvent e) {
        // Back ends a selection before it hides the keyboard or leaves.
        if (code == KeyEvent.KEYCODE_BACK && (selected || mode != null)) {
            if (e.getAction() == KeyEvent.ACTION_UP) clearSelection();
            return true;
        }
        return super.onKeyPreIme(code, e);
    }

    @Override
    public boolean onKeyDown(int code, KeyEvent e) {
        if (term == null || e.isMetaPressed()) return super.onKeyDown(code, e);
        int meta = e.getMetaState();
        boolean shift = e.isShiftPressed();
        boolean ctrl = e.isCtrlPressed();
        // The right one is AltGr, which makes characters and is no Alt.
        boolean altGr = (meta & KeyEvent.META_ALT_RIGHT_ON) != 0;
        boolean alt = e.isAltPressed() && !altGr;
        if (ctrl && shift) {
            if (code == KeyEvent.KEYCODE_C) {
                copy();
                return true;
            }
            if (code == KeyEvent.KEYCODE_V) {
                paste();
                return true;
            }
        }
        if (shift && !ctrl && !alt && !term.fullScreen()) {
            int page = Math.max(1, term.rows() - 1);
            if (code == KeyEvent.KEYCODE_PAGE_UP) {
                scrollRows(-page);
                return true;
            }
            if (code == KeyEvent.KEYCODE_PAGE_DOWN) {
                scrollRows(page);
                return true;
            }
        }
        if (shift && !ctrl && code == KeyEvent.KEYCODE_INSERT) {
            paste();
            return true;
        }
        int key = named(code);
        if (key >= 0) {
            int mods = owner.held();
            type(term.key(key, shift, alt || (mods & ALT) != 0, ctrl || (mods & CTRL) != 0));
            return true;
        }
        int own = KeyEvent.META_SHIFT_MASK | KeyEvent.META_CAPS_LOCK_ON | KeyEvent.META_NUM_LOCK_ON
                | (altGr ? KeyEvent.META_ALT_MASK : 0);
        int c = e.getUnicodeChar(meta & own);
        if (c == 0) return super.onKeyDown(code, e);
        int mods = owner.held();
        ctrl |= (mods & CTRL) != 0;
        alt |= (mods & ALT) != 0;
        if ((c & KeyCharacterMap.COMBINING_ACCENT) != 0) {
            if (accent != 0) character(accent, false, false); // twice: the accent by itself
            accent = accent != 0 ? 0 : c & KeyCharacterMap.COMBINING_ACCENT_MASK;
            return true;
        }
        if (accent != 0) {
            int both = KeyCharacterMap.getDeadChar(accent, c);
            if (both > 0) c = both;
            else character(accent, false, false);
            accent = 0;
        }
        // On a keyboard for another alphabet, Ctrl+C is still the key marked C.
        if (ctrl && c >= 0x80 && code >= KeyEvent.KEYCODE_A && code <= KeyEvent.KEYCODE_Z) {
            c = 'a' + code - KeyEvent.KEYCODE_A;
        }
        character(c, ctrl, alt);
        return true;
    }

    @Override
    public boolean onKeyMultiple(int code, int count, KeyEvent e) {
        @SuppressWarnings("deprecation")
        String s = e.getCharacters();
        if (code != KeyEvent.KEYCODE_UNKNOWN || s == null) return super.onKeyMultiple(code, count, e);
        text(s);
        return true;
    }

    // ── focus, and those who hear the screen ──

    @Override
    protected void onFocusChanged(boolean in, int direction, Rect from) {
        super.onFocusChanged(in, direction, from);
        invalidate();
    }

    @Override
    public void onWindowFocusChanged(boolean in) {
        super.onWindowFocusChanged(in);
        if (term != null) {
            byte[] b = term.focus(in);
            if (b != null) owner.send(b);
        }
        invalidate();
    }

    @Override
    public void onInitializeAccessibilityNodeInfo(AccessibilityNodeInfo info) {
        super.onInitializeAccessibilityNodeInfo(info);
        info.setClassName("android.widget.EditText");
        if (term != null) info.setText(term.screenText());
    }
}
