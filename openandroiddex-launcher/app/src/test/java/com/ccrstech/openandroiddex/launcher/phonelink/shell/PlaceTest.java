package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import org.junit.Test;

import java.util.ArrayList;
import java.util.List;

/** Pages of a conversation whose texts and picture messages lie in two tables. */
public class PlaceTest {

    @Test
    public void thereAndBack() {
        Place p = Place.read(new Place(1_798_240_000_123L, false, 77).toString());
        assertEquals(1_798_240_000_123L, p.when);
        assertEquals(77, p.id);
        assertTrue(Place.read("1798240000000.m5").picture);
        for (String s : new String[]{null, "", "12", ".s5", "12.", "12.s", "12.x5", "12.sx", "1x.s5"}) assertNull(s, Place.read(s));
    }

    @Test
    public void selections() {
        assertEquals("(date<5000 OR (date=5000 AND _id<9))", new Place(5000, false, 9).texts());
        assertEquals("date<=5", new Place(5000, false, 9).pictures());
        assertEquals("date<5000", new Place(5000, true, 9).texts());
        assertEquals("(date<5 OR (date=5 AND _id<9))", new Place(5000, true, 9).pictures());
        // Picture messages count whole seconds: the one of second 5 is before 5.001.
        assertEquals("date<=5", new Place(5001, false, 9).pictures());
    }

    /** Page by page, with many of the same moment: each message once, none left out, in one order. */
    @Test
    public void everyMessageOnce() {
        List<Msg> all = new ArrayList<>();
        for (int i = 1; i <= 60; i++) all.add(msg(false, i, 1000L * (i / 7)));
        for (int i = 1; i <= 40; i++) all.add(msg(true, i, 1000L * (i / 5)));
        List<Msg> seen = new ArrayList<>();
        Place before = null;
        do {
            List<Msg> page = new ArrayList<>();
            for (Msg m : all) if (before == null || isBefore(m, before)) page.add(m);
            page.sort((a, b) -> Msg.order(b, a));
            if (page.isEmpty()) break;
            page = page.subList(0, Math.min(9, page.size()));
            seen.addAll(page);
            before = Place.read(Place.before(page.get(page.size() - 1)).toString());
        } while (true);
        assertEquals(all.size(), seen.size());
        all.sort((a, b) -> Msg.order(b, a));
        assertEquals(all, seen);
    }

    /** What the two selections say, without a database. */
    private static boolean isBefore(Msg m, Place p) {
        String where = m.picture ? p.pictures() : p.texts();
        long date = m.picture ? m.when / 1000 : m.when;
        long d = Long.parseLong(where.replaceFirst("\\(?date<=?(\\d+).*", "$1"));
        if (where.startsWith("date<=")) return date <= d;
        if (date < d) return true;
        if (!where.contains("_id<")) return false;
        return date == d && m.id < Long.parseLong(where.replaceFirst(".*_id<(\\d+).*", "$1"));
    }

    private static Msg msg(boolean picture, long id, long when) {
        Msg m = new Msg(picture, id);
        m.when = when;
        return m;
    }
}
