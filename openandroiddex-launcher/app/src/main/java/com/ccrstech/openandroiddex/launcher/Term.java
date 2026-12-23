package com.ccrstech.openandroiddex.launcher;

import java.io.ByteArrayOutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/**
 * A terminal's memory: what the program on it has printed, as rows of cells,
 * and what it has asked the terminal to be. Bytes go in with {@link #feed};
 * {@link TermView} draws what they made, and {@link LinuxHeadless} holds one per
 * terminal for as long as the shell on it lives, on screen or not.
 *
 * <p>It is the terminal programs know as {@code xterm-256color}: colours, the
 * second screen editors and pagers use, scroll regions, line drawing, wide and
 * combining characters, the mouse, bracketed paste, and answers to the
 * questions programs ask (BusyBox's shell asks where the cursor is before every
 * prompt). What it does not know, it skips whole, so an unknown request never
 * ends up as text.
 *
 * <p>No Android classes, so all of it is tested on a plain JVM. Every method
 * takes the object's lock: a thread reads the program's output into it while
 * the screen is drawn from it.
 */
final class Term {

    /** What a program asks of whoever owns the terminal. Called under the terminal's lock. */
    interface Host {
        /** An answer for the program, to be written to it. */
        void reply(byte[] data);

        void title(String title);

        void bell();

        /** The program put this on the clipboard (OSC 52). */
        void clipboard(String text);

        /** linux-run.sh's own mark: the shell this terminal was opened for has ended. */
        void shellEnded(int status);
    }

    // ── a cell ──

    /** In place of a character: the right half of the one before it, two cells wide. */
    static final int TAIL = -1;

    static final int BOLD = 1;
    static final int DIM = 1 << 1;
    static final int ITALIC = 1 << 2;
    static final int UNDERLINE = 1 << 3;
    static final int BLINK = 1 << 4;
    static final int INVERSE = 1 << 5;
    static final int HIDDEN = 1 << 6;
    static final int STRIKE = 1 << 7;

    /**
     * A cell's look in one long: 25 bits of text colour, 25 of background, then
     * the flags above. A colour is 0 for the terminal's own, 1 to 256 for the
     * palette's 0 to 255, or {@link #RGB} with 24 bits of red, green and blue.
     */
    static final int RGB = 1 << 24;
    private static final int BG_SHIFT = 25;
    private static final int FLAG_SHIFT = 50;
    private static final long COLOR = (1L << 25) - 1;
    private static final long BG_MASK = COLOR << BG_SHIFT;

    static int fg(long style) {
        return (int) (style & COLOR);
    }

    static int bg(long style) {
        return (int) (style >>> BG_SHIFT & COLOR);
    }

    static int flags(long style) {
        return (int) (style >>> FLAG_SHIFT);
    }

    /** One row. In the scrollback it is only as long as what is on it. */
    static final class Line {
        /** Characters, 0 where nothing has been printed. */
        int[] cp;
        /** Their looks; null when every one is plain. */
        long[] st;
        /** Combining marks, by cell; null when the row has none. */
        String[] marks;
        /** The text goes on in the next row: it wrapped, no newline was printed. */
        boolean wraps;

        Line(int cols) {
            cp = new int[cols];
            st = new long[cols];
        }

        int cell(int i) {
            return i < cp.length ? cp[i] : 0;
        }

        long style(int i) {
            return st != null && i < st.length ? st[i] : 0;
        }

        String mark(int i) {
            return marks != null && i < marks.length ? marks[i] : null;
        }

        /** Cells up to the last one that shows anything. */
        int used() {
            int n = cp.length;
            while (n > 0 && cp[n - 1] == 0 && (st == null || st[n - 1] == 0)) n--;
            return n;
        }

        private void set(int i, int c, long style) {
            cp[i] = c;
            st[i] = style;
            if (marks != null) marks[i] = null;
        }

        private void clear(int from, int to, long style) {
            Arrays.fill(cp, from, to, 0);
            Arrays.fill(st, from, to, style);
            if (marks != null) Arrays.fill(marks, from, to, null);
        }

        /** As it is kept in the scrollback: no longer than its text, and no looks where all are plain. */
        private Line kept() {
            int n = used();
            Line k = new Line(0);
            k.cp = Arrays.copyOf(cp, n);
            k.st = null;
            for (int i = 0; i < n; i++) {
                if (st != null && st[i] != 0) {
                    k.st = Arrays.copyOf(st, n);
                    break;
                }
            }
            if (marks != null) k.marks = Arrays.copyOf(marks, n);
            k.wraps = wraps;
            return k;
        }
    }

    // ── the state ──

    /** Rows of scrollback. Kept short to their text, they come to 1 to 2 MB when full. */
    static final int HISTORY = 5000;

    private final Host host;
    private int rows;
    private int cols;
    /** The screen a shell prints on, the one a full-screen program borrows, and the one shown. */
    private Line[] main;
    private Line[] alt;
    private Line[] lines;

    private int x;
    private int y;
    /**
     * The last cell of the row has just been printed on. The cursor stays on
     * it, and the next character is what moves to the next row (or, with
     * wrapping switched off, takes that cell's place): a program that fills the
     * last column and then prints a newline gets one row, not two.
     */
    private boolean wrapNext;
    private long style;
    /** The scroll region, both ends inside it. */
    private int top;
    private int bottom;
    private boolean[] tabs;
    /** The last character printed, for "repeat it" (REP). */
    private int last;

    private boolean autowrap;
    private boolean origin;
    private boolean insert;
    private boolean newlineMode;
    private boolean cursorShown;
    private boolean appCursor;
    private boolean reversed;
    private boolean bracketed;
    private boolean focusEvents;
    private boolean altScroll;
    private boolean holding;
    /** 0, or the mode that asked for the mouse: 9, 1000, 1002 or 1003. */
    private int mouse;
    /** How its reports are written: 0, 1005, 1006 or 1015. */
    private int mouseForm;
    /** DECSCUSR: 0 to 6. */
    private int cursorShape;
    /** G0 to G3: which are the line-drawing set, and which one is in use. */
    private final boolean[] graphics = new boolean[4];
    private int shift;

    /** The cursor as ESC 7 (or a switch of screen) put it away, one per screen. */
    private static final class Saved {
        int x;
        int y;
        long style;
        boolean origin;
        boolean wrapNext;
        final boolean[] graphics = new boolean[4];
        int shift;
    }

    private Saved savedMain = new Saved();
    private Saved savedAlt = new Saved();

    private final Line[] history = new Line[HISTORY];
    private int historyStart;
    private int historySize;
    /** Rows that have left the scrollback for good: row numbers count from the very first. */
    private long gone;

    /** Goes up with every change: what is drawn is old while this has moved on. */
    private long changes;

    Term(int rows, int cols, Host host) {
        this.host = host;
        this.rows = Math.max(1, rows);
        this.cols = Math.max(2, cols);
        main = blankScreen(this.rows, this.cols);
        alt = blankScreen(this.rows, this.cols);
        lines = main;
        reset(false);
    }

    private static Line[] blankScreen(int rows, int cols) {
        Line[] l = new Line[rows];
        for (int i = 0; i < rows; i++) l[i] = new Line(cols);
        return l;
    }

    /** ESC c, and how a terminal starts. */
    private void reset(boolean wipe) {
        lines = main;
        if (wipe) {
            for (Line l : main) wipe(l, 0);
            for (Line l : alt) wipe(l, 0);
        }
        x = 0;
        y = 0;
        top = 0;
        bottom = rows - 1;
        defaultTabs();
        softReset();
        newlineMode = false;
        reversed = false;
        bracketed = false;
        focusEvents = false;
        altScroll = true;
        holding = false;
        mouse = 0;
        mouseForm = 0;
        savedMain = new Saved();
        savedAlt = new Saved();
    }

    /** DECSTR: what a program that died in the middle of a full screen leaves behind, undone. */
    private void softReset() {
        style = 0;
        wrapNext = false;
        autowrap = true;
        origin = false;
        insert = false;
        cursorShown = true;
        appCursor = false;
        cursorShape = 0;
        top = 0;
        bottom = rows - 1;
        Arrays.fill(graphics, false);
        shift = 0;
    }

    private void defaultTabs() {
        tabs = new boolean[cols];
        for (int i = 8; i < cols; i += 8) tabs[i] = true;
    }

    // ── what the view reads ──

    synchronized int rows() {
        return rows;
    }

    synchronized int cols() {
        return cols;
    }

    synchronized int cursorX() {
        return x;
    }

    /** The cursor's row on the screen. */
    synchronized int cursorY() {
        return y;
    }

    synchronized boolean cursorShown() {
        return cursorShown;
    }

    /** 0 to 6 as DECSCUSR has them: 0 to 2 a block, 3 and 4 an underline, 5 and 6 a bar. */
    synchronized int cursorShape() {
        return cursorShape;
    }

    synchronized boolean reversed() {
        return reversed;
    }

    /** A full-screen program has the terminal: no scrollback, and scrolling is its own. */
    synchronized boolean fullScreen() {
        return lines == alt;
    }

    synchronized boolean wantsMouse() {
        return mouse != 0;
    }

    /** Scrolling moves the cursor in a full-screen program that has not asked for the mouse. */
    synchronized boolean scrollsWithArrows() {
        return lines == alt && altScroll;
    }

    /** The program is half way through drawing a frame and has said so (mode 2026). */
    synchronized boolean holding() {
        return holding;
    }

    /** The view has waited long enough for that frame: a program may have died in it. */
    synchronized void release() {
        holding = false;
    }

    /**
     * "Reset the terminal", for the user: out of whatever a program that died
     * left it in (its screen, the mouse, line drawing), with the text kept.
     */
    synchronized void reset() {
        boolean was = lines == alt;
        if (was) screen(false, true, false);
        int atX = x;
        int atY = y;
        reset(false);
        x = atX;
        y = atY;
        changes++;
    }

    synchronized long changes() {
        return changes;
    }

    /** The number of the oldest row there is; the screen's own first row is {@link #screenTop}. */
    synchronized long firstRow() {
        return lines == alt ? screenTop() : gone;
    }

    synchronized long screenTop() {
        return gone + historySize;
    }

    /** A row by its number; null for one that is not there. */
    synchronized Line row(long number) {
        long i = number - gone;
        if (i < 0) return null;
        if (i < historySize) return history[(historyStart + (int) i) % HISTORY];
        i -= historySize;
        return i < rows ? lines[(int) i] : null;
    }

    // ── bytes in ──

    private static final int GROUND = 0;
    private static final int ESC = 1;
    /** ESC and an intermediate: the character that follows names a set, or is skipped. */
    private static final int ESC_MORE = 2;
    private static final int CSI = 3;
    /** Inside a string: OSC, DCS, or one nobody reads (SOS, PM, APC). */
    private static final int STRING = 4;
    /** Inside a string, just after an ESC: a backslash ends it. */
    private static final int STRING_ESC = 5;

    private int state = GROUND;
    private int escMore;

    private static final int PARAMS = 32;
    private final int[] param = new int[PARAMS];
    /** The parameter follows a colon: it belongs to the one before it. */
    private final boolean[] colon = new boolean[PARAMS];
    private int params;
    private int prefix;
    private int more;

    private static final int STRING_MAX = 256 * 1024;
    private final ByteArrayOutputStream string = new ByteArrayOutputStream();
    private char stringKind;

    /** Bytes of a UTF-8 character still to come, what there is of it, and the least it may be. */
    private int utfNeed;
    private int utf;
    private int utfLeast;

    synchronized void feed(byte[] b, int off, int len) {
        int end = off + len;
        while (off < end) {
            int c = b[off] & 0xff;
            if (state == GROUND && utfNeed == 0 && c >= 0x20 && c < 0x7f) {
                off = plain(b, off, end);
                continue;
            }
            off++;
            if (state == GROUND && (c >= 0x80 || utfNeed > 0)) {
                if (!utf8(c)) off--; // it ended a broken character and is read again by itself
                continue;
            }
            step(c);
        }
        changes++;
    }

    /** @return false when {@code c} is not part of the character it was read into */
    private boolean utf8(int c) {
        if (utfNeed > 0) {
            if ((c & 0xc0) != 0x80) {
                utfNeed = 0;
                put(0xfffd);
                return false;
            }
            utf = utf << 6 | c & 0x3f;
            if (--utfNeed == 0) {
                boolean bad = utf < utfLeast || utf > 0x10ffff || utf >= 0xd800 && utf < 0xe000;
                if (bad) put(0xfffd);
                else if (utf >= 0xa0) put(utf); // below that are controls nobody uses
            }
        } else if (c >= 0xc2 && c < 0xe0) {
            utf = c & 0x1f;
            utfNeed = 1;
            utfLeast = 0x80;
        } else if (c >= 0xe0 && c < 0xf0) {
            utf = c & 0x0f;
            utfNeed = 2;
            utfLeast = 0x800;
        } else if (c >= 0xf0 && c < 0xf5) {
            utf = c & 0x07;
            utfNeed = 3;
            utfLeast = 0x10000;
        } else {
            put(0xfffd);
        }
        return true;
    }

    private void step(int c) {
        if (state == STRING || state == STRING_ESC) {
            stringStep(c);
            return;
        }
        if (c == 0x1b) {
            state = ESC;
            return;
        }
        if (c < 0x20) { // a control works in the middle of a sequence too
            if (c == 0x18 || c == 0x1a) state = GROUND;
            else control(c);
            return;
        }
        if (c == 0x7f) return;
        switch (state) {
            case ESC:
                escape(c);
                break;
            case ESC_MORE:
                state = GROUND;
                if (c < 0x30) {
                    state = ESC_MORE;
                    escMore = 0; // two intermediates: nothing here has those
                } else if (escMore >= '(' && escMore <= '+') {
                    graphics[escMore - '('] = c == '0';
                } else if (escMore == '#' && c == '8') {
                    alignment();
                }
                break;
            case CSI:
                csiStep(c);
                break;
            default:
                break; // plain text went another way
        }
    }

    private void control(int c) {
        switch (c) {
            case 0x07:
                host.bell();
                break;
            case 0x08:
                wrapNext = false;
                if (x > 0) x--;
                break;
            case 0x09:
                if (!wrapNext) tab(1);
                break;
            case 0x0a:
            case 0x0b:
            case 0x0c:
                lineFeed();
                if (newlineMode) x = 0;
                break;
            case 0x0d:
                x = 0;
                wrapNext = false;
                break;
            case 0x0e:
                shift = 1;
                break;
            case 0x0f:
                shift = 0;
                break;
            default:
                break;
        }
    }

    private void escape(int c) {
        state = GROUND;
        switch (c) {
            case '[':
                state = CSI;
                params = 0;
                Arrays.fill(param, -1);
                Arrays.fill(colon, false);
                prefix = 0;
                more = 0;
                break;
            case ']':
            case 'P':
            case 'X':
            case '^':
            case '_':
                state = STRING;
                stringKind = (char) c;
                string.reset();
                break;
            case '7':
                save(lines == alt ? savedAlt : savedMain);
                break;
            case '8':
                restore(lines == alt ? savedAlt : savedMain);
                break;
            case 'D':
                lineFeed();
                break;
            case 'E':
                x = 0;
                lineFeed();
                break;
            case 'H':
                tabs[x] = true;
                break;
            case 'M':
                wrapNext = false;
                if (y == top) scrollDown(top, 1);
                else if (y > 0) y--;
                break;
            case 'Z':
                reply("\033[?62;22c");
                break;
            case 'c':
                reset(true);
                break;
            case 'n':
                shift = 2;
                break;
            case 'o':
                shift = 3;
                break;
            default:
                if (c < 0x30) {
                    state = ESC_MORE;
                    escMore = c;
                }
                break;
        }
    }

    // ── strings: OSC and DCS ──

    private void stringStep(int c) {
        if (state == STRING_ESC) {
            if (c == '\\') {
                state = GROUND;
                stringDone();
            } else { // an ESC that ends nothing begins the next sequence
                state = ESC;
                step(c);
            }
            return;
        }
        if (c == 0x1b) {
            state = STRING_ESC;
        } else if (c == 0x07 && stringKind == ']') {
            state = GROUND;
            stringDone();
        } else if (c == 0x18 || c == 0x1a) {
            state = GROUND;
        } else if (string.size() < STRING_MAX) {
            string.write(c);
        }
    }

    private void stringDone() {
        String s = new String(string.toByteArray(), StandardCharsets.UTF_8);
        string.reset();
        if (stringKind == ']') {
            osc(s);
        } else if (stringKind == 'P') {
            // Questions about a setting or a capability: "no such thing", so
            // that whoever asked goes on instead of waiting.
            if (s.startsWith("$q")) reply("\033P0$r\033\\");
            else if (s.startsWith("+q")) reply("\033P0+r\033\\");
        }
    }

    private void osc(String s) {
        int semi = s.indexOf(';');
        String what = semi < 0 ? s : s.substring(0, semi);
        String rest = semi < 0 ? "" : s.substring(semi + 1);
        switch (what) {
            case "0":
            case "2":
                host.title(rest);
                break;
            case "4": { // the palette: questions only
                String[] p = rest.split(";", -1);
                for (int i = 0; i + 1 < p.length; i += 2) {
                    int n = number(p[i]);
                    if ("?".equals(p[i + 1]) && n >= 0 && n < 256) {
                        reply("\033]4;" + n + ";" + rgb(palette(n)) + "\033\\");
                    }
                }
                break;
            }
            case "10":
                if ("?".equals(rest)) reply("\033]10;" + rgb(FOREGROUND) + "\033\\");
                break;
            case "11": // what an editor asks to tell a dark terminal from a light one
                if ("?".equals(rest)) reply("\033]11;" + rgb(BACKGROUND) + "\033\\");
                break;
            case "12":
                if ("?".equals(rest)) reply("\033]12;" + rgb(FOREGROUND) + "\033\\");
                break;
            case "52": {
                // The clipboard, one way: a program may fill it, and is not
                // told what is on it.
                int at = rest.indexOf(';');
                String data = at < 0 ? "" : rest.substring(at + 1);
                if (data.isEmpty() || data.equals("?")) break;
                try {
                    host.clipboard(new String(java.util.Base64.getMimeDecoder().decode(data),
                            StandardCharsets.UTF_8));
                } catch (IllegalArgumentException ignored) {
                    // not base64: nothing to put there
                }
                break;
            }
            case "oadx":
                if (rest.startsWith("exit;")) host.shellEnded(Math.max(0, number(rest.substring(5))));
                break;
            default:
                break; // links, prompts marked for a shell integration, icon names
        }
    }

    private static int number(String s) {
        int n = 0;
        if (s.isEmpty() || s.length() > 6) return -1;
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            if (c < '0' || c > '9') return -1;
            n = n * 10 + c - '0';
        }
        return n;
    }

    /** As X11 writes a colour: each byte twice over. */
    private static String rgb(int c) {
        return String.format(java.util.Locale.ROOT, "rgb:%02x%02x/%02x%02x/%02x%02x",
                c >> 16 & 255, c >> 16 & 255, c >> 8 & 255, c >> 8 & 255, c & 255, c & 255);
    }

    private void reply(String s) {
        host.reply(s.getBytes(StandardCharsets.UTF_8));
    }

    // ── CSI ──

    private void csiStep(int c) {
        if (c >= '0' && c <= '9') {
            if (params == 0) params = 1;
            if (params <= PARAMS) {
                int v = Math.max(0, param[params - 1]);
                param[params - 1] = Math.min(99999, v * 10 + c - '0');
            }
        } else if (c == ';' || c == ':') {
            if (params == 0) params = 1;
            params++;
            if (params <= PARAMS) colon[params - 1] = c == ':';
        } else if (c >= 0x3c && c <= 0x3f) {
            prefix = c;
        } else if (c < 0x30) {
            more = more == 0 ? c : 0xff; // two intermediates: nothing here has those
        } else {
            state = GROUND;
            params = Math.min(params, PARAMS);
            csi(c);
        }
    }

    /** Parameter {@code i}, or {@code or} when it was left out. */
    private int p(int i, int or) {
        return i < params && param[i] >= 0 ? param[i] : or;
    }

    /** A count: left out or 0 is 1. */
    private int n(int i) {
        return Math.max(1, p(i, 1));
    }

    private void csi(int c) {
        if (more != 0) {
            if (more == ' ' && c == 'q' && prefix == 0) {
                int s = p(0, 0);
                cursorShape = s <= 6 ? s : 0;
            } else if (more == '!' && c == 'p') {
                softReset();
            } else if (more == '$' && c == 'p') {
                int m = p(0, 0);
                reply("\033[" + (prefix == '?' ? "?" : "") + m + ";"
                        + (prefix == '?' ? privateMode(m) : m == 4 ? insert ? 1 : 2 : 0) + "$y");
            }
            return;
        }
        if (prefix == '?') {
            switch (c) {
                case 'h':
                case 'l':
                    for (int i = 0; i < params; i++) setPrivateMode(p(i, 0), c == 'h');
                    break;
                case 'J':
                    eraseScreen(p(0, 0));
                    break;
                case 'K':
                    eraseLine(p(0, 0));
                    break;
                case 'n':
                    if (p(0, 0) == 6) reply("\033[?" + reportRow() + ";" + (x + 1) + "R");
                    break;
                default:
                    break; // keyboard protocols this one does not have, printing
            }
            return;
        }
        if (prefix == '>') {
            if (c == 'c') reply("\033[>0;10;0c");
            return;
        }
        if (prefix != 0) return;
        switch (c) {
            case 'A':
                up(n(0));
                break;
            case 'B':
                down(n(0));
                break;
            case 'e':
                move(x, y + n(0));
                break;
            case 'C':
            case 'a':
                move(x + n(0), y);
                break;
            case 'D':
                move(x - n(0), y);
                break;
            case 'E':
                down(n(0));
                x = 0;
                break;
            case 'F':
                up(n(0));
                x = 0;
                break;
            case 'G':
            case '`':
                move(n(0) - 1, y);
                break;
            case 'H':
            case 'f':
                goTo(n(0) - 1, n(1) - 1);
                break;
            case 'I':
                wrapNext = false;
                tab(n(0));
                break;
            case 'Z':
                wrapNext = false;
                for (int i = n(0); i > 0 && x > 0; i--) {
                    do x--; while (x > 0 && !tabs[x]);
                }
                break;
            case 'J':
                eraseScreen(p(0, 0));
                break;
            case 'K':
                eraseLine(p(0, 0));
                break;
            case 'L':
                if (y >= top && y <= bottom) {
                    scrollDown(y, n(0));
                    x = 0;
                    wrapNext = false;
                }
                break;
            case 'M':
                if (y >= top && y <= bottom) {
                    scrollUp(y, n(0), false);
                    x = 0;
                    wrapNext = false;
                }
                break;
            case 'P':
                deleteCells(n(0));
                break;
            case '@':
                insertCells(n(0));
                break;
            case 'X':
                erase(y, x, Math.min(cols, x + n(0)));
                wrapNext = false;
                break;
            case 'S':
                scrollUp(top, n(0), true);
                break;
            case 'T':
                if (params <= 1) scrollDown(top, n(0)); // more is a mouse mode nobody uses
                break;
            case 'b':
                if (last != 0) for (int i = Math.min(n(0), rows * cols); i > 0; i--) put(last);
                break;
            case 'c':
                reply("\033[?62;22c"); // a VT220 with colours
                break;
            case 'd':
                goTo(n(0) - 1, x);
                break;
            case 'g':
                if (p(0, 0) == 0) tabs[x] = false;
                else if (p(0, 0) == 3) Arrays.fill(tabs, false);
                break;
            case 'h':
            case 'l':
                for (int i = 0; i < params; i++) {
                    if (p(i, 0) == 4) insert = c == 'h';
                    else if (p(i, 0) == 20) newlineMode = c == 'h';
                }
                break;
            case 'm':
                looks();
                break;
            case 'n':
                if (p(0, 0) == 5) reply("\033[0n");
                else if (p(0, 0) == 6) reply("\033[" + reportRow() + ";" + (x + 1) + "R");
                break;
            case 'r': {
                int t = n(0) - 1;
                int b = Math.min(rows, params > 1 && param[1] > 0 ? param[1] : rows) - 1;
                if (t < b) {
                    top = t;
                    bottom = b;
                    goTo(0, 0);
                }
                break;
            }
            case 's':
                save(lines == alt ? savedAlt : savedMain);
                break;
            case 'u':
                restore(lines == alt ? savedAlt : savedMain);
                break;
            case 't':
                if (p(0, 0) == 18) reply("\033[8;" + rows + ";" + cols + "t");
                break;
            default:
                break;
        }
    }

    private int reportRow() {
        return (origin ? y - top : y) + 1;
    }

    private void setPrivateMode(int mode, boolean on) {
        switch (mode) {
            case 1:
                appCursor = on;
                break;
            case 5:
                reversed = on;
                break;
            case 6:
                origin = on;
                goTo(0, 0);
                break;
            case 7:
                autowrap = on;
                break;
            case 25:
                cursorShown = on;
                break;
            case 9:
            case 1000:
            case 1002:
            case 1003:
                mouse = on ? mode : 0;
                break;
            case 1004:
                focusEvents = on;
                break;
            case 1005:
            case 1006:
            case 1015:
                mouseForm = on ? mode : 0;
                break;
            case 1007:
                altScroll = on;
                break;
            case 47:
            case 1047:
                screen(on, false, mode == 1047);
                break;
            case 1048:
                if (on) save(lines == alt ? savedAlt : savedMain);
                else restore(lines == alt ? savedAlt : savedMain);
                break;
            case 1049:
                screen(on, true, true);
                break;
            case 2004:
                bracketed = on;
                break;
            case 2026:
                holding = on;
                break;
            default:
                break;
        }
    }

    /** What DECRQM asks: 1 on, 2 off, 0 a mode this terminal does not have. */
    private int privateMode(int mode) {
        boolean on;
        switch (mode) {
            case 1: on = appCursor; break;
            case 5: on = reversed; break;
            case 6: on = origin; break;
            case 7: on = autowrap; break;
            case 25: on = cursorShown; break;
            case 9:
            case 1000:
            case 1002:
            case 1003: on = mouse == mode; break;
            case 1004: on = focusEvents; break;
            case 1005:
            case 1006:
            case 1015: on = mouseForm == mode; break;
            case 1007: on = altScroll; break;
            case 47:
            case 1047:
            case 1049: on = lines == alt; break;
            case 2004: on = bracketed; break;
            case 2026: on = holding; break;
            default: return 0;
        }
        return on ? 1 : 2;
    }

    /** To the second screen and back. */
    private void screen(boolean toAlt, boolean cursor, boolean clear) {
        if (toAlt) {
            if (cursor && lines == main) save(savedMain);
            lines = alt;
            if (clear && cursor) for (Line l : alt) wipe(l, style & BG_MASK);
        } else {
            if (clear && !cursor && lines == alt) for (Line l : alt) wipe(l, 0);
            boolean was = lines == alt;
            lines = main;
            if (cursor && was) restore(savedMain);
        }
        wrapNext = false;
    }

    private void save(Saved s) {
        s.x = x;
        s.y = y;
        s.style = style;
        s.origin = origin;
        s.wrapNext = wrapNext;
        System.arraycopy(graphics, 0, s.graphics, 0, 4);
        s.shift = shift;
    }

    private void restore(Saved s) {
        x = Math.min(s.x, cols - 1);
        y = Math.min(s.y, rows - 1);
        style = s.style;
        origin = s.origin;
        wrapNext = s.wrapNext;
        System.arraycopy(s.graphics, 0, graphics, 0, 4);
        shift = s.shift;
    }

    /** SGR. */
    private void looks() {
        if (params == 0) {
            style = 0;
            return;
        }
        for (int i = 0; i < params; i++) {
            int v = p(i, 0);
            // Values after a colon belong to this one, whether it uses them or not.
            int next = i + 1;
            while (next < params && colon[next]) next++;
            if (v == 38 || v == 48 || v == 58) {
                i = color(i, next, v) - 1;
                continue;
            }
            if (v == 4) {
                flag(UNDERLINE, !(next > i + 1 && p(i + 1, 1) == 0)); // 4:0 is none; every kind of line is a line
            } else if (v == 0) {
                style = 0;
            } else if (v == 1) {
                flag(BOLD, true);
            } else if (v == 2) {
                flag(DIM, true);
            } else if (v == 3) {
                flag(ITALIC, true);
            } else if (v == 5 || v == 6) {
                flag(BLINK, true);
            } else if (v == 7) {
                flag(INVERSE, true);
            } else if (v == 8) {
                flag(HIDDEN, true);
            } else if (v == 9) {
                flag(STRIKE, true);
            } else if (v == 21) {
                flag(UNDERLINE, true);
            } else if (v == 22) {
                flag(BOLD, false);
                flag(DIM, false);
            } else if (v >= 23 && v <= 29) {
                int[] off = {ITALIC, UNDERLINE, BLINK, 0, INVERSE, HIDDEN, STRIKE};
                flag(off[v - 23], false);
            } else if (v >= 30 && v <= 37) {
                foreground(v - 30 + 1);
            } else if (v == 39) {
                foreground(0);
            } else if (v >= 40 && v <= 47) {
                background(v - 40 + 1);
            } else if (v == 49) {
                background(0);
            } else if (v >= 90 && v <= 97) {
                foreground(v - 90 + 9);
            } else if (v >= 100 && v <= 107) {
                background(v - 100 + 9);
            }
            i = next - 1;
        }
    }

    /** 38, 48 and 58, in both ways of writing them. Returns the parameter after it. */
    private int color(int i, int next, int what) {
        int kind;
        int at;
        int end;
        if (next > i + 1) { // 38:5:n, 38:2:r:g:b, and 38:2:<space>:r:g:b
            kind = p(i + 1, 0);
            at = i + 2;
            end = next;
            if (kind == 2 && next - at >= 4) at++;
        } else { // 38;5;n and 38;2;r;g;b
            kind = p(i + 1, 0);
            at = i + 2;
            end = Math.min(params, at + (kind == 2 ? 3 : kind == 5 ? 1 : 0));
            if (i + 1 >= params) return i + 1;
            next = Math.max(end, i + 2);
        }
        int c = -1;
        if (kind == 5 && at < end) {
            int v = p(at, 0);
            if (v < 256) c = v + 1;
        } else if (kind == 2 && at + 2 < end) {
            c = RGB | (p(at, 0) & 255) << 16 | (p(at + 1, 0) & 255) << 8 | p(at + 2, 0) & 255;
        }
        if (c >= 0) {
            if (what == 38) foreground(c);
            else if (what == 48) background(c);
        }
        return next;
    }

    private void flag(int f, boolean on) {
        long bit = (long) f << FLAG_SHIFT;
        style = on ? style | bit : style & ~bit;
    }

    private void foreground(int c) {
        style = style & ~COLOR | c;
    }

    private void background(int c) {
        style = style & ~BG_MASK | (long) c << BG_SHIFT;
    }

    // ── moving ──

    private void move(int nx, int ny) {
        x = Math.max(0, Math.min(cols - 1, nx));
        y = Math.max(0, Math.min(rows - 1, ny));
        wrapNext = false;
    }

    /** To a row and column as a program counts them, which origin mode counts from the region. */
    private void goTo(int row, int col) {
        if (origin) move(col, Math.min(bottom, top + row));
        else move(col, row);
    }

    /** Up, stopping at the region's edge when it starts inside of it. */
    private void up(int n) {
        move(x, Math.max(y >= top ? top : 0, y - n));
    }

    private void down(int n) {
        move(x, Math.min(y <= bottom ? bottom : rows - 1, y + n));
    }

    private void tab(int n) {
        while (n-- > 0 && x < cols - 1) {
            do x++; while (x < cols - 1 && !tabs[x]);
        }
    }

    private void lineFeed() {
        wrapNext = false;
        if (y == bottom) scrollUp(top, 1, true);
        else if (y < rows - 1) y++;
    }

    /**
     * Rows {@code from} to the region's end move up by {@code n}. The ones that
     * leave the top of the screen go to the scrollback, unless rows were
     * deleted ({@code keep} false) or a full-screen program has the screen.
     */
    private void scrollUp(int from, int n, boolean keep) {
        n = Math.min(n, bottom - from + 1);
        long blank = style & BG_MASK;
        if (from > 0) lines[from - 1].wraps = false; // what it went on in has moved
        for (int i = 0; i < n; i++) {
            Line out = lines[from];
            if (keep && from == 0 && lines == main) remember(out.kept());
            System.arraycopy(lines, from + 1, lines, from, bottom - from);
            wipe(out, blank);
            lines[bottom] = out;
        }
    }

    private void scrollDown(int from, int n) {
        n = Math.min(n, bottom - from + 1);
        long blank = style & BG_MASK;
        if (from > 0) lines[from - 1].wraps = false;
        for (int i = 0; i < n; i++) {
            Line out = lines[bottom];
            System.arraycopy(lines, from, lines, from + 1, bottom - from);
            wipe(out, blank);
            lines[from] = out;
        }
        lines[bottom].wraps = false; // the row it went on in has gone
    }

    private void remember(Line l) {
        if (historySize == HISTORY) {
            history[historyStart] = l;
            historyStart = (historyStart + 1) % HISTORY;
            gone++;
        } else {
            history[(historyStart + historySize) % HISTORY] = l;
            historySize++;
        }
    }

    // ── printing ──

    /** A run of plain ASCII, which is nearly everything there is: straight into the row. */
    private int plain(byte[] b, int off, int end) {
        if (insert || graphics[shift]) {
            put(b[off]);
            return off + 1;
        }
        while (true) {
            if (wrapNext && autowrap) wrap();
            wrapNext = false;
            Line l = lines[y];
            int[] cp = l.cp;
            long[] st = l.st;
            boolean marks = l.marks != null;
            int at = x;
            cutBefore(l, at);
            while (at < cols && off < end) {
                int c = b[off];
                if (c < 0x20 || c == 0x7f) break; // bytes from 0x80 are negative here
                cp[at] = c;
                st[at] = style;
                if (marks) l.marks[at] = null;
                at++;
                off++;
            }
            last = cp[at - 1];
            if (at < cols) {
                cutAfter(l, at);
                x = at;
                return off;
            }
            x = cols - 1;
            wrapNext = true;
            l.wraps = false; // until the next character says so
            if (off >= end || b[off] < 0x20 || b[off] == 0x7f) return off;
            // Without autowrap the rest of the run goes on the last cell, one
            // over the other.
        }
    }

    private void put(int c) {
        if (c < 0x7f && graphics[shift] && c >= 0x5f) c = GRAPHICS.charAt(c - 0x5f);
        int w = c < 0x300 ? 1 : width(c);
        if (w == 0) {
            mark(c);
            return;
        }
        if (wrapNext && autowrap) wrap();
        if (w > cols - x) { // a wide one with one cell left
            if (!autowrap) return;
            erase(y, x, cols);
            wrap();
        }
        wrapNext = false;
        Line l = lines[y];
        if (insert) insertCells(w);
        cutBefore(l, x);
        l.set(x, c, style);
        if (w == 2) l.set(x + 1, TAIL, style);
        cutAfter(l, x + w);
        last = c;
        x += w;
        if (x >= cols) {
            x = cols - 1;
            wrapNext = true;
            l.wraps = false;
        }
    }

    /** On to the next row, with the text going on in it. */
    private void wrap() {
        wrapNext = false;
        lines[y].wraps = true;
        x = 0;
        int was = y;
        Line full = lines[y];
        lineFeed();
        // At the foot of a screen that does not scroll it stays on its row, and
        // that row then does not go on anywhere.
        if (y == was && lines[y] == full) full.wraps = false;
    }

    /** A combining mark joins the character before the cursor. */
    private void mark(int c) {
        Line l = lines[y];
        int at = wrapNext ? x : x - 1;
        if (at < 0) return;
        if (l.cp[at] == TAIL && at > 0) at--;
        if (l.cp[at] == 0) return;
        if (l.marks == null) l.marks = new String[cols];
        String had = l.marks[at];
        String s = new String(Character.toChars(c));
        if (had == null) l.marks[at] = s;
        else if (had.length() < 16) l.marks[at] = had + s;
    }

    /** A write starts at {@code at}: half a wide character is not left standing before it. */
    private void cutBefore(Line l, int at) {
        if (at > 0 && l.cp[at] == TAIL) l.set(at - 1, 0, l.st[at - 1]);
    }

    /** A write has ended before {@code at}: nor after it. */
    private void cutAfter(Line l, int at) {
        if (at < cols && l.cp[at] == TAIL) l.set(at, 0, l.st[at]);
    }

    private void insertCells(int n) {
        Line l = lines[y];
        n = Math.min(n, cols - x);
        cutBefore(l, x);
        if (l.cp[x] == TAIL) l.set(x, 0, l.st[x]);
        shiftCells(l, x, x + n, cols - x - n);
        l.clear(x, x + n, style & BG_MASK);
        // A wide character pushed half over the edge.
        if (l.cp[cols - 1] != TAIL && l.cp[cols - 1] != 0 && width(l.cp[cols - 1]) == 2) {
            l.set(cols - 1, 0, l.st[cols - 1]);
        }
        l.wraps = false;
        wrapNext = false;
    }

    private void deleteCells(int n) {
        Line l = lines[y];
        n = Math.min(n, cols - x);
        cutBefore(l, x);
        cutAfter(l, x + n);
        shiftCells(l, x + n, x, cols - x - n);
        l.clear(cols - n, cols, style & BG_MASK);
        l.wraps = false;
        wrapNext = false;
    }

    private static void shiftCells(Line l, int from, int to, int n) {
        System.arraycopy(l.cp, from, l.cp, to, n);
        System.arraycopy(l.st, from, l.st, to, n);
        if (l.marks != null) System.arraycopy(l.marks, from, l.marks, to, n);
    }

    private static void wipe(Line l, long blank) {
        l.clear(0, l.cp.length, blank);
        l.marks = null;
        l.wraps = false;
    }

    /** Cells {@code from} up to {@code to} of a row, blank in the current background. */
    private void erase(int row, int from, int to) {
        if (from >= to) return;
        Line l = lines[row];
        cutBefore(l, from);
        cutAfter(l, to);
        l.clear(from, to, style & BG_MASK);
        if (to == cols) l.wraps = false;
    }

    /**
     * With a full row just printed the cursor counts as past its end, so
     * "erase the rest of the line" erases nothing: grep ends every match it
     * colours with one, and would lose a letter in the last column.
     */
    private void eraseLine(int what) {
        if (what == 0) erase(y, wrapNext ? cols : x, cols);
        else if (what == 1) erase(y, 0, x + 1);
        else if (what == 2) erase(y, 0, cols);
    }

    private void eraseScreen(int what) {
        long blank = style & BG_MASK;
        if (what == 0) {
            erase(y, wrapNext ? cols : x, cols);
            for (int i = y + 1; i < rows; i++) wipe(lines[i], blank);
        } else if (what == 1) {
            for (int i = 0; i < y; i++) wipe(lines[i], blank);
            erase(y, 0, x + 1);
        } else if (what == 2) {
            for (Line l : lines) wipe(l, blank);
        } else if (what == 3) { // the scrollback, which `clear` empties too
            Arrays.fill(history, null);
            gone += historySize;
            historyStart = 0;
            historySize = 0;
        }
    }

    /** DECALN: a screen of E's, for lining up a picture tube. Test programs still ask for it. */
    private void alignment() {
        for (Line l : lines) {
            wipe(l, 0);
            Arrays.fill(l.cp, 'E');
        }
        top = 0;
        bottom = rows - 1;
        move(0, 0);
    }

    // ── another size ──

    /**
     * The window has another size. What was printed is laid out again for it:
     * a line that had wrapped is one line again and wraps where the new width
     * says, the scrollback included, and the cursor stays on the character it
     * was on. A full-screen program's screen is only cut or widened: the
     * program is told of the size and draws it anew.
     */
    synchronized void resize(int newRows, int newCols) {
        newRows = Math.max(1, newRows);
        newCols = Math.max(2, newCols);
        if (newRows == rows && newCols == cols) return;
        boolean onAlt = lines == alt;
        relay(newRows, newCols, onAlt);

        Line[] a = new Line[newRows];
        // Rows go from the top, so that the ones around the cursor stay.
        int cut = onAlt ? Math.max(0, y - newRows + 1) : 0;
        for (int i = 0; i < newRows; i++) {
            a[i] = new Line(newCols);
            if (i + cut < rows) {
                Line from = alt[i + cut];
                int n = Math.min(cols, newCols);
                System.arraycopy(from.cp, 0, a[i].cp, 0, n);
                System.arraycopy(from.st, 0, a[i].st, 0, n);
                if (n < cols && from.cp[n] == TAIL) a[i].cp[n - 1] = 0;
            }
        }
        if (onAlt) {
            y = Math.min(newRows - 1, y - cut);
            x = Math.min(newCols - 1, x);
        }
        savedAlt.x = Math.min(newCols - 1, savedAlt.x);
        savedAlt.y = Math.min(newRows - 1, savedAlt.y);
        alt = a;
        lines = onAlt ? alt : main;
        rows = newRows;
        cols = newCols;
        top = 0;
        bottom = rows - 1;
        defaultTabs();
        changes++;
    }

    /** The shell's screen and the scrollback behind it, laid out for another width and height. */
    private void relay(int newRows, int newCols, boolean onAlt) {
        // The cursor that belongs here is the one put away while a
        // full-screen program has the terminal.
        int cx = onAlt ? savedMain.x : x;
        int cy = Math.min(rows - 1, onAlt ? savedMain.y : y);
        boolean past = onAlt ? savedMain.wrapNext : wrapNext;

        int end = rows; // the empty rows under everything are not text
        while (end > cy + 1 && main[end - 1].used() == 0) end--;
        boolean room = end < rows;
        List<Line> from = new ArrayList<>(historySize + end);
        for (int i = 0; i < historySize; i++) from.add(history[(historyStart + i) % HISTORY]);
        from.addAll(Arrays.asList(main).subList(0, end));
        int cursorLine = historySize + cy;

        List<Line> to = new ArrayList<>(from.size() + 16);
        int newX = 0;
        int newY = 0;
        int screenFrom = 0; // where the screen's first row has gone
        for (int i = 0; i < from.size(); ) {
            // One line as it was printed, however many rows it takes.
            int first = i;
            int width = 0;
            int cursorAt = -1;
            while (true) {
                Line l = from.get(i);
                if (i == cursorLine) cursorAt = width + cx + (past ? 1 : 0);
                boolean on = l.wraps && i + 1 < from.size();
                width += on ? joined(l, from.get(i + 1)) : l.used();
                i++;
                if (!on) break;
            }
            Line out = new Line(newCols);
            int col = 0;
            int at = 0; // cells of the line laid out so far
            boolean placed = cursorAt < 0;
            for (int j = first; j < i; j++) {
                Line l = from.get(j);
                if (j == historySize) screenFrom = to.size();
                int n = j + 1 < i ? joined(l, from.get(j + 1)) : l.used();
                for (int k = 0; k < n; k++) {
                    int c = l.cp[k];
                    if (c == TAIL) { // put there with its left half
                        at++;
                        continue;
                    }
                    int w = k + 1 < n && l.cp[k + 1] == TAIL ? 2 : 1;
                    if (col + w > newCols) {
                        out.wraps = true;
                        to.add(out);
                        out = new Line(newCols);
                        col = 0;
                    }
                    if (!placed && cursorAt <= at + w - 1) {
                        newX = Math.min(newCols - 1, col + cursorAt - at);
                        newY = to.size();
                        placed = true;
                    }
                    out.cp[col] = c;
                    out.st[col] = l.style(k);
                    String m = l.mark(k);
                    if (m != null) {
                        if (out.marks == null) out.marks = new String[newCols];
                        out.marks[col] = m;
                    }
                    if (w == 2) {
                        out.cp[col + 1] = TAIL;
                        out.st[col + 1] = out.st[col];
                    }
                    col += w;
                    at++;
                }
            }
            if (!placed) { // past the end of the text, which is where a prompt's cursor is
                int right = col + cursorAt - at;
                if (right >= newCols && col == newCols) {
                    // Straight after a full row: the next row is where typing goes on.
                    out.wraps = true;
                    to.add(out);
                    out = new Line(newCols);
                    right = cursorAt - at;
                }
                newX = Math.min(newCols - 1, right);
                newY = to.size();
            }
            to.add(out);
        }

        // The text's end at the foot of the screen, with older rows coming back
        // from the scrollback above it: but not onto a screen that had room
        // left, or hiding the keyboard after `clear` would bring back what it
        // had cleared.
        int topRow = Math.max(0, to.size() - newRows);
        if (room) topRow = Math.max(topRow, screenFrom);
        topRow = Math.min(topRow, newY);
        Arrays.fill(history, null);
        historyStart = 0;
        gone += historySize; // every row has a new number, so nothing points at an old one
        historySize = 0;
        for (int i = Math.max(0, topRow - HISTORY); i < topRow; i++) remember(to.get(i).kept());
        main = new Line[newRows];
        for (int i = 0; i < newRows; i++) {
            main[i] = topRow + i < to.size() ? to.get(topRow + i) : new Line(newCols);
        }
        if (onAlt) {
            savedMain.x = newX;
            savedMain.y = newY - topRow;
            savedMain.wrapNext = false;
        } else {
            x = newX;
            y = newY - topRow;
            wrapNext = false;
            savedMain.x = Math.min(newCols - 1, savedMain.x);
            savedMain.y = Math.min(newRows - 1, savedMain.y);
        }
    }

    /**
     * Cells of a row whose text goes on in {@code next}: all of them, but for
     * the last when it was only left empty because a wide character needed two.
     */
    private int joined(Line l, Line next) {
        if (l.cell(cols - 1) == 0 && next.cell(1) == TAIL) return Math.min(l.cp.length, cols - 1);
        return Math.min(l.cp.length, cols);
    }

    // ── what goes to the program ──

    static final int UP = 0;
    static final int DOWN = 1;
    static final int RIGHT = 2;
    static final int LEFT = 3;
    static final int HOME = 4;
    static final int END = 5;
    static final int INSERT = 6;
    static final int DELETE = 7;
    static final int PAGE_UP = 8;
    static final int PAGE_DOWN = 9;
    static final int ENTER = 10;
    static final int TAB = 11;
    static final int ESCAPE = 12;
    static final int BACKSPACE = 13;
    /** F1; F2 to F12 follow it. */
    static final int F1 = 20;

    /** What a key sends, as xterm writes it. */
    synchronized byte[] key(int key, boolean shift, boolean alt, boolean ctrl) {
        int mods = 1 + (shift ? 1 : 0) + (alt ? 2 : 0) + (ctrl ? 4 : 0);
        String s;
        switch (key) {
            case UP: s = letter('A', mods); break;
            case DOWN: s = letter('B', mods); break;
            case RIGHT: s = letter('C', mods); break;
            case LEFT: s = letter('D', mods); break;
            case HOME: s = letter('H', mods); break;
            case END: s = letter('F', mods); break;
            case INSERT: s = tilde(2, mods); break;
            case DELETE: s = tilde(3, mods); break;
            case PAGE_UP: s = tilde(5, mods); break;
            case PAGE_DOWN: s = tilde(6, mods); break;
            case ENTER: s = alt ? "\033\r" : "\r"; break;
            case TAB: s = shift ? "\033[Z" : alt ? "\033\t" : "\t"; break;
            case ESCAPE: s = alt ? "\033\033" : "\033"; break;
            case BACKSPACE: s = (alt ? "\033" : "") + (ctrl ? "\b" : "\177"); break;
            default: {
                int f = key - F1;
                if (f < 0 || f > 11) return new byte[0];
                if (f < 4) {
                    s = mods == 1 ? "\033O" + (char) ('P' + f) : "\033[1;" + mods + (char) ('P' + f);
                } else {
                    s = tilde(new int[]{15, 17, 18, 19, 20, 21, 23, 24}[f - 4], mods);
                }
                break;
            }
        }
        return s.getBytes(StandardCharsets.US_ASCII);
    }

    private String letter(char c, int mods) {
        if (mods > 1) return "\033[1;" + mods + c;
        return (appCursor ? "\033O" : "\033[") + c;
    }

    private static String tilde(int n, int mods) {
        return "\033[" + n + (mods > 1 ? ";" + mods : "") + "~";
    }

    /** What typing {@code c} with Ctrl held sends, or -1 for a key that has no such thing. */
    static int control(char c) {
        if (c >= 'a' && c <= 'z') return c - 'a' + 1;
        if (c >= '@' && c <= '_') return c - '@';
        switch (c) {
            case ' ':
            case '2': return 0;
            case '3': return 0x1b;
            case '4': return 0x1c;
            case '5': return 0x1d;
            case '6': return 0x1e;
            case '7':
            case '/':
            case '-': return 0x1f;
            case '8':
            case '?': return 0x7f;
            default: return -1;
        }
    }

    /**
     * Pasted text: newlines as Enter, and between the marks a program asked for
     * so that it can tell pasting from typing. Escapes are taken out: with one
     * in it, text from a web page could end the marks early and type a command.
     */
    synchronized byte[] paste(String text) {
        StringBuilder b = new StringBuilder(text.length() + 16);
        for (int i = 0; i < text.length(); i++) {
            char c = text.charAt(i);
            if (c == '\n') {
                if (i == 0 || text.charAt(i - 1) != '\r') b.append('\r');
            } else if (c >= 0x20 && c != 0x7f && !(c >= 0x80 && c < 0xa0) || c == '\t' || c == '\r') {
                b.append(c);
            }
        }
        if (bracketed) b.insert(0, "\033[200~").append("\033[201~");
        return b.toString().getBytes(StandardCharsets.UTF_8);
    }

    /** For a program that asked to be told: the terminal is, or is no longer, the one in use. */
    synchronized byte[] focus(boolean in) {
        return focusEvents ? (in ? "\033[I" : "\033[O").getBytes(StandardCharsets.US_ASCII) : null;
    }

    static final int WHEEL_UP = 64;
    static final int WHEEL_DOWN = 65;

    /**
     * The mouse, or a finger standing in for it, for a program that asked.
     *
     * @param button 0 left, 1 middle, 2 right, 64 and 65 the wheel; 3 with
     *               {@code moved} for a mouse that moves with nothing held
     * @return null when the program does not want this one
     */
    synchronized byte[] mouse(int button, int col, int row, boolean down, boolean moved,
                              boolean shift, boolean alt, boolean ctrl) {
        if (mouse == 0) return null;
        if (moved && (mouse < 1002 || mouse == 1002 && button == 3)) return null;
        if (mouse == 9 && (!down || button > 2)) return null;
        if (!down && button >= WHEEL_UP) return null;
        col = Math.max(0, Math.min(cols - 1, col)) + 1;
        row = Math.max(0, Math.min(rows - 1, row)) + 1;
        int b = button + (moved ? 32 : 0);
        if (mouse != 9) b += (shift ? 4 : 0) + (alt ? 8 : 0) + (ctrl ? 16 : 0);
        if (mouseForm == 1006) {
            return ("\033[<" + b + ";" + col + ";" + row + (down ? "M" : "m")).getBytes(StandardCharsets.US_ASCII);
        }
        if (!down) b = b & ~3 | 3; // the older forms only say that some button went up
        if (mouseForm == 1015) {
            return ("\033[" + (b + 32) + ";" + col + ";" + row + "M").getBytes(StandardCharsets.US_ASCII);
        }
        if (mouseForm == 1005) {
            return ("\033[M" + (char) (b + 32) + (char) (col + 32) + (char) (row + 32))
                    .getBytes(StandardCharsets.UTF_8);
        }
        if (col > 223 || row > 223) return null; // a byte has no room for it
        return new byte[]{0x1b, '[', 'M', (byte) (b + 32), (byte) (col + 32), (byte) (row + 32)};
    }

    // ── text out of it ──

    /** The text from one cell to another, both included: wrapped rows as one line. */
    synchronized String text(long fromRow, int fromCol, long toRow, int toCol) {
        StringBuilder b = new StringBuilder();
        for (long r = Math.max(fromRow, gone); r <= toRow; r++) {
            Line l = row(r);
            if (l == null) break;
            int from = r == fromRow ? fromCol : 0;
            int to = Math.min(l.used(), r == toRow ? toCol + 1 : cols);
            if (from > 0 && l.cell(from) == TAIL) from--;
            int kept = b.length();
            for (int i = from; i < to; i++) {
                int c = l.cell(i);
                if (c == TAIL) continue;
                b.appendCodePoint(c == 0 ? ' ' : c);
                String m = l.mark(i);
                if (m != null) b.append(m);
            }
            if (l.wraps && r < toRow) continue;
            int n = b.length();
            while (n > kept && b.charAt(n - 1) == ' ') n--;
            b.setLength(n);
            if (r < toRow) b.append('\n');
        }
        return b.toString();
    }

    /** The screen as it is now: what a test looks at, and what a screen reader says. */
    synchronized String screenText() {
        String s = text(screenTop(), 0, screenTop() + rows - 1, cols - 1);
        int n = s.length();
        while (n > 0 && s.charAt(n - 1) == '\n') n--;
        return s.substring(0, n);
    }

    /**
     * The word around a cell, for a long press: everything up to a space, so an
     * address or a path is one word, over the end of a row when it wraps.
     *
     * @return the first cell and the last: row, column, row, column. The cell
     *         itself when there is no word there.
     */
    synchronized long[] word(long row, int col) {
        long r0 = row;
        long r1 = row;
        int c0 = col;
        int c1 = col;
        if (!inWord(row, col)) return new long[]{r0, c0, r1, c1};
        while (true) {
            if (c0 > 0) {
                if (!inWord(r0, c0 - 1)) break;
                c0--;
            } else {
                Line before = r0 > firstRow() ? row(r0 - 1) : null;
                if (before == null || !before.wraps || !inWord(r0 - 1, cols - 1)) break;
                r0--;
                c0 = cols - 1;
            }
        }
        while (true) {
            if (c1 < cols - 1) {
                if (!inWord(r1, c1 + 1)) break;
                c1++;
            } else {
                Line here = row(r1);
                if (here == null || !here.wraps || !inWord(r1 + 1, 0)) break;
                r1++;
                c1 = 0;
            }
        }
        // Brackets, quotes and the full stop of a sentence are not the word's.
        while (r0 == r1 && c0 < c1 && "([{<\"'`".indexOf(row(r0).cell(c0)) >= 0) c0++;
        while (r0 == r1 && c0 < c1 && ")]}>\"'`.,;:!?".indexOf(row(r1).cell(c1)) >= 0) c1--;
        return new long[]{r0, c0, r1, c1};
    }

    private boolean inWord(long row, int col) {
        Line l = row(row);
        if (l == null) return false;
        int c = l.cell(col);
        return c == TAIL || c > ' ' && !(c >= 0x2500 && c < 0x2600);
    }

    // ── tables ──

    /** The terminal's own text and background, which a program may ask about. */
    static final int FOREGROUND = 0xffd7dee9;
    static final int BACKGROUND = 0xff0b0f16;

    private static final int[] ANSI = {
            0xff2b3340, 0xffff7a7a, 0xff4ade80, 0xffffb547, 0xff6ea8ff, 0xffb49cff, 0xff4fd1c5, 0xffc9d3e0,
            0xff6b778a, 0xffff9d9d, 0xff86efac, 0xffffd18a, 0xff9cc4ff, 0xffd0c2ff, 0xff8ae6dc, 0xfff5f7fb,
    };

    /** Colour {@code n} of the 256: the 16 named ones, a 6x6x6 cube, and 24 greys. */
    static int palette(int n) {
        if (n < 16) return ANSI[n];
        if (n >= 232) {
            int v = 8 + (n - 232) * 10;
            return 0xff000000 | v << 16 | v << 8 | v;
        }
        n -= 16;
        int[] step = {0, 95, 135, 175, 215, 255};
        return 0xff000000 | step[n / 36] << 16 | step[n / 6 % 6] << 8 | step[n % 6];
    }

    /** What a DEC terminal's line-drawing set has in place of _ to ~. */
    private static final String GRAPHICS =
            "\u00a0\u25c6\u2592\u2409\u240c\u240d\u240a\u00b0\u00b1\u2424\u240b\u2518\u2510\u250c\u2514\u253c"
                    + "\u23ba\u23bb\u2500\u23bc\u23bd\u251c\u2524\u2534\u252c\u2502\u2264\u2265\u03c0\u2260\u00a3\u00b7";

    /** Characters two cells wide, as ranges: Unicode's East Asian Wide and Fullwidth, emoji among them. */
    private static final int[] WIDE = {
            0x1100, 0x115f, 0x231a, 0x231b, 0x2329, 0x232a, 0x23e9, 0x23ec, 0x23f0, 0x23f0, 0x23f3, 0x23f3,
            0x25fd, 0x25fe, 0x2614, 0x2615, 0x2648, 0x2653, 0x267f, 0x267f, 0x2693, 0x2693, 0x26a1, 0x26a1,
            0x26aa, 0x26ab, 0x26bd, 0x26be, 0x26c4, 0x26c5, 0x26ce, 0x26ce, 0x26d4, 0x26d4, 0x26ea, 0x26ea,
            0x26f2, 0x26f3, 0x26f5, 0x26f5, 0x26fa, 0x26fa, 0x26fd, 0x26fd, 0x2705, 0x2705, 0x270a, 0x270b,
            0x2728, 0x2728, 0x274c, 0x274c, 0x274e, 0x274e, 0x2753, 0x2755, 0x2757, 0x2757, 0x2795, 0x2797,
            0x27b0, 0x27b0, 0x27bf, 0x27bf, 0x2b1b, 0x2b1c, 0x2b50, 0x2b50, 0x2b55, 0x2b55, 0x2e80, 0x303e,
            0x3041, 0x33ff, 0x3400, 0x4dbf, 0x4e00, 0xa4cf, 0xa960, 0xa97c, 0xac00, 0xd7a3, 0xf900, 0xfaff,
            0xfe10, 0xfe19, 0xfe30, 0xfe6f, 0xff00, 0xff60, 0xffe0, 0xffe6, 0x16fe0, 0x16fe4, 0x17000, 0x18d08,
            0x1b000, 0x1b2fb, 0x1f004, 0x1f004, 0x1f0cf, 0x1f0cf, 0x1f18e, 0x1f18e, 0x1f191, 0x1f19a,
            0x1f200, 0x1f320, 0x1f32d, 0x1f335, 0x1f337, 0x1f37c, 0x1f37e, 0x1f393, 0x1f3a0, 0x1f3ca,
            0x1f3cf, 0x1f3d3, 0x1f3e0, 0x1f3f0, 0x1f3f4, 0x1f3f4, 0x1f3f8, 0x1f43e, 0x1f440, 0x1f440,
            0x1f442, 0x1f4fc, 0x1f4ff, 0x1f53d, 0x1f54b, 0x1f54e, 0x1f550, 0x1f567, 0x1f57a, 0x1f57a,
            0x1f595, 0x1f596, 0x1f5a4, 0x1f5a4, 0x1f5fb, 0x1f64f, 0x1f680, 0x1f6c5, 0x1f6cc, 0x1f6cc,
            0x1f6d0, 0x1f6d2, 0x1f6d5, 0x1f6d7, 0x1f6dc, 0x1f6df, 0x1f6eb, 0x1f6ec, 0x1f6f4, 0x1f6fc,
            0x1f7e0, 0x1f7eb, 0x1f7f0, 0x1f7f0, 0x1f90c, 0x1f93a, 0x1f93c, 0x1f945, 0x1f947, 0x1f9ff,
            0x1fa70, 0x1faff, 0x20000, 0x2fffd, 0x30000, 0x3fffd,
    };

    /** Cells a character takes: 0 for one that joins the last, 1, or 2. */
    static int width(int c) {
        if (c < 0x300) return 1;
        if (c >= 0x1160 && c < 0x1200) return 0; // the vowels and tails of Korean syllables
        int t = Character.getType(c);
        if (t == Character.NON_SPACING_MARK || t == Character.ENCLOSING_MARK || t == Character.FORMAT) return 0;
        if (c < WIDE[0]) return 1;
        int lo = 0;
        int hi = WIDE.length / 2 - 1;
        while (lo <= hi) {
            int mid = (lo + hi) >>> 1;
            if (c < WIDE[mid * 2]) hi = mid - 1;
            else if (c > WIDE[mid * 2 + 1]) lo = mid + 1;
            else return 2;
        }
        return 1;
    }
}
