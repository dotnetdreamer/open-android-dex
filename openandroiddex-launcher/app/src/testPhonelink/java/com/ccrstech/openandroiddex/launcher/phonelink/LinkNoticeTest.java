package com.ccrstech.openandroiddex.launcher.phonelink;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.app.Application;
import android.app.Notification;
import android.app.NotificationManager;
import android.content.Intent;
import android.provider.Settings;
import android.service.notification.StatusBarNotification;

import com.ccrstech.openandroiddex.launcher.R;

import org.json.JSONException;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

import java.util.concurrent.TimeUnit;

/** What the phone itself says when no text has been able to reach Linux for hours. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34)
public class LinkNoticeTest {

    private final Application app = RuntimeEnvironment.getApplication();
    private final LinkFiles files = LinkFiles.of(app);
    private final NotificationManager nm = app.getSystemService(NotificationManager.class);

    @Before
    public void noticesAreAllowed() {
        shadowOf(nm).setNotificationsEnabled(true);
    }

    private Notification notice() {
        StatusBarNotification[] all = nm.getActiveNotifications();
        assertTrue("one at a time", all.length <= 1);
        return all.length == 0 ? null : all[0].getNotification();
    }

    private String says() {
        Notification n = notice();
        return n == null ? "" : n.extras.getString(Notification.EXTRA_TEXT);
    }

    /** The way to Linux has been shut for so long. */
    private void shutForHours(int hours) throws JSONException {
        files.write(LinkFiles.SILENT, files.json(LinkFiles.SILENT)
                .put("since", System.currentTimeMillis() - TimeUnit.HOURS.toMillis(hours)).toString());
    }

    @Test
    public void afterSomeHours_itSaysWhatHelps_andItGoesWhenTheWayIsOpen() throws JSONException {
        LinkNotice.look(app, LinkKeeper.WIFI);
        assertEquals("a router may only be starting again", "", says());
        shutForHours(2);
        LinkNotice.look(app, LinkKeeper.WIFI);
        assertEquals("", says());
        shutForHours(4);
        LinkNotice.look(app, LinkKeeper.WIFI);
        assertEquals(app.getString(R.string.pl_notice_wifi), says());
        LinkNotice.look(app, LinkKeeper.ASK);
        assertEquals("something else is in the way now", app.getString(R.string.pl_notice_ask), says());
        new LinkPhone(app).stands(LinkKeeper.READY, null);
        assertEquals("", says());
        LinkNotice.look(app, LinkKeeper.PC);
        assertEquals("and the hours are counted from the beginning", "", says());
    }

    @Test
    public void whatAPersonHasWipedAway_isNotSaidAgain() throws JSONException {
        LinkNotice.look(app, LinkNotice.CLOSED);
        shutForHours(4);
        LinkNotice.look(app, LinkNotice.CLOSED);
        assertEquals(app.getString(R.string.pl_notice_linux), says());
        nm.cancelAll();
        LinkNotice.look(app, LinkNotice.CLOSED);
        assertEquals("", says());
    }

    @Test
    public void aRestartTakesItAway_soThenItIsSaidAgain() throws JSONException {
        LinkNotice.back(app);
        assertFalse("nothing was in the way", files.has(LinkFiles.SILENT));
        LinkNotice.look(app, LinkKeeper.PC);
        shutForHours(4);
        LinkNotice.look(app, LinkKeeper.PC);
        nm.cancelAll();
        LinkNotice.back(app);
        LinkNotice.look(app, LinkKeeper.PC);
        assertEquals("and at once", app.getString(R.string.pl_notice_pc), says());
    }

    @Test
    public void whereNobodyExpectsTexts_nothingIsSaid() throws JSONException {
        LinkNotice.look(app, LinkKeeper.PC);
        shutForHours(4);
        LinkNotice.look(app, null);
        assertEquals("", says());
        assertFalse(files.has(LinkFiles.SILENT));
    }

    @Test
    public void whereItMayNotSpeak_itSaysItAsSoonAsItMay() throws JSONException {
        shadowOf(nm).setNotificationsEnabled(false);
        LinkNotice.look(app, LinkKeeper.PC);
        shutForHours(4);
        LinkNotice.look(app, LinkKeeper.PC);
        assertEquals("", says());
        shadowOf(nm).setNotificationsEnabled(true);
        LinkNotice.look(app, LinkKeeper.PC);
        assertEquals(app.getString(R.string.pl_notice_pc), says());
    }

    @Test
    public void aTap_leadsToTheOneThingThatHelps() throws JSONException {
        String[][] ways = {{LinkKeeper.WIFI, Settings.ACTION_WIFI_SETTINGS},
                {LinkKeeper.DEV_OFF, Settings.ACTION_APPLICATION_DEVELOPMENT_SETTINGS},
                {LinkKeeper.ASK, LinkNotice.Again.class.getName()},
                {LinkKeeper.PC, "LinuxAppActivity"}, {LinkNotice.ENDED, "LinuxAppActivity"}, {LinkNotice.CLOSED, "LinuxAppActivity"}};
        LinkNotice.look(app, LinkKeeper.WIFI);
        shutForHours(4);
        for (String[] way : ways) {
            LinkNotice.look(app, way[0]);
            Intent tap = shadowOf(notice().contentIntent).getSavedIntent();
            String to = tap.getComponent() == null ? tap.getAction() : tap.getComponent().getClassName();
            assertTrue(way[0] + " leads to " + to, to.endsWith(way[1]));
        }
    }
}
