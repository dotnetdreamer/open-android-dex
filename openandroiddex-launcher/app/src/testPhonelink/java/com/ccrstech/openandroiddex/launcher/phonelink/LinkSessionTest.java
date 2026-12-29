package com.ccrstech.openandroiddex.launcher.phonelink;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.content.Context;

import com.ccrstech.openandroiddex.launcher.FakeLinux;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

/** What can be told of a session without a phone: the sockets and signals are Android's. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34)
public class LinkSessionTest {

    @Test
    public void aProgramOfTheDesktop_isKnownByItsScreen() {
        assertTrue(LinkSession.isOnDesktop("HOME=/root\0DISPLAY=:1\0LANG=C\0"));
        assertTrue("as XFCE's session gives it on", LinkSession.isOnDesktop("DISPLAY=:1.0\0HOME=/root\0"));
        assertTrue("not told", LinkSession.isOnDesktop(""));
    }

    @Test
    public void aProgramInAWindowOfItsOwn_isNotOnTheDesktop() {
        assertFalse(LinkSession.isOnDesktop("DISPLAY=:2\0HOME=/root\0"));
        assertFalse(LinkSession.isOnDesktop("DISPLAY=:2.0\0"));
        assertFalse(LinkSession.isOnDesktop("DISPLAY=:10\0"));
    }

    @Test
    public void aProgramThatKeepsEnding_isStartedAgainAfterLongerAndLonger_andNeverGivenUp() {
        assertEquals("the first time it may only make room for its next version", 5_000, LinkSession.pause(0));
        int[] minutes = {1, 2, 5, 10, 30, 30, 30};
        for (int i = 0; i < minutes.length; i++) assertEquals(minutes[i] * 60_000L, LinkSession.pause(i + 1));
        assertEquals(30 * 60_000L, LinkSession.pause(1000));
    }

    @Test
    public void onlyWhoLooksAtTheScreenOfASmallLinux_seesNothingWithoutIt() {
        Context app = RuntimeEnvironment.getApplication();
        FakeLinux linux = new FakeLinux(app);
        LinkFiles files = LinkFiles.of(app);
        linux.chosenSmall();
        linux.ready();
        assertFalse("nobody looks", LinkSession.onlyThingToSee(app));
        for (String where : new String[]{"phone", "computer"}) {
            files.write(LinkFiles.SCREEN, where);
            assertTrue(where, LinkSession.onlyThingToSee(app));
        }
        linux.chosen("void", true);
        linux.ready();
        assertFalse("there is a whole desktop", LinkSession.onlyThingToSee(app));
    }
}
