package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import org.junit.Test;

import java.util.HashSet;
import java.util.Set;

/** What is known of a text from its parts, whatever order Android and the network answer in. */
public class GoingTest {

    private static Going going(int segments) {
        return new Going("cid-12345", 7, segments, 1000, 0);
    }

    @Test
    public void onePart() {
        Going g = going(1);
        assertEquals("sending", g.state());
        assertFalse(g.over());
        assertTrue(g.part(0, null));
        assertEquals("sent", g.state());
        assertTrue(g.over());
        assertNull(g.why());
        assertTrue(g.report(0, 0));
        assertEquals("delivered", g.state());
    }

    @Test
    public void aLongOneIsSentWithItsLastPart() {
        Going g = going(3);
        assertFalse(g.part(1, null));
        assertFalse(g.part(0, null));
        // The same answer twice, as some phones give it, is one part all the same.
        assertFalse(g.part(0, null));
        assertEquals("sending", g.state());
        assertTrue(g.part(2, null));
        assertEquals("sent", g.state());
    }

    @Test
    public void aReportBeforeTheLastPartWent() {
        Going g = going(2);
        g.part(0, null);
        assertFalse(g.report(0, 0));
        assertEquals("sending", g.state());
        assertTrue(g.part(1, null));
        assertEquals("sent", g.state());
        assertTrue(g.report(1, 1));
        assertEquals("delivered", g.state());
    }

    @Test
    public void onePartFailedIsAllOfItFailed() {
        Going g = going(3);
        g.part(0, null);
        assertTrue(g.part(1, "noservice"));
        assertEquals("failed", g.state());
        assertEquals("noservice", g.why());
        // The rest changes nothing, and the first reason stays.
        assertFalse(g.part(2, "radio"));
        assertEquals("noservice", g.why());
        assertFalse(g.report(0, 0));
        assertEquals("failed", g.state());
    }

    @Test
    public void reports() {
        Going g = going(1);
        g.part(0, null);
        // Still trying: nothing to say yet.
        assertFalse(g.report(0, 0x30));
        assertEquals("sent", g.state());
        assertTrue(g.report(0, 0x46));
        assertEquals("undelivered", g.state());
    }

    /** The other family of networks counts otherwise (3GPP2 C.S0015): the class of an error, then what it is, above Android's 16 bits. */
    @Test
    public void theOthersReports() {
        for (int[] x : new int[][]{{0x0002, 1}, {0x0001, 0}, {0x0200 | 4, 0}, {0x0300 | 5, -1}, {0x0003, -1}}) {
            Going g = going(1);
            g.part(0, null);
            g.report(0, x[0] << 16);
            assertEquals(Integer.toHexString(x[0]), x[1] > 0 ? "delivered" : x[1] < 0 ? "undelivered" : "sent", g.state());
        }
    }

    /** Android asks at the phone whether it may cost something, and says nothing before somebody answers there. */
    @Test
    public void androidSaysNothing() {
        Going g = going(2);
        assertTrue(g.asking());
        assertEquals("asking", g.state());
        assertFalse(g.over());
        assertFalse("said once", g.asking());
        assertTrue("half of it went", g.part(0, null));
        assertEquals("sending", g.state());
        assertFalse("nobody is asked for the other half", g.asking());
        assertTrue(g.end("failed", "unknown"));
        assertTrue("somebody said yes after an hour", g.part(1, null));
        assertEquals("sent", g.state());
        assertNull(g.why());
        assertFalse(g.asking());
        g = going(1);
        g.end("failed", "unknown");
        assertFalse("still failed, and now one knows why", g.part(0, "refused"));
        assertEquals("refused", g.why());
    }

    /** Handed over at 1000, and at 9000 Android said which row it has. */
    @Test
    public void itsRow() {
        Going g = going(1);
        g.at(55, 9000);
        assertTrue(g.is(1000));
        assertTrue(g.is(9000));
        assertFalse("given out again since", g.is(20_000));
        assertFalse(g.is(-5000));
    }

    @Test
    public void fromARow() {
        assertEquals("sent", Going.ofRow(-1));
        assertEquals("sent", Going.ofRow(32));
        assertEquals("delivered", Going.ofRow(0));
        assertEquals("undelivered", Going.ofRow(64));
        assertEquals("undelivered", Going.ofRow(70));
    }

    /** Known again by sixteen bits, which say nothing about the words themselves. */
    @Test
    public void itsMark() {
        int mark = Going.mark("cid-12345", "hello");
        assertEquals(mark, Going.mark("cid-12345", "hello"));
        assertEquals(mark, mark & 0xffff);
        assertNotEquals(mark, Going.mark("cid-12345", "hallo"));
        assertNotEquals("the same words of another text", mark, Going.mark("cid-12346", "hello"));
        Set<Integer> all = new HashSet<>();
        for (int i = 0; i < 1000; i++) all.add(Going.mark("cid-12345", "On my way, " + i + " minutes"));
        assertTrue("spread over all there are: " + all.size(), all.size() > 950);
    }

    @Test
    public void ofAnEarlierHelper() {
        Going g = Going.known("cid-12345", 7, 2, 1000, 0, "sending", null);
        assertTrue(g.end("failed", "unknown"));
        assertEquals("unknown", g.why());
        assertFalse(g.end("failed", "unknown"));
    }
}
