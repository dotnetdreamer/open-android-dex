package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import org.junit.Test;

/** An outbox after hours away goes out without Android asking at the phone about it. */
public class PaceTest {

    private static final long NOW = 1_800_000_000_000L;
    /** Android's minute, and the two seconds Pace adds to it. */
    private static final long MINUTE_MS = 62_000;

    private final Pace p = new Pace(null, null);

    @Test
    public void neverMoreThanAndroidAllowsInAMinute() {
        long now = NOW;
        int sent = 0;
        long[] at = new long[200];
        while (sent < 200) {
            long w = p.wait(1, now);
            if (w == 0) {
                p.went(1, now);
                at[sent++] = now;
                now += 50;
            } else {
                now += w;
            }
        }
        for (int i = 30; i < 200; i++) assertTrue("30 within a minute", at[i] - at[i - 30] > 60_000);
    }

    @Test
    public void theWaitIsLongEnoughAndNoLonger() {
        p.went(20, NOW);
        p.went(5, NOW + 10_000);
        assertEquals(0, p.wait(2, NOW + 20_000));
        assertEquals(MINUTE_MS - 20_000, p.wait(3, NOW + 20_000));
        assertEquals(0, p.wait(3, NOW + MINUTE_MS));
        // 25 parts do not fit beside the 5 either.
        assertEquals(MINUTE_MS - 10_000, p.wait(25, NOW + 20_000));
    }

    @Test
    public void aLongOneGoesWhenNothingElseWent() {
        assertEquals(0, p.wait(40, NOW));
    }

    @Test
    public void aMakerCountsOtherwise() {
        Pace ten = new Pace("10", "120000");
        ten.went(9, NOW);
        assertEquals(122_000, ten.wait(1, NOW));
        Pace nonsense = new Pace("-1", "soon");
        nonsense.went(27, NOW);
        assertEquals(MINUTE_MS, nonsense.wait(1, NOW));
    }

    @Test
    public void aClockSetBackBlocksNothing() {
        p.went(27, NOW + 86_400_000L);
        assertEquals(0, p.wait(1, NOW));
    }
}
