package com.ccrstech.openandroiddex.launcher;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.content.Context;
import android.content.Intent;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.android.controller.ServiceController;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.Implementation;
import org.robolectric.annotation.Implements;
import org.robolectric.annotation.LooperMode;
import org.robolectric.shadows.ShadowService;
import org.robolectric.util.ReflectionHelpers;
import org.robolectric.util.ReflectionHelpers.ClassParameter;

import java.io.File;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.List;
import java.util.Map;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.function.BooleanSupplier;

/**
 * What LinuxService does for a small Linux and what it leaves out, when it starts one,
 * brings a desktop into it, and takes it off the phone.
 *
 * <p>There is no phone's shell here, so a session comes as far as the moment in which
 * its script would be started. What is asked of the rest of the app before that is
 * written down by the shadows below; one that runs is a process that only says so.
 */
@RunWith(RobolectricTestRunner.class)
@LooperMode(LooperMode.Mode.PAUSED)
@Config(sdk = 34,
        shadows = {DeskDisplayShadow.class, LinuxSmallSessionTest.Service.class, LinuxSmallSessionTest.Chip.class,
                LinuxSmallSessionTest.Sound.class, LinuxSmallSessionTest.Apps.class,
                LinuxSmallSessionTest.Picture.class},
        instrumentedPackages = {"com.ccrstech.openandroiddex.launcher"})
public class LinuxSmallSessionTest {

    /** What was asked for, in this order: "chip", "sound", "apps", "setup". */
    private static final List<String> asked = new CopyOnWriteArrayList<>();
    /** What a run of the setup leaves behind. */
    private static Runnable setup;
    /** When a session with a desktop was about to start: another one had just gone for it, as a computer's window is told. */
    private static boolean anew;

    /** A file written over another in one step, as on a phone, and a setup that is at its end at once. */
    @Implements(value = LinuxService.class, isInAndroidSdk = false)
    public static class Service extends ShadowService {
        @Implementation
        protected static void writeFile(File f, String text) {
            try {
                Files.write(f.toPath(), text.getBytes(StandardCharsets.UTF_8));
            } catch (java.io.IOException e) {
                throw new AssertionError(e);
            }
        }

        @Implementation
        protected int runSetup() {
            asked.add("setup");
            setup.run();
            return 0;
        }
    }

    @Implements(value = LinuxGpu.class, isInAndroidSdk = false)
    public static class Chip {
        @Implementation
        protected static void env(Context ctx, Map<String, String> env) {
            asked.add("chip");
        }
    }

    @Implements(value = LinuxAudio.class, isInAndroidSdk = false)
    public static class Sound {
        @Implementation
        protected static void start(int port) {
            asked.add("sound");
        }
    }

    @Implements(value = LinuxAppsLink.class, isInAndroidSdk = false)
    public static class Apps {
        @Implementation
        protected void hold() {
            asked.add("apps");
            anew = Picture.service.startsAnew() && Picture.service.startsItself();
        }
    }

    /** The picture of the desktop for a computer's window: what the service says to that is asked here. */
    @Implements(value = LinuxStream.class, isInAndroidSdk = false)
    public static class Picture {
        static LinuxStream.Host service;

        @Implementation
        protected static void start(Context ctx, LinuxStream.Host host) {
            service = host;
        }
    }

    /** A session that runs, until it is told to end. */
    private static final class Running extends Process {
        volatile boolean ended;

        @Override
        public OutputStream getOutputStream() {
            return OutputStream.nullOutputStream();
        }

        @Override
        public InputStream getInputStream() {
            return InputStream.nullInputStream();
        }

        @Override
        public InputStream getErrorStream() {
            return InputStream.nullInputStream();
        }

        @Override
        public int waitFor() {
            return 0;
        }

        @Override
        public int exitValue() {
            if (!ended) throw new IllegalThreadStateException();
            return 0;
        }

        @Override
        public void destroy() {
            ended = true;
        }
    }

    private Application app;
    private FakeLinux linux;
    private ServiceController<LinuxService> controller;
    private LinuxService service;

    @Before
    public void phone() throws Exception {
        DeskTestKit.phone();
        app = RuntimeEnvironment.getApplication();
        linux = new FakeLinux(app);
        asked.clear();
        setup = linux::ready;
        // Of the test before this one.
        ReflectionHelpers.setStaticField(Class.forName(PhoneLinkHost.class.getPackage().getName()
                + ".phonelink.LinkSession"), "one", null);
        ReflectionHelpers.setStaticField(LinuxService.class, "liveRuntime", null);
        controller = Robolectric.buildService(LinuxService.class).create();
        service = controller.get();
    }

    @After
    public void quiet() throws Exception {
        controller.destroy();
        linux.close();
    }

    private void small() {
        linux.chosenSmall();
        linux.ready();
        linux.texts(true);
    }

    private void full() {
        linux.chosen("void", true);
        linux.ready();
    }

    private void start(String action) throws Exception {
        service.onStartCommand(new Intent(app, LinuxService.class).setAction(action), 0, 1);
        worked();
    }

    /** All that the service has to do by now is done: one thing after the other, on a thread of its own. */
    private void worked() throws Exception {
        java.util.concurrent.ExecutorService io = ReflectionHelpers.getField(service, "io");
        assertTrue("it hangs", until(io.submit(() -> { })::isDone));
    }

    /** Long enough for a computer that is busy with everything else as well. */
    private static boolean until(BooleanSupplier what) throws Exception {
        for (long end = System.nanoTime() + 60_000_000_000L; System.nanoTime() < end; Thread.sleep(20)) {
            DeskTestKit.settle(0);
            if (what.getAsBoolean()) return true;
        }
        return false;
    }

    /** A session was as good as started: this is written right before its script is. */
    private boolean begun() {
        return new File(linux.root, "geometry").delete();
    }

    private Running runs() {
        Running session = new Running();
        ReflectionHelpers.setField(service, "runtimeProc", session);
        ReflectionHelpers.setStaticField(LinuxService.class, "liveRuntime", session);
        ReflectionHelpers.setField(service, "runtimeSpawnedAt", android.os.SystemClock.elapsedRealtime());
        ReflectionHelpers.setField(service, "runtimeUp", true);
        return session;
    }

    private File texts(String name) {
        return new File(app.getFilesDir(), "phonelink/" + name);
    }

    private static final String OURS = "root/.local/share/oadx-phone/";

    // ── a session ──

    @Test
    public void itStartsWithoutWhatItHasNoUseFor() throws Exception {
        small();
        start(LinuxService.ACTION_START);
        assertTrue("it was not started", begun());
        assertEquals("no chip, and no process for other programs", List.of(), asked);
        assertTrue("Messages is in it", linux.in("usr/local/bin/oadx-messages").isFile());

        full();
        start(LinuxService.ACTION_START);
        assertTrue(begun());
        assertEquals("one with a desktop has all of it, as before", List.of("apps", "chip"), asked);
    }

    @Test
    public void nobodyListensForASoundThatNeverComes() throws Exception {
        small();
        runs();
        start(LinuxService.ACTION_START);
        assertFalse("it runs already", begun());
        assertEquals(List.of(), asked);
        full();
        start(LinuxService.ACTION_START);
        assertEquals(List.of("sound"), asked);
    }

    @Test
    public void withoutItsProgram_thereIsNoSession_whoeverAsks() throws Exception {
        small();
        linux.texts(false);
        start(LinuxService.ACTION_START);
        assertFalse("a window", begun());
        start(LinuxService.ACTION_BOOT_START);
        assertFalse("the phone's own start", begun());
        assertFalse(linux.in("usr/local/bin/oadx-messages").exists());
    }

    /** The script says 0 for a person who logs out. In a small Linux nobody can. */
    @Test
    public void oneThatEndsByItself_isBroughtBack() throws Exception {
        small();
        PhoneLinkHook.sessionStarting(service, LinuxAppsLink.DESKTOP);
        assertTrue("one that would be missed", texts("session").isFile());
        endsWith0(runs());
        assertTrue("it still is", texts("session").isFile());
        assertTrue("so it is started again", linux.asked().contains(FakeLinux.DESKTOP));

        full();
        PhoneLinkHook.sessionStarting(service, LinuxAppsLink.DESKTOP);
        endsWith0(runs());
        assertFalse("that was a person", texts("session").exists());
        assertFalse(linux.asked().contains(FakeLinux.DESKTOP));
    }

    /** Off leaves a Linux with a person's things in it on the phone, and Messages has filled its screen. */
    @Test
    public void aScreenWithNothingLeftOnIt_isClosed() throws Exception {
        small();
        PhoneLinkHook.sessionStarting(service, LinuxAppsLink.DESKTOP);
        lookedAt();
        assertFalse("there is something on it", linux.asked().contains(FakeLinux.STOP));
        linux.texts(false);
        lookedAt();
        assertTrue(linux.asked().contains(FakeLinux.STOP));
        PhoneLinkHook.sessionEnded(service, LinuxAppsLink.DESKTOP, true);
        lookedAt();

        full();
        linux.texts(true);
        PhoneLinkHook.sessionStarting(service, LinuxAppsLink.DESKTOP);
        lookedAt();
        linux.texts(false);
        lookedAt();
        assertFalse("a desktop is worth looking at without Messages", linux.asked().contains(FakeLinux.STOP));
    }

    /** What a change of the switch brings about while a session runs, on the two threads it is done on. */
    private void lookedAt() throws Exception {
        String there = PhoneLinkHost.class.getPackage().getName() + ".phonelink.";
        Object session = ReflectionHelpers.getStaticField(Class.forName(there + "LinkSession"), "one");
        android.os.Handler handler = ReflectionHelpers.getField(session, "handler");
        java.util.concurrent.CountDownLatch looked = new java.util.concurrent.CountDownLatch(1);
        handler.post(() -> ReflectionHelpers.callInstanceMethod(session, "look"));
        handler.post(looked::countDown);
        assertTrue("it hangs", until(() -> looked.getCount() == 0));
        java.util.concurrent.ExecutorService later = ReflectionHelpers.getStaticField(Class.forName(there + "PhoneLink"), "LATER");
        assertTrue("it hangs", until(later.submit(() -> { })::isDone));
    }

    private void endsWith0(Running session) throws Exception {
        Files.write(Linux.rtExit(app).toPath(), "0\n".getBytes(StandardCharsets.UTF_8));
        ReflectionHelpers.callInstanceMethod(service, "runtimeEnded",
                ClassParameter.from(Process.class, session), ClassParameter.from(int.class, 0));
    }

    // ── the first one, after the setup ──

    /** "Turn on" was pressed on a phone without Linux, and the image is unpacked: nothing is fetched here. */
    private void inTheSetup() {
        linux.chosenSmall();
        linux.texts(true);
        linux.unpacked();
    }

    /** Every start that was asked for reaches the service, one after the other: how many sessions come of them. */
    private int sessions(int starts) throws Exception {
        int begun = 0;
        for (int i = 0; i < starts; i++) {
            start(LinuxService.ACTION_BOOT_START);
            if (!begun()) continue;
            begun++;
            // No script runs here, and one that does not start is asked for again.
            runs();
            linux.asked();
        }
        return begun;
    }

    /** The phone starts Linux itself, and in the same second the computer wants Messages to the front. */
    @Test
    public void atTheEndOfTheSetup_twoStartsAreOneSession() throws Exception {
        inTheSetup();
        start(LinuxService.ACTION_PROVISION);
        assertEquals(List.of("setup"), asked);
        assertEquals("nobody has looked at it", List.of(FakeLinux.DESKTOP), linux.asked());
        assertEquals(1, sessions(2));
    }

    @Test
    public void andSoAreThey_whenTheComputerIsTheFirst() throws Exception {
        inTheSetup();
        setup = () -> {
            linux.ready();
            // It asks while the service is still at the end of that run, and waits its turn.
            android.os.Handler main = new android.os.Handler(android.os.Looper.getMainLooper());
            java.util.concurrent.CountDownLatch heard = new java.util.concurrent.CountDownLatch(1);
            main.post(() -> {
                service.onStartCommand(new Intent(app, LinuxService.class).setAction(LinuxService.ACTION_BOOT_START), 0, 2);
                heard.countDown();
            });
            try {
                if (!heard.await(60, java.util.concurrent.TimeUnit.SECONDS)) throw new AssertionError("it hangs");
            } catch (InterruptedException e) {
                throw new AssertionError(e);
            }
        };
        start(LinuxService.ACTION_PROVISION);
        worked();
        assertTrue("the computer's start had its turn after the setup", begun());
        runs();
        assertTrue("and the phone's own was asked for as well", linux.asked().contains(FakeLinux.DESKTOP));
        assertEquals(0, sessions(1));
    }

    /** ...and the window that was open on the computer all the time may ask first (LinuxStreamWaitTest). */
    @Test
    public void afterARestart_aWindowHearsThatItIsStarted() throws Exception {
        small();
        PhoneLinkHook.sessionStarting(service, LinuxAppsLink.DESKTOP);
        // The time in it is that of the last start: long before the restart.
        Files.write(texts("session").toPath(), "{\"n\":0,\"since\":1000,\"longer\":0,\"at\":1000}".getBytes(StandardCharsets.UTF_8));
        assertEquals("stopped", Picture.service.desktopState());
        assertTrue(Picture.service.startsItself());
        assertEquals("nobody has started anything for that", List.of(), linux.asked());
        assertFalse(begun());
        PhoneLinkHook.sessionEnded(service, LinuxAppsLink.DESKTOP, true);
        assertFalse("a person has closed it", Picture.service.startsItself());
    }

    // ── a desktop that is added ──

    @Test
    public void aDesktopThatWasAdded_isShownByANewSession() throws Exception {
        small();
        Running before = runs();
        linux.addDesktop();
        start(LinuxService.ACTION_PROVISION);
        assertTrue("the one with Messages alone goes", before.ended);
        assertTrue(begun());
        assertEquals("the new one is like any other's", List.of("setup", "apps", "chip"), asked);
        assertTrue("a computer's window waits for it", anew);
        assertFalse(Picture.service.startsAnew());

        start(LinuxService.ACTION_START);
        assertFalse("no other had to go for that one", anew);
    }

    @Test
    public void whereAPersonHasClosedIt_noneIsStartedForIt() throws Exception {
        small();
        PhoneLinkHook.sessionStarting(service, LinuxAppsLink.DESKTOP);
        PhoneLinkHook.sessionEnded(service, LinuxAppsLink.DESKTOP, true);
        linux.addDesktop();
        start(LinuxService.ACTION_PROVISION);
        assertFalse(begun());
        assertEquals(List.of("setup"), asked);
        assertEquals("nor asked for", List.of(), linux.asked());
    }

    @Test
    public void aRunThatBringsNoDesktop_leavesTheSessionAlone() throws Exception {
        small();
        linux.readyBefore();
        Running session = runs();
        start(LinuxService.ACTION_PROVISION);
        assertFalse(session.ended);
        assertEquals(List.of("setup"), asked);
    }

    // ── off the phone ──

    /** "Turn off" says so by a file of its own (LinkSetup.off), and what was not sent yet is still there after it. */
    @Test
    public void turnOff_keepsWhatWasNotSent_andThePhoneIsAsItWas() throws Exception {
        small();
        linux.wrote(OURS + "outbox-1.json", "a text on its way");
        linux.wrote(OURS + "texts.json", "a copy");
        assertTrue(texts("on").renameTo(texts("undo")));
        LinuxService.uninstall(app);
        start(LinuxService.ACTION_UNINSTALL);
        assertFalse("Linux is gone", linux.root.exists());
        // Where Android's backup does not look.
        File kept = new File(app.getNoBackupFilesDir(), "unsent-texts");
        assertEquals("a text on its way", new String(Files.readAllBytes(new File(kept, "outbox-1.json").toPath()), StandardCharsets.UTF_8));
        assertArrayEquals("and nothing that is on the phone anyway", new String[]{"outbox-1.json"}, kept.list());
        assertFalse(texts("undo").exists());
        assertFalse("who opens Linux now is asked what to install", linux.isChosen());
        assertFalse(linux.isRemoving());
        assertFalse("nobody has uninstalled anything", linux.isUninstalled());
    }

    /** Its question says that everything in Linux is deleted. */
    @Test
    public void uninstallLinux_keepsNothing() throws Exception {
        small();
        linux.wrote(OURS + "outbox-1.json", "a text on its way");
        start(LinuxService.ACTION_UNINSTALL);
        assertFalse(linux.root.exists());
        assertFalse(new File(app.getNoBackupFilesDir(), "unsent-texts").exists());
        assertFalse("the texts have no place any more", texts("on").exists());
        assertTrue(linux.isUninstalled());
        assertFalse("nor is the small one what opening Linux brings back", linux.isChosen());
    }
}
