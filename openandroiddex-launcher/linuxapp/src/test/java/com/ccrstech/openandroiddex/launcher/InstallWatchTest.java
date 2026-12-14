package com.ccrstech.openandroiddex.launcher;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import org.junit.Test;

/**
 * When an install window asks for the install again. Android killed the
 * {@code :linux} process in the middle of a Void install on a 2 GB Redmi 9A
 * (2026-12-13) and the window showed the last step for 28 minutes.
 */
public class InstallWatchTest {
    private static final long G = InstallWatch.GRACE_MS;
    private static final long R = InstallWatch.RETRY_MS;

    @Test
    public void noInstall_neverAsks() {
        InstallWatch w = new InstallWatch();
        for (long t = 0; t < 10 * R; t += 1000) assertFalse(w.shouldAsk(false, false, t));
    }

    @Test
    public void installWithLinuxAlive_neverAsks() {
        InstallWatch w = new InstallWatch();
        for (long t = 0; t < 10 * R; t += 1000) assertFalse(w.shouldAsk(true, true, t));
    }

    @Test
    public void linuxGone_asksAfterTheGraceThenOnTheCooldown() {
        InstallWatch w = new InstallWatch();
        long t0 = 50_000;
        assertFalse("first sight", w.shouldAsk(true, false, t0));
        assertFalse("inside the grace", w.shouldAsk(true, false, t0 + G - 1));
        assertTrue("the grace is over", w.shouldAsk(true, false, t0 + G));
        assertFalse("asked just now", w.shouldAsk(true, false, t0 + G + 1000));
        assertFalse("inside the cooldown", w.shouldAsk(true, false, t0 + G + R - 1));
        assertTrue("the cooldown is over", w.shouldAsk(true, false, t0 + G + R));
    }

    @Test
    public void linuxBackThenGoneAgain_startsANewGraceAndKeepsTheCooldown() {
        InstallWatch w = new InstallWatch();
        assertFalse(w.shouldAsk(true, false, 0));
        assertTrue(w.shouldAsk(true, false, G));
        // The ask brought :linux up, and Android took it again.
        assertFalse(w.shouldAsk(true, true, G + 2000));
        assertFalse("first sight again", w.shouldAsk(true, false, G + 3000));
        assertFalse("a new grace", w.shouldAsk(true, false, G + 3000 + G - 1));
        // The grace is over, but the last ask is not a cooldown old yet.
        assertFalse(w.shouldAsk(true, false, G + 3000 + G));
        assertTrue(w.shouldAsk(true, false, G + R));
    }

    @Test
    public void installEndsWhileLinuxIsGone_resetsTheGrace() {
        InstallWatch w = new InstallWatch();
        assertFalse(w.shouldAsk(true, false, 0));
        // An error or ready came in: no install to ask for.
        assertFalse(w.shouldAsk(false, false, G));
        assertFalse("a new install starts a new grace", w.shouldAsk(true, false, G + 1000));
        assertFalse(w.shouldAsk(true, false, G + 1000 + G - 1));
        assertTrue(w.shouldAsk(true, false, G + 1000 + G));
    }
}
