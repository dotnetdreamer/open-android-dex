package com.ccrstech.openandroiddex.launcher;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.content.Context;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

import java.util.Arrays;
import java.util.Collections;

/**
 * The third kind of Linux, a screen with Messages alone on it: how it is chosen,
 * what the scripts are told, when there is a setup run to make for it, and the
 * ways between it and one with a desktop.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34)
public class LinuxSmallTest {

    private Context app;
    private FakeLinux linux;

    @Before
    public void phone() {
        app = RuntimeEnvironment.getApplication();
        linux = new FakeLinux(app);
    }

    private String session() {
        return Linux.scriptEnv(app).get("LINUX_DESKTOP") + " " + Linux.scriptEnv(app).get("LINUX_SESSION");
    }

    @Test
    public void itIsChosenOnAPhoneWithoutLinux_andTheScriptsAreTold() {
        assertTrue(Linux.selectSmall(app));
        assertEquals("none\nvoid\nsmall", linux.choice());
        assertTrue(Linux.small(app));
        assertFalse("it has a screen", Linux.headless(app));
        assertEquals(LinuxDistro.VOID, LinuxDistro.selected(app));
        assertEquals("1 small", session());
        assertEquals("none", Linux.scriptEnv(app).get("LINUX_APPS"));
        assertTrue("there is a setup to run", Linux.needsProvision(app));
        linux.ready();
        assertTrue(Linux.builtSmall(app));
        assertFalse("and nothing more to do", Linux.needsProvision(app));
    }

    @Test
    public void everyOtherKind_isToldAsBefore() {
        linux.chosen("void", true);
        assertEquals("1 full", session());
        linux.chosen("alpine", false);
        assertEquals("0 full", session());
        assertTrue(Linux.clearSelection(app));
        assertEquals("1 full", session());
    }

    @Test
    public void aLinuxWithADesktop_neverBecomesASmallOne() {
        linux.chosen("void", true);
        linux.ready();
        assertFalse(Linux.selectSmall(app));
        assertEquals("none\nvoid", linux.choice());
        assertFalse(Linux.leaveDesktopOut(app));
        linux.chosen("ubuntu", true);
        assertFalse(Linux.selectSmall(app));
        linux.chosen("void", false);
        assertFalse("nor does one without a screen", Linux.selectSmall(app));
    }

    @Test
    public void appsHaveNoPlaceInIt() {
        assertTrue(Linux.selectSmall(app));
        linux.ready();
        assertTrue(Linux.setApps(app, Arrays.asList("git", "firefox")));
        assertEquals("none\nvoid\nsmall", linux.choice());
        assertFalse("so there is no run for them", Linux.needsProvision(app));
    }

    @Test
    public void aDesktopIsAdded_byARunThatSaysFull_andUntilThenItIsWhatItWas() {
        assertTrue(Linux.selectSmall(app));
        linux.ready();
        assertTrue(Linux.addDesktop(app));
        assertEquals("none\nvoid", linux.choice());
        assertEquals("1 full", session());
        assertTrue(Linux.addingDesktop(app));
        assertTrue("what starts is still the small one", Linux.builtSmall(app));
        assertTrue(Linux.needsProvision(app));
        linux.ready();
        assertFalse(Linux.builtSmall(app));
        assertFalse(Linux.addingDesktop(app));
        assertFalse(Linux.needsProvision(app));
        assertFalse("there is no way back", Linux.selectSmall(app));
    }

    @Test
    public void aDesktopThatDidNotCome_isLeftOutAgain() {
        assertTrue(Linux.selectSmall(app));
        linux.ready();
        assertTrue(Linux.addDesktop(app));
        linux.phase("error", 50, "installing-desktop");
        assertTrue(LinuxService.skipStep(app, "desktop"));
        assertEquals("none\nvoid\nsmall", linux.choice());
        assertEquals("1 small", session());
        assertTrue("a short run sets it right", Linux.needsProvision(app));
        linux.ready();
        assertFalse(Linux.needsProvision(app));
        assertTrue(Linux.builtSmall(app));
    }

    @Test
    public void aFullLinuxAsksForNoRun_becauseOfTheNewKind() {
        linux.chosen("void", true);
        linux.ready();
        assertFalse(Linux.needsProvision(app));
        assertTrue(Linux.select(app, LinuxDistro.VOID, false, Collections.<String>emptyList()));
        assertFalse(Linux.needsProvision(app));
    }
}
