package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

import java.io.File;
import java.io.FileOutputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.StandardOpenOption;
import java.util.List;

/** What a later helper knows of the texts an earlier one handed over. */
public class JournalTest {

    private static final long NOW = 1_800_000_000_000L, LATER = NOW + 100L * 86_400_000;

    @Rule
    public TemporaryFolder dir = new TemporaryFolder();

    private File file() {
        return new File(dir.getRoot(), "pkg.texts-sent");
    }

    @Test
    public void theLastWordCounts() {
        Journal j = new Journal(file());
        Going a = new Going("cid-aaaaaaaa", 5, 2, NOW, 0xBEEF), b = new Going("cid-bbbbbbbb", 6, 1, NOW + 1, 0);
        assertTrue(j.write(a));
        assertTrue(j.write(b));
        a.part(0, null);
        a.part(1, null);
        a.at(124, NOW + 4000);
        assertTrue(j.write(a));

        List<Going> l = new Journal(file()).read(NOW + 5000);
        assertEquals(2, l.size());
        assertEquals("cid-bbbbbbbb", l.get(0).cid);
        assertEquals("sending", l.get(0).state());
        Going again = l.get(1);
        assertEquals("sent", again.state());
        assertEquals(124, again.row);
        assertEquals(NOW + 4000, again.written);
        assertEquals(0xBEEF, again.mark);
        assertEquals(5, again.thread);
        assertEquals(2, again.segments);
        assertNull(again.why());
    }

    @Test
    public void whyIsKept() {
        Going a = new Going("cid-aaaaaaaa", 5, 1, NOW, 0);
        a.part(0, "airplane");
        new Journal(file()).write(a);
        assertEquals("airplane", new Journal(file()).read(NOW).get(0).why());
    }

    @Test
    public void oneAndroidRefusedMayComeAgain() {
        Journal j = new Journal(file());
        Going a = new Going("cid-aaaaaaaa", 5, 1, NOW, 0);
        j.write(a);
        j.write(Going.known(a.cid, 5, 1, NOW, 0, Journal.REFUSED, null));
        assertEquals(0, new Journal(file()).read(NOW).size());
    }

    @Test
    public void aWeekAndNoMore() throws Exception {
        Journal j = new Journal(file());
        j.write(new Going("cid-aaaaaaaa", 5, 1, NOW, 0));
        j.write(new Going("cid-bbbbbbbb", 5, 1, NOW + 6 * 86_400_000L, 0));
        List<Going> l = j.read(NOW + 8 * 86_400_000L);
        assertEquals(1, l.size());
        assertEquals("cid-bbbbbbbb", l.get(0).cid);
        // And the file is as short as what is left, with its first line.
        assertEquals(2, Files.readAllLines(file().toPath()).size());
    }

    /** Which texts would be here: all that were handed over since the first helper with a journal, but for those that were too many or too old. */
    @Test
    public void howFarItGoesBack() {
        Journal j = new Journal(file());
        j.read(NOW);
        assertTrue(j.goesBackTo(NOW, LATER));
        assertFalse(j.goesBackTo(NOW - 1, LATER));
        j.write(new Going("cid-aaaaaaaa", 5, 1, NOW + 10, 0));
        j = new Journal(file());
        j.read(NOW + 1000);
        assertTrue("since the first one", j.goesBackTo(NOW, LATER));
        j.read(NOW + 8 * 86_400_000L);
        assertTrue("since the last that was dropped", j.goesBackTo(NOW + 11, LATER));
        assertFalse(j.goesBackTo(NOW + 10, LATER));
        for (int i = 0; i < 510; i++) j.write(new Going("cid-" + (10_000_000 + i), 5, 1, NOW + 9 * 86_400_000L + i, 0));
        assertEquals(500, j.read(NOW + 9 * 86_400_000L + 1000).size());
        assertFalse(j.goesBackTo(NOW + 9 * 86_400_000L + 9, LATER));
        assertTrue(j.goesBackTo(NOW + 9 * 86_400_000L + 10, LATER));
        j.delete();
        j.read(NOW + 10 * 86_400_000L);
        assertFalse("a new one knows nothing of before", j.goesBackTo(NOW + 9 * 86_400_000L + 600, LATER));
    }

    /** The clock was ahead at the first try, and the file is a new one: it cannot say that a text of tomorrow never went. */
    @Test
    public void aTimeThatIsStillToCome() {
        Journal j = new Journal(file());
        j.read(NOW);
        assertTrue(j.goesBackTo(NOW + 500, NOW + 500));
        assertFalse(j.goesBackTo(NOW + 86_400_000, NOW + 500));
    }

    /** A new line begins on a line of its own, whatever stands before it. */
    @Test
    public void afterALineThatWasCut() throws Exception {
        Journal j = new Journal(file());
        j.read(NOW);
        Files.write(file().toPath(), (NOW + " cid-bbbbbbbb sending 5").getBytes(StandardCharsets.UTF_8), StandardOpenOption.APPEND);
        assertTrue(j.write(new Going("cid-aaaaaaaa", 5, 1, NOW, 0xBEEF)));
        List<Going> l = new Journal(file()).read(NOW);
        assertEquals(1, l.size());
        assertEquals("cid-aaaaaaaa", l.get(0).cid);
    }

    /** Damaged, and its first line with it: every text that can be read in it counts, and it says nothing about the others. */
    @Test
    public void withoutItsFirstLine() throws Exception {
        for (String first : new String[]{"", "since/2 \n", "since/2 yesterday\n"}) {
            Files.write(file().toPath(), (first + NOW + " cid-cccccccc sent 5 1 7 0 0 -\n").getBytes(StandardCharsets.UTF_8));
            Journal j = new Journal(file());
            assertEquals(1, j.read(NOW + 1000).size());
            assertFalse(j.goesBackTo(NOW + 999, LATER));
            assertTrue(j.goesBackTo(NOW + 1000, LATER));
            assertEquals("and it stays so", 1, new Journal(file()).read(NOW + 2000).size());
        }
    }

    /**
     * One of another version, whose lines mean something else: none is
     * believed, and it says nothing about the texts of before this moment.
     */
    @Test
    public void ofAnotherForm() throws Exception {
        for (String first : new String[]{"since ", "since/1 ", "since/20 "}) {
            Files.write(file().toPath(), (first + (NOW - 5000) + "\n" + NOW + " cid-cccccccc sent 5 1 7 0 0 -\n").getBytes(StandardCharsets.UTF_8));
            Journal j = new Journal(file());
            assertEquals(first, 0, j.read(NOW + 1000).size());
            assertFalse(first, j.goesBackTo(NOW + 999, LATER));
            assertTrue(first, j.goesBackTo(NOW + 1000, LATER));
            j.write(new Going("cid-aaaaaaaa", 5, 1, NOW + 1500, 0));
            assertEquals("from here on it is this version's", 1, new Journal(file()).read(NOW + 2000).size());
        }
    }

    /**
     * When this test has to be changed, a line has another form than before:
     * then the number in the first line needs to be another one as well. A
     * helper that could not read the older lines, and believed since when they
     * are there, would send their texts a second time.
     */
    @Test
    public void theFormOfALine() throws Exception {
        Journal j = new Journal(file());
        j.read(NOW);
        Going g = new Going("cid-aaaaaaaa", 5, 2, NOW + 1, 0xBEEF);
        g.at(124, NOW + 4000);
        g.part(0, "airplane");
        j.write(g);
        assertEquals(List.of("since/2 " + NOW, NOW + 1 + " cid-aaaaaaaa failed 5 2 124 " + (NOW + 4000) + " 48879 airplane"), Files.readAllLines(file().toPath()));
    }

    /** The clock stood ahead when it went, and was put right: it went all the same. */
    @Test
    public void oneFromLaterThanNow() {
        Journal j = new Journal(file());
        j.write(new Going("cid-aaaaaaaa", 5, 1, NOW + 40L * 86_400_000, 0));
        assertEquals(1, j.read(NOW).size());
        assertEquals(1, new Journal(file()).read(NOW + 1000).size());
    }

    @Test
    public void aRowTheShellMayNotSee() {
        Going g = new Going("cid-aaaaaaaa", 0, 1, NOW, 0);
        g.at(124, NOW);
        g.hidden = true;
        Journal j = new Journal(file());
        j.write(g);
        Going again = j.read(NOW).get(0);
        assertEquals(124, again.row);
        assertTrue(again.hidden);
        assertEquals(0, again.thread);
    }

    @Test
    public void rubbishAndACutOffLineAreLeftOut() throws Exception {
        Journal j = new Journal(file());
        j.write(new Going("cid-aaaaaaaa", 5, 1, NOW, 0));
        try (FileOutputStream out = new FileOutputStream(file(), true)) {
            out.write(("no journal at all\n" + NOW + " cid-cccccccc sending 5 x 0 0 0 -\n" + NOW + " cid-dddd").getBytes(StandardCharsets.UTF_8));
        }
        assertEquals(1, j.read(NOW).size());
        assertNull(Journal.parse(""));
        assertNotNull(Journal.parse(NOW + " cid-cccccccc sending 5 1 0 0 0 -"));
    }

    @Test
    public void noWordsInIt() throws Exception {
        Going a = new Going("cid-aaaaaaaa", 5, 1, NOW, 0);
        a.part(0, null);
        assertEquals(NOW + " cid-aaaaaaaa sent 5 1 0 0 0 -\n", Journal.line(a));
    }

    @Test
    public void ids() {
        assertTrue(Journal.goodCid("3f2b8c1e-0a57-4c1c-9a50-2f1f5f6a7b8c"));
        assertFalse(Journal.goodCid("with a space in it"));
        assertFalse(Journal.goodCid("line\nline-line"));
        assertFalse(Journal.goodCid(""));
        assertFalse(Journal.goodCid(null));
    }

    @Test
    public void goneWhenSwitchedOff() {
        Journal j = new Journal(file());
        j.write(new Going("cid-aaaaaaaa", 5, 1, NOW, 0));
        j.delete();
        assertFalse(file().exists());
        assertEquals(0, j.read(NOW).size());
    }
}
