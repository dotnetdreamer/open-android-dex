package com.ccrstech.openandroiddex.launcher;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import org.junit.Before;
import org.junit.Test;

import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.Random;

/**
 * The terminal's memory (Term): what programs print, as rows of cells, the
 * answers they get, what the keys and the mouse send, and what a new size does
 * to what is there. No Android, so a plain JUnit test.
 *
 * <p>It was also compared cell by cell with xterm.js, on streams made at random
 * from the sequences programs use, while it was written
 * (doc/linux-without-a-desktop.md). What is here is what must stay true.
 */
public class TermTest {

    private final StringBuilder replies = new StringBuilder();
    private final List<String> titles = new ArrayList<>();
    private final List<String> clips = new ArrayList<>();
    private int bells;
    private int ended;

    @Before
    public void quiet() {
        replies.setLength(0);
        titles.clear();
        clips.clear();
        bells = 0;
        ended = -1;
    }

    private Term term(int rows, int cols) {
        return new Term(rows, cols, new Term.Host() {
            @Override
            public void reply(byte[] data) {
                replies.append(new String(data, StandardCharsets.UTF_8));
            }

            @Override
            public void title(String title) {
                titles.add(title);
            }

            @Override
            public void bell() {
                bells++;
            }

            @Override
            public void clipboard(String text) {
                clips.add(text);
            }

            @Override
            public void shellEnded(int status) {
                ended = status;
            }
        });
    }

    private static Term feed(Term t, String s) {
        byte[] b = s.getBytes(StandardCharsets.UTF_8);
        t.feed(b, 0, b.length);
        return t;
    }

    /** Everything there is, the scrollback too, as the lines that were printed. */
    private static String all(Term t) {
        return t.text(t.firstRow(), 0, t.screenTop() + t.rows() - 1, t.cols() - 1).replaceAll("\n+$", "");
    }

    private static long look(Term t, int row, int col) {
        return t.row(t.screenTop() + row).style(col);
    }

    // ── printing ──

    @Test
    public void linesWrapAndScrollIntoTheScrollback() {
        Term t = feed(term(3, 10), "one\r\ntwo\r\n0123456789abc\r\nlast");
        assertEquals("0123456789abc\nlast", t.screenText());
        assertEquals("one\ntwo\n0123456789abc\nlast", all(t));
        assertEquals(2, t.screenTop() - t.firstRow());
        assertTrue("a wrapped row knows it goes on", t.row(t.screenTop()).wraps);
        assertFalse(t.row(t.screenTop() + 1).wraps);
        assertEquals(4, t.cursorX());
        assertEquals(2, t.cursorY());
    }

    @Test
    public void theScrollbackKeepsTheLastRows() {
        Term t = term(4, 20);
        StringBuilder b = new StringBuilder();
        int n = Term.HISTORY + 500;
        for (int i = 0; i < n; i++) b.append("line ").append(i).append("\r\n");
        feed(t, b.toString());
        assertEquals(Term.HISTORY, t.screenTop() - t.firstRow());
        assertNull("what left it is gone", t.row(t.firstRow() - 1));
        assertEquals("line " + (n - 3 - Term.HISTORY), t.text(t.firstRow(), 0, t.firstRow(), 19));
        assertEquals("line " + (n - 3) + "\nline " + (n - 2) + "\nline " + (n - 1), t.screenText());
    }

    @Test
    public void coloursAndLooks() {
        Term t = feed(term(2, 40), "\033[1;31mred\033[0m \033[38;5;208;4mcube\033[m "
                + "\033[48;2;1;2;3mrgb\033[49m\033[7mback\033[27m\033[97;100mbright");
        assertEquals("red cube rgbbackbright", t.screenText());
        assertEquals(2, Term.fg(look(t, 0, 0)));
        assertEquals(Term.BOLD, Term.flags(look(t, 0, 0)));
        assertEquals(0, look(t, 0, 3));
        assertEquals(209, Term.fg(look(t, 0, 4)));
        assertEquals(Term.UNDERLINE, Term.flags(look(t, 0, 4)));
        assertEquals(Term.RGB | 0x010203, Term.bg(look(t, 0, 9)));
        assertEquals(Term.INVERSE, Term.flags(look(t, 0, 12)));
        assertEquals(16, Term.fg(look(t, 0, 16)));
        assertEquals(9, Term.bg(look(t, 0, 16)));
        // 38:2::r:g:b, the other way of writing it
        feed(t, "\r\n\033[38:2::9:8:7mx");
        assertEquals(Term.RGB | 0x090807, Term.fg(look(t, 1, 0)));
    }

    @Test
    public void aCharacterInPiecesIsOneCharacter() {
        Term t = term(2, 20);
        byte[] b = "é漢🐧e\u0301!".getBytes(StandardCharsets.UTF_8);
        for (byte one : b) t.feed(new byte[]{one}, 0, 1);
        assertEquals("é漢🐧e\u0301!", t.screenText());
        assertEquals("wide ones take two cells, a mark none", 1 + 2 + 2 + 1 + 1, t.cursorX());
        // Not UTF-8: one sign for what cannot be read, and on it goes.
        t.feed(new byte[]{(byte) 0xc3, 'a', (byte) 0xff, 'b'}, 0, 4);
        assertTrue(t.screenText(), t.screenText().endsWith("!\ufffda\ufffdb"));
    }

    @Test
    public void aWideCharacterIsNeverCutInHalf() {
        Term t = feed(term(3, 5), "abcd漢");
        assertEquals("it goes to the next row whole", "abcd漢", t.screenText());
        assertEquals(1, t.cursorY());
        feed(t, "\033[2;2Hx");
        assertEquals("writing over one half takes the other", 0, t.row(t.screenTop() + 1).cell(0));
        assertEquals('x', t.row(t.screenTop() + 1).cell(1));
    }

    @Test
    public void erasingInsertingAndDeleting() {
        Term t = feed(term(4, 10), "abcdef\033[4D\033[2P");
        assertEquals("abef", t.screenText());
        feed(t, "\033[2@");
        assertEquals("ab  ef", t.screenText());
        feed(t, "\033[K");
        assertEquals("ab", t.screenText());
        feed(t, "\r\none\r\ntwo\r\nthree\033[2;1H\033[L");
        assertEquals("ab\n\none\ntwo", t.screenText());
        feed(t, "\033[2M");
        assertEquals("ab\ntwo", t.screenText());
        feed(t, "\033[2J");
        assertEquals("", t.screenText());
    }

    @Test
    public void aProgramsOwnRegionScrollsAlone() {
        Term t = feed(term(5, 10), "head\r\na\r\nb\r\nc\r\nfoot\033[2;4r\033[4;1H\nd");
        assertEquals("head\nb\nc\nd\nfoot", t.screenText());
        assertEquals("nothing of it goes to the scrollback", t.screenTop(), t.firstRow());
        feed(t, "\033[2;1H\033M");
        assertEquals("head\n\nb\nc\nfoot", t.screenText());
    }

    @Test
    public void theLineDrawingSet() {
        assertEquals("┌─┐\n│x│", feed(term(2, 10), "\033(0lqk\r\nx\033(Bx\033(0x").screenText());
        assertEquals("shifted in and out", "a─a", feed(term(1, 10), "\033)0a\016q\017a").screenText());
    }

    @Test
    public void aFullScreenProgramGivesTheScreenBack() {
        Term t = feed(term(3, 20), "$ vi notes");
        assertFalse(t.fullScreen());
        feed(t, "\033[?1049h\033[H\033[2J~\r\n~\r\n\"notes\" [New]");
        assertTrue(t.fullScreen());
        assertEquals("~\n~\n\"notes\" [New]", t.screenText());
        feed(t, "\033[?1049l\r\n$ ");
        assertFalse(t.fullScreen());
        assertEquals("$ vi notes\n$", t.screenText());
    }

    // ── what it answers and passes on ──

    @Test
    public void questionsAreAnswered() {
        Term t = feed(term(24, 80), "ab\033[6n");
        assertEquals("\033[1;3R", replies.toString());
        replies.setLength(0);
        feed(t, "\033[5n");
        assertEquals("\033[0n", replies.toString());
        replies.setLength(0);
        feed(t, "\033[c");
        assertTrue(replies.toString(), replies.toString().matches("\033\\[\\?[0-9;]+c"));
        replies.setLength(0);
        feed(t, "\033]11;?\007");
        assertEquals("a dark one", "\033]11;rgb:0b0b/0f0f/1616\033\\", replies.toString());
        replies.setLength(0);
        feed(t, "\033[?2004$p");
        assertEquals("\033[?2004;2$y", replies.toString());
    }

    @Test
    public void theBellTheTitleTheClipboardAndTheEnd() {
        Term t = feed(term(2, 20), "a\007b\033]0;the title\007c\033]52;c;aGVsbG8=\033\\d");
        assertEquals("abcd", t.screenText());
        assertEquals(1, bells);
        assertEquals(List.of("the title"), titles);
        assertEquals(List.of("hello"), clips);
        feed(t, "\033]52;c;?\007");
        assertEquals("what is on the clipboard is not told", "", replies.toString());
        assertEquals(-1, ended);
        feed(t, "\033]oadx;exit;7\007");
        assertEquals(7, ended);
        assertEquals("abcd", t.screenText());
    }

    @Test
    public void whatItDoesNotKnowIsSkippedWhole() {
        Term t = feed(term(2, 40), "a\033[?9999hb\033[>4;2mc\033_app\033\\d\033^pm\033\\e\033Xsos\033\\f"
                + "\033P1$tdcs\033\\g\033]8;;https://x\033\\link\033]8;;\033\\h\033[1;2;3zi");
        assertEquals("abcdefglinkhi", t.screenText());
    }

    /** Anything at all may come out of a program, `cat` of a picture included. */
    @Test
    public void noiseBreaksNothing() {
        Random r = new Random(5);
        String[] often = {"\033[", "\033]", "\033P", ";", "?", "\033", "H", "J", "r", "L", "M", "@", "P", "h", "l",
                "\033[?1049h", "\033[?1049l", "\n", "\r", "漢", "🐧", "\u0301", "999999999999", "\007", "\033\\"};
        for (int run = 0; run < 60; run++) {
            Term t = term(1 + r.nextInt(30), 2 + r.nextInt(100));
            for (int i = 0; i < 400; i++) {
                if (r.nextInt(3) == 0) {
                    byte[] b = new byte[r.nextInt(40)];
                    r.nextBytes(b);
                    t.feed(b, 0, b.length);
                } else {
                    feed(t, often[r.nextInt(often.length)]);
                }
                if (r.nextInt(25) == 0) t.resize(1 + r.nextInt(30), 2 + r.nextInt(100));
                assertTrue(t.cursorX() >= 0 && t.cursorX() < t.cols());
                assertTrue(t.cursorY() >= 0 && t.cursorY() < t.rows());
            }
            t.screenText();
            for (long n = t.firstRow(); n < t.screenTop() + t.rows(); n++) {
                Term.Line l = t.row(n);
                assertTrue(l.used() <= Math.max(t.cols(), l.cp.length));
                for (int i = 0; i < l.cp.length; i++) {
                    if (l.cp[i] == Term.TAIL) assertTrue("half a character", i > 0 && l.cp[i - 1] > 0);
                }
            }
        }
    }

    // ── what goes in ──

    private static String s(byte[] b) {
        return b == null ? null : new String(b, StandardCharsets.UTF_8);
    }

    @Test
    public void keysAsXtermSendsThem() {
        Term t = term(24, 80);
        assertEquals("\033[A", s(t.key(Term.UP, false, false, false)));
        assertEquals("\033[1;5C", s(t.key(Term.RIGHT, false, false, true)));
        assertEquals("\033[3~", s(t.key(Term.DELETE, false, false, false)));
        assertEquals("\033[5;2~", s(t.key(Term.PAGE_UP, true, false, false)));
        assertEquals("\033[Z", s(t.key(Term.TAB, true, false, false)));
        assertEquals("\177", s(t.key(Term.BACKSPACE, false, false, false)));
        assertEquals("\033OP", s(t.key(Term.F1, false, false, false)));
        assertEquals("\033[15~", s(t.key(Term.F1 + 4, false, false, false)));
        assertEquals("\033[24~", s(t.key(Term.F1 + 11, false, false, false)));
        feed(t, "\033[?1h"); // vi and less ask for these
        assertEquals("\033OA", s(t.key(Term.UP, false, false, false)));
        assertEquals("\033[1;2A", s(t.key(Term.UP, true, false, false)));
        assertEquals(3, Term.control('c'));
        assertEquals(3, Term.control('C'));
        assertEquals(0, Term.control(' '));
        assertEquals(0x1f, Term.control('/'));
        assertEquals(-1, Term.control('%'));
    }

    @Test
    public void aPasteCannotTypeACommand() {
        Term t = term(24, 80);
        assertEquals("ls\rpwd\r", s(t.paste("ls\r\npwd\n")));
        feed(t, "\033[?2004h");
        assertEquals("\033[200~a\rb\033[201~", s(t.paste("a\nb")));
        assertEquals("the marks cannot be ended from inside",
                "\033[200~x[201~rm -rf /\r\033[201~", s(t.paste("x\033[201~rm -rf /\n")));
    }

    @Test
    public void theMouseOnlyWhenAsked() {
        Term t = term(24, 80);
        assertNull(t.mouse(0, 3, 4, true, false, false, false, false));
        feed(t, "\033[?1000h\033[?1006h");
        assertTrue(t.wantsMouse());
        assertEquals("\033[<0;4;5M", s(t.mouse(0, 3, 4, true, false, false, false, false)));
        assertEquals("\033[<0;4;5m", s(t.mouse(0, 3, 4, false, false, false, false, false)));
        assertEquals("\033[<65;1;1M", s(t.mouse(Term.WHEEL_DOWN, 0, 0, true, false, false, false, false)));
        assertNull("moving was not asked for", t.mouse(0, 4, 4, true, true, false, false, false));
        feed(t, "\033[?1006l");
        assertArrayEquals(new byte[]{0x1b, '[', 'M', 32, 36, 37}, t.mouse(0, 3, 4, true, false, false, false, false));
    }

    // ── text out of it ──

    @Test
    public void aLongPressTakesAnAddressWhole() {
        Term t = feed(term(5, 20), "see http://192.168.1.20:3000/a-long-path?x=1 now");
        long top = t.screenTop();
        long[] w = t.word(top + 1, 3);
        assertEquals("http://192.168.1.20:3000/a-long-path?x=1", t.text(w[0], (int) w[1], w[2], (int) w[3]));
    }

    // ── another size ──

    /** The keyboard opens over a shell: the prompt stays on screen and everything comes back after. */
    @Test
    public void fewerRowsAndBackAgain() {
        Term t = term(20, 40);
        for (int i = 1; i <= 30; i++) feed(t, "line " + i + "\r\n");
        feed(t, "$ ls");
        String before = t.screenText();
        t.resize(9, 40);
        assertEquals(8, t.cursorY());
        assertEquals(4, t.cursorX());
        assertTrue(t.screenText().endsWith("line 30\n$ ls"));
        t.resize(20, 40);
        assertEquals(before, t.screenText());
        assertEquals(19, t.cursorY());
        assertEquals(4, t.cursorX());
    }

    /** After `clear` there is one prompt at the top. Hiding the keyboard brings back none of what was cleared. */
    @Test
    public void aClearedScreenStaysClear() {
        Term t = term(10, 40);
        for (int i = 1; i <= 30; i++) feed(t, "line " + i + "\r\n");
        feed(t, "\033[H\033[2J$ ");
        t.resize(20, 40);
        assertEquals("$", t.screenText());
        assertEquals(0, t.cursorY());
        t.resize(6, 40);
        assertEquals("$", t.screenText());
    }

    /** The phone turned on its side: a wrapped line is one line there, and wraps again on the way back. */
    @Test
    public void turningThePhoneLaysTheTextOutAgain() {
        Term t = feed(term(6, 10), "0123456789abcdefghij!\r\n$ x");
        assertEquals(4, t.cursorY() + 1);
        t.resize(6, 30);
        assertEquals("0123456789abcdefghij!\n$ x", t.screenText());
        assertFalse(t.row(t.screenTop()).wraps);
        assertEquals(1, t.cursorY());
        assertEquals(3, t.cursorX());
        t.resize(6, 10);
        assertTrue(t.row(t.screenTop()).wraps);
        assertEquals("0123456789abcdefghij!\n$ x", t.screenText());
        assertEquals(3, t.cursorY());
        assertEquals(3, t.cursorX());
    }

    @Test
    public void aFullScreenProgramsScreenIsNotLaidOutAgain() {
        Term t = feed(term(4, 10), "$ top\r\n\033[?1049h\033[H\033[2Jabcdefghij\r\nxyz");
        t.resize(4, 5);
        assertEquals("abcde\nxyz", t.screenText());
        feed(t, "\033[?1049l");
        t.resize(4, 10);
        assertEquals("the shell's own is as it was", "$ top", t.screenText());
    }

    /**
     * Whatever was printed, and however often the size changes: the same lines,
     * and the cursor on the same character of the same line.
     */
    @Test
    public void noSizeLosesAnything() {
        Random r = new Random(7);
        for (int run = 0; run < 400; run++) {
            Term t = term(2 + r.nextInt(20), 4 + r.nextInt(60));
            int lines = 1 + r.nextInt(40);
            for (int i = 0; i < lines; i++) {
                StringBuilder b = new StringBuilder();
                int len = r.nextInt(4) == 0 ? 0 : r.nextInt(90);
                for (int k = 0; k < len; k++) {
                    int kind = r.nextInt(30);
                    if (kind == 0) b.append("漢");
                    else if (kind == 1) b.append("🐧");
                    else if (kind == 2) b.append("e\u0301");
                    else if (kind == 3) b.append("\033[3").append(r.nextInt(8)).append('m');
                    else if (kind == 4 && k > 0) b.append(' ');
                    else b.append((char) ('a' + r.nextInt(26)));
                }
                b.append(i + 1 < lines ? "end\r\n" : "$");
                feed(t, b.toString());
            }
            // At the end of the last line, or on a character somewhere in it.
            int used = t.row(t.screenTop() + t.cursorY()).used();
            boolean moved = used > 0 && r.nextBoolean();
            if (moved) feed(t, "\033[" + (1 + r.nextInt(used)) + "G");
            String text = all(t);
            String last = text.substring(text.lastIndexOf('\n') + 1);
            int cells = last.codePoints().map(Term::width).sum();
            // Behind a character in the last column the cursor still stands on it, until more is printed.
            String before = moved ? place(t)
                    : last.codePoints().filter(c -> Term.width(c) > 0).count() + " before nothing";
            StringBuilder path = new StringBuilder(t.rows() + "x" + t.cols());
            for (int i = 0; i < 6; i++) {
                // Rows under the cursor that no longer fit are the shell's to draw
                // again, as in any terminal: here its whole line always fits.
                int cols = 2 + r.nextInt(70);
                t.resize(Math.max(1 + r.nextInt(24), 1 + cells / (cols - 1)), cols);
                path.append(" ").append(t.rows()).append('x').append(t.cols());
                assertEquals("run " + run + ": " + path, text, all(t));
                assertEquals("run " + run + ": " + path, before, place(t));
            }
        }
    }

    /** Where the cursor is, whatever the width: how many characters of its own line come before it. */
    private static String place(Term t) {
        long row = t.screenTop() + t.cursorY();
        int x = t.cursorX();
        long first = row;
        while (first > t.firstRow() && t.row(first - 1).wraps) first--;
        int before = 0;
        for (long n = first; n <= row; n++) {
            Term.Line l = t.row(n);
            int to = n == row ? x : l.used();
            for (int i = 0; i < to; i++) {
                if (l.cell(i) == Term.TAIL) continue;
                before++;
            }
        }
        Term.Line l = t.row(row);
        int on = l.cell(x) == Term.TAIL && x > 0 ? l.cell(x - 1) : l.cell(x);
        return before + " before " + (on == 0 ? "nothing" : new String(Character.toChars(on)));
    }
}
