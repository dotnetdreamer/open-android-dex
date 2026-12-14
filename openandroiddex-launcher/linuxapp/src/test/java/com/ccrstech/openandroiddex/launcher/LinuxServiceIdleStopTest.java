package com.ccrstech.openandroiddex.launcher;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.app.Application;
import android.content.Intent;
import android.os.Looper;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.android.controller.ServiceController;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.LooperMode;

import java.lang.reflect.Field;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.Executor;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * LinuxService must not stop itself while a start it has already seen still
 * has work waiting on its io thread. On an N55 (Android 16) the first
 * desktop's START came while an install was finishing: the install's last
 * idleStop stopped the service, the queued desktop start ran anyway, and with
 * nothing in the foreground Android froze the process and the desktop with it.
 *
 * <p>Here io is held while two starts arrive in that order: one whose work
 * ends in idleStop, then the desktop's START. Robolectric says yes to every
 * stopSelfResult, whatever the id, so this checks when the service asked to
 * stop, not what Android would have answered.
 */
@RunWith(RobolectricTestRunner.class)
@LooperMode(LooperMode.Mode.PAUSED)
@Config(sdk = 34,
        shadows = {BrowserDisplayShadow.class, BrowserGpuShadow.class, BrowserAddressShadow.class},
        instrumentedPackages = {"com.ccrstech.openandroiddex.launcher"})
public class LinuxServiceIdleStopTest {

    @Before
    public void phone() {
        BrowserTestKit.phone();
    }

    @Test
    public void aQueuedStart_keepsTheServiceUp_untilItsWorkHasRun() throws Exception {
        Application app = RuntimeEnvironment.getApplication();
        ServiceController<LinuxService> c = Robolectric.buildService(LinuxService.class).create();
        LinuxService svc = c.get();
        Executor io = io(svc);

        // Stands in for an install's last moments: io is busy.
        CountDownLatch release = new CountDownLatch(1);
        io.execute(() -> await(release));

        // Closing a Linux app window: its work ends in idleStop. Then the
        // desktop's START, whose work waits behind it.
        c.withIntent(new Intent(app, LinuxService.class)
                .setAction(LinuxService.ACTION_WIN_STOP)).startCommand(0, 1);
        c.withIntent(new Intent(app, LinuxService.class)
                .setAction(LinuxService.ACTION_START)).startCommand(0, 2);

        AtomicBoolean stoppedEarly = new AtomicBoolean();
        CountDownLatch probed = new CountDownLatch(1);
        io.execute(() -> {
            stoppedEarly.set(shadowOf(svc).isStoppedBySelf());
            probed.countDown();
        });

        release.countDown();
        assertTrue("io never got to the probe", probed.await(10, TimeUnit.SECONDS));
        assertFalse("stopped while the desktop's START still waited on io", stoppedEarly.get());

        // With that work done and nothing else running, the service still goes.
        for (int i = 0; i < 100 && !shadowOf(svc).isStoppedBySelf(); i++) {
            shadowOf(Looper.getMainLooper()).idle();
            Thread.sleep(20);
        }
        assertTrue("never stopped once the work had run", shadowOf(svc).isStoppedBySelf());
        assertEquals("stopped on the newest start", 2, shadowOf(svc).getStopSelfResultId());
        c.destroy();
    }

    @Test
    public void withNothingQueued_itStillStops() throws Exception {
        // Nothing is put on io here: anything queued would itself be work
        // the service waits for.
        Application app = RuntimeEnvironment.getApplication();
        ServiceController<LinuxService> c = Robolectric.buildService(LinuxService.class).create();
        LinuxService svc = c.get();

        c.withIntent(new Intent(app, LinuxService.class)
                .setAction(LinuxService.ACTION_WIN_STOP)).startCommand(0, 1);

        for (int i = 0; i < 100 && !shadowOf(svc).isStoppedBySelf(); i++) {
            shadowOf(Looper.getMainLooper()).idle();
            Thread.sleep(20);
        }
        assertTrue("an idle service with nothing queued did not stop", shadowOf(svc).isStoppedBySelf());
        assertEquals(1, shadowOf(svc).getStopSelfResultId());
        c.destroy();
    }

    private static Executor io(LinuxService svc) throws Exception {
        Field f = LinuxService.class.getDeclaredField("io");
        f.setAccessible(true);
        return (Executor) f.get(svc);
    }

    private static void await(CountDownLatch latch) {
        try {
            latch.await(30, TimeUnit.SECONDS);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
    }
}
