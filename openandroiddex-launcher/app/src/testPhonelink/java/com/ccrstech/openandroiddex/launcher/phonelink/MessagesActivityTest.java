package com.ccrstech.openandroiddex.launcher.phonelink;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertTrue;
import static com.ccrstech.openandroiddex.launcher.FakeHelper.until;
import static org.robolectric.Shadows.shadowOf;

import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;

import com.ccrstech.openandroiddex.launcher.FakeLinux;
import com.ccrstech.openandroiddex.launcher.FakeNet;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.util.ReflectionHelpers;

import java.util.Arrays;

/**
 * Messages in the phone's own list of apps: there from the day it is in Linux until the
 * texts are turned off, never gone for a moment in between, and a tap on it opens the
 * window that shows Linux.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34)
public class MessagesActivityTest {

    private static final String LINUX = "com.ccrstech.openandroiddex.launcher.LinuxActivity";

    private Context app;
    private FakeLinux linux;
    private LinkFiles files;
    private LinkSetup setup;

    @Before
    public void phone() {
        app = RuntimeEnvironment.getApplication();
        linux = new FakeLinux(app);
        files = LinkFiles.of(app);
        setup = new LinkSetup(app, new LinkGuest(app, new CarriedFiles()));
        new FakeNet(app).wifi("home", true);
    }

    @After
    public void end() throws Exception {
        linux.close();
    }

    /** What the phone's own launcher asks, and whether Messages is in the answer. */
    private boolean listed() {
        Intent asked = new Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER).setPackage(app.getPackageName());
        for (ResolveInfo one : app.getPackageManager().queryIntentActivities(asked, 0)) {
            if (one.activityInfo.name.equals(MessagesActivity.class.getName())) {
                assertEquals("Messages", one.loadLabel(app.getPackageManager()).toString());
                return true;
            }
        }
        return false;
    }

    private void on() throws Exception {
        setup.on(false);
        linux.ready();
        setup.ended();
    }

    @Test
    public void theIcon_isThereFromTheDayMessagesIsIn_untilTheTextsAreOff() throws Exception {
        assertFalse("nobody has asked for it", listed());
        setup.on(false);
        assertFalse("there is nothing to open yet", listed());
        linux.ready();
        setup.ended();
        assertTrue(listed());
        setup.off();
        assertFalse(listed());
    }

    @Test
    public void aPhoneThatHadTheTextsBeforeTheIcon_getsIt_withTheUpdate() throws Exception {
        on();
        MessagesActivity.inLine(app, false);
        assertFalse(listed());
        setup.resume("an update of the app");
        assertTrue(listed());
    }

    /** Gone for a moment, it would have lost its place on the person's home screen. */
    @Test
    public void withHalfOfItThere_theIconStays() throws Exception {
        on();
        assertTrue(linux.in("usr/local/lib/oadx-phone/oadx-phone").delete());
        ReflectionHelpers.callInstanceMethod(setup, "icon");
        assertTrue(listed());
    }

    @Test
    public void linuxUninstalledOnThePhone_takesTheIconAlong() throws Exception {
        on();
        linux.wiped();
        setup.removed();
        assertFalse(listed());
    }

    /** Every launcher on the phone reads its list again after a change, so nothing is changed without a reason. */
    @Test
    public void whatIsAsItShouldBe_isNotTouched() {
        ComponentName icon = new ComponentName(app, MessagesActivity.class);
        PackageManager phone = app.getPackageManager();
        MessagesActivity.inLine(app, false);
        assertEquals(PackageManager.COMPONENT_ENABLED_STATE_DEFAULT, phone.getComponentEnabledSetting(icon));
        MessagesActivity.inLine(app, true);
        assertEquals(PackageManager.COMPONENT_ENABLED_STATE_ENABLED, phone.getComponentEnabledSetting(icon));
        MessagesActivity.inLine(app, true);
        assertEquals("the app that is running is not ended for it", PackageManager.DONT_KILL_APP,
                shadowOf(phone).getComponentEnabledSettingFlags(icon));
    }

    @Test
    public void aTap_opensTheWindowThatShowsLinux_withMessagesInFront() throws Exception {
        on();
        linux.asked();
        MessagesActivity tapped = Robolectric.buildActivity(MessagesActivity.class).create().get();
        Intent opened = shadowOf(tapped).getNextStartedActivity();
        assertNotNull("nothing was opened", opened);
        assertEquals(LINUX, opened.getComponent().getClassName());
        assertTrue("nothing of it stays", tapped.isFinishing());
        until("Messages is to come to the front there", () -> files.has(LinkFiles.OPEN));
        assertEquals("Linux is started by the window, at the window's size", Arrays.asList(), linux.asked());
    }
}
