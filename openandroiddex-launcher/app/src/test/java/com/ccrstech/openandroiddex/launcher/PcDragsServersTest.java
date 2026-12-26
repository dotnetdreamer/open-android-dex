package com.ccrstech.openandroiddex.launcher;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.content.Context;

import org.json.JSONArray;
import org.json.JSONObject;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowLooper;
import org.robolectric.shadows.ShadowSettings;

import java.util.Collections;
import java.util.Set;
import java.util.concurrent.TimeUnit;

/**
 * Two app servers that show the same display, as two computers with a window of
 * the phone's own screen each have: with one list for both, the one that asked
 * first had every drag, and the other's drops and drags out came to nothing
 * (a DOOGEE N55, 2026-12-25).
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34)
public class PcDragsServersTest {
    private static final Set<Integer> SCREEN = Collections.singleton(0);

    private PcDrags drags;

    @Before
    public void setUp() {
        ShadowSettings.setCanDrawOverlays(true);
        drags = PcDrags.get((Context) RuntimeEnvironment.getApplication());
        for (int i = 0; i < drags.watching().length(); i++) drags.unwatch(drags.watching().optInt(i), "app");
    }

    private void happens(String what, int display) throws Exception {
        drags.event(new JSONObject().put("k", what).put("display", display));
    }

    private long heard;

    /** What the server {@code by} hears after the event numbered {@code after}, in one word each. */
    private String hears(String by, Set<Integer> displays, long after) {
        JSONArray out = new JSONArray();
        heard = drags.events(by, displays, after, 0, out);
        StringBuilder s = new StringBuilder();
        for (int i = 0; i < out.length(); i++) s.append(i == 0 ? "" : " ").append(out.optJSONObject(i).optString("k"));
        return s.toString();
    }

    @Test
    public void eachServerHearsEveryDragOnItsDisplays() throws Exception {
        long from = drags.last();
        happens("started", 0);
        happens("started-elsewhere", 7);
        happens("dropped", 0);
        assertEquals("started dropped", hears("one", SCREEN, from));
        assertEquals("started dropped", hears("two", SCREEN, from));
        long one = heard;
        assertEquals("", hears("one", SCREEN, one));
        happens("ended", 0);
        assertEquals("ended", hears("one", SCREEN, one));
        assertEquals("ended", hears("two", SCREEN, one));
    }

    @Test
    public void aServerFromBeforeTheNumbersHearsEachOnce_andTakesNoneFromAnother() throws Exception {
        long from = drags.last();
        hears("", null, -1);
        happens("started", 5);
        assertEquals("started", hears("", null, -1));
        assertEquals("", hears("", null, -1));
        assertEquals("started", hears("two", Collections.singleton(5), from));
    }

    @Test
    public void thePixelStaysForTheOtherServer() {
        assertNull(drags.watch(0, 360, 725, "one"));
        assertNull(drags.watch(0, 360, 725, "two"));
        drags.unwatch(0, "one");
        assertEquals("[0]", drags.watching().toString());
        drags.unwatch(0, "two");
        assertEquals("[]", drags.watching().toString());
    }

    @Test
    public void aServerThatDiedKeepsNoPixel() {
        assertNull(drags.watch(0, 360, 725, "died"));
        assertNull(drags.watch(0, 360, 725, "lives"));
        for (int s = 0; s < 40; s += 10) {
            ShadowLooper.idleMainLooper(10, TimeUnit.SECONDS);
            hears("lives", SCREEN, drags.last());
        }
        assertEquals("[0]", drags.watching().toString());
        drags.unwatch(0, "lives");
        assertEquals("[]", drags.watching().toString());

        // And with nobody left to unwatch, it goes by itself.
        assertNull(drags.watch(0, 360, 725, "died"));
        ShadowLooper.idleMainLooper(2 * PcDrags.SILENT_MS + 1000, TimeUnit.MILLISECONDS);
        assertTrue(drags.watching().toString(), drags.watching().length() == 0);
    }
}
