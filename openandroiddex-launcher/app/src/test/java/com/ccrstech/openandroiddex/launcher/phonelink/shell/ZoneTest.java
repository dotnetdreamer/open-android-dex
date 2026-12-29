package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertEquals;

import org.json.JSONArray;
import org.json.JSONException;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

import java.time.Instant;

/** The time zone spelled out, for a Linux that knows nothing about time zones. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 35)
public class ZoneTest {

    private static final Instant NOW = Instant.parse("2026-12-26T12:00:00Z");

    /** What a program there does with the list: the last one that has begun counts. */
    private static int ahead(JSONArray offsets, String when) throws JSONException {
        long ms = Instant.parse(when).toEpochMilli();
        int minutes = 0;
        for (int i = 0; i < offsets.length() && offsets.getJSONArray(i).getLong(0) <= ms; i++) minutes = offsets.getJSONArray(i).getInt(1);
        return minutes;
    }

    @Test
    public void summerAndWinter() throws Exception {
        JSONArray o = Zone.offsets("Europe/Amsterdam", NOW);
        assertEquals(60, ahead(o, "2026-12-26T12:00:00Z"));
        assertEquals(120, ahead(o, "2026-07-01T12:00:00Z"));
        assertEquals("an old text", 60, ahead(o, "2018-01-01T12:00:00Z"));
        assertEquals("the next summer", 120, ahead(o, "2027-07-01T12:00:00Z"));
        assertEquals("to the minute of the change", 60, ahead(o, "2027-03-28T00:59:59Z"));
        assertEquals(120, ahead(o, "2027-03-28T01:00:00Z"));
    }

    @Test
    public void onesWithoutChangesAndOddOnes() throws Exception {
        assertEquals("[[0,330]]", Zone.offsets("Asia/Kolkata", NOW).toString());
        assertEquals(-210, ahead(Zone.offsets("America/St_Johns", NOW), "2026-12-26T12:00:00Z"));
        assertEquals("a name nobody knows is told as the world's own time", "[[0,0]]", Zone.offsets("Moon/Tranquility", NOW).toString());
    }
}
