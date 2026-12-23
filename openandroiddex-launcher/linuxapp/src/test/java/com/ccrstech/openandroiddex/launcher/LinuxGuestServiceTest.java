package com.ccrstech.openandroiddex.launcher;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.app.Application;
import android.app.Notification;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.media.MediaScannerConnection;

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
import org.robolectric.shadows.ShadowSystemClock;
import org.robolectric.util.ReflectionHelpers;

import java.io.File;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Duration;
import java.util.Comparator;
import java.util.List;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.TimeUnit;
import java.util.function.BooleanSupplier;
import java.util.stream.Stream;

/**
 * LinuxService and the program a Linux without a desktop keeps running
 * (doc/linux-without-a-desktop.md): the service is up for as long as the
 * program is wanted, brings it back after Android killed the process, and
 * goes when there is nothing left to be up for.
 *
 * <p>Off a phone: {@link PtyShadow} writes down what would be started, and the
 * test says when it ends.
 */
@RunWith(RobolectricTestRunner.class)
@LooperMode(LooperMode.Mode.PAUSED)
@Config(sdk = 34,
        shadows = {BrowserDisplayShadow.class, BrowserGpuShadow.class, BrowserAddressShadow.class,
                PtyShadow.class, PtyShadow.Master.class, CoresShadow.class, LinuxGuestServiceTest.Scanner.class,
                LinuxGuestServiceTest.Disk.class},
        instrumentedPackages = {"com.ccrstech.openandroiddex.launcher"})
public class LinuxGuestServiceTest {

    /** Android's media scanner, which answers at once: what it was asked to scan, and whether Linux was up then. */
    @Implements(MediaScannerConnection.class)
    public static class Scanner {
        static final List<String> scans = new CopyOnWriteArrayList<>();

        @Implementation
        protected static void scanFile(Context ctx, String[] paths, String[] types,
                                       MediaScannerConnection.OnScanCompletedListener done) {
            scans.add(new File(paths[0]).getName() + (LinuxHeadless.now(ctx).on ? " while Linux runs" : ""));
            done.onScanCompleted(paths[0], null);
        }
    }

    /** A file written over another in one step, as on a phone. Windows leaves the old one there. */
    @Implements(LinuxService.class)
    public static class Disk extends ShadowService {
        @Implementation
        protected static void writeFile(File f, String text) {
            try {
                Files.write(f.toPath(), text.getBytes(StandardCharsets.UTF_8));
            } catch (java.io.IOException e) {
                throw new AssertionError(e);
            }
        }
    }

    private Application app;
    private File root;
    private ServiceController<LinuxService> controller;
    private LinuxService service;
    private int starts;

    @Before
    public void phone() throws Exception {
        BrowserTestKit.phone();
        app = RuntimeEnvironment.getApplication();
        root = Linux.root(app);
        killed();
        PtyShadow.reset();
        CoresShadow.reset();
        Scanner.scans.clear();
        app.getSharedPreferences("linux-boot", Context.MODE_PRIVATE).edit().clear().commit();
        assertTrue(Linux.select(app, LinuxDistro.ALPINE, true, List.of()));
        put("rootfs/etc/passwd", "root:x:0:0:root:/root:/bin/sh\n");
        put("rootfs/bin/sh", "");
        put("rootfs/root/.profile", "");
        put("apps.done", "none\n");
        put(".stamp-base", "");
        put(".no-desktop", "");
        put(".stamp-rootfs", "");
        put(".stamp-version", Linux.PAYLOAD_VERSION + "\n");
        put("state.env", "VERSION=" + Linux.PAYLOAD_VERSION + "\nFEATURES=" + Linux.FEATURE_LEVEL
                + "\nPHASE=ready\nPCT=100\nMSG=ready\n");
        assertTrue(LinuxHeadless.saveProgram(app, "node /root/server.js"));
        BrowserTestKit.drainServices();
    }

    @After
    public void quiet() {
        if (service != null) controller.destroy();
        killed();
        LinuxHeadless.setWanted(app, false);
        PtyShadow.reset();
        CoresShadow.reset();
    }

    /** The process is gone, and with it the thread that would start its program again. */
    private static void killed() {
        LinuxHeadless h = ReflectionHelpers.getStaticField(LinuxHeadless.class, "one");
        if (h == null) return;
        ExecutorService io = ReflectionHelpers.getField(h, "io");
        io.shutdownNow();
        ReflectionHelpers.setStaticField(LinuxHeadless.class, "one", null);
    }

    private void put(String name, String text) throws Exception {
        File f = new File(root, name);
        File dir = f.getParentFile();
        if (dir != null) dir.mkdirs();
        Files.write(f.toPath(), text.getBytes(StandardCharsets.UTF_8));
    }

    /** A new service in a new process, as Android starts it. */
    private void process() {
        killed();
        new File(root, "linux-run.sh").delete(); // replaced in one step on a phone, which Windows does not do
        controller = Robolectric.buildService(LinuxService.class).create();
        service = controller.get();
        starts = 0;
    }

    /** @param action null is Android's own restart after it killed the process */
    private int start(String action) {
        Intent i = action == null ? null : new Intent(app, LinuxService.class).setAction(action);
        return service.onStartCommand(i, 0, ++starts);
    }

    private static boolean until(BooleanSupplier what) throws Exception {
        for (int i = 0; i < 250; i++) {
            BrowserTestKit.settle(0);
            if (what.getAsBoolean()) return true;
            Thread.sleep(20);
        }
        return false;
    }

    /** Long enough for whatever the service had queued. */
    private static void moment() throws Exception {
        for (int i = 0; i < 25; i++) {
            BrowserTestKit.settle(0);
            Thread.sleep(20);
        }
    }

    private boolean gone() {
        return shadowOf(service).isStoppedBySelf();
    }

    private String note() {
        Notification n = shadowOf(service).getLastForegroundNotification();
        return n == null ? null : String.valueOf(n.extras.getCharSequence(Notification.EXTRA_TEXT));
    }

    private static PtyShadow.Started last() {
        return PtyShadow.started.get(PtyShadow.started.size() - 1);
    }

    /** The program's own script came to its end with this, and its proot with it. */
    private void programEnds(int code) throws Exception {
        put("tmp/.oadx-start", code + "\n");
        PtyShadow.end(last().pid, code);
    }

    private int state() {
        return LinuxHeadless.now(app).program;
    }

    // ── started, ended ──

    @Test
    public void startRunsTheProgramAndKeepsTheServiceUp() throws Exception {
        process();
        LinuxHeadless.setWanted(app, true); // LinuxService.programStart does, before it sends
        assertEquals("Android is to bring it back", Service.START_STICKY, start(LinuxService.ACTION_PROGRAM_START));
        assertTrue("nothing was started", until(() -> state() == LinuxKeeper.RUNNING));
        assertEquals(1, PtyShadow.started.size());
        List<String> argv = last().argv;
        assertEquals("start", argv.get(argv.size() - 1));
        assertTrue(argv.toString(), argv.get(1).endsWith("linux-run.sh"));
        moment();
        assertFalse("the service went away under it", gone());
        assertEquals(app.getString(R.string.te_note_program), note());
        Notification n = shadowOf(service).getLastForegroundNotification();
        assertEquals(1, n.actions.length);
        assertEquals(app.getString(R.string.ln_close_shutdown), n.actions[0].title);
        assertTrue(LinuxHeadless.wanted(app));
    }

    /** It did its work: the service goes, and nothing runs it again. */
    @Test
    public void aProgramThatFinishedLetsTheServiceGo() throws Exception {
        process();
        LinuxHeadless.setWanted(app, true);
        start(LinuxService.ACTION_PROGRAM_START);
        assertTrue(until(() -> state() == LinuxKeeper.RUNNING));
        programEnds(0);
        assertTrue("never said to be finished", until(() -> state() == LinuxKeeper.DONE));
        assertTrue("the service stayed for nothing", until(this::gone));
        assertFalse(LinuxHeadless.wanted(app));
        assertEquals(1, PtyShadow.started.size());
    }

    @Test
    public void aProgramThatFailedIsStartedAgain() throws Exception {
        process();
        LinuxHeadless.setWanted(app, true);
        start(LinuxService.ACTION_PROGRAM_START);
        assertTrue(until(() -> state() == LinuxKeeper.RUNNING));
        programEnds(3);
        assertTrue(until(() -> state() == LinuxKeeper.WAITING));
        assertTrue(until(() -> app.getString(R.string.te_note_retry).equals(note())));
        assertFalse(gone());
        assertTrue("it was not started again", until(() -> PtyShadow.started.size() == 2));
        assertTrue(until(() -> state() == LinuxKeeper.RUNNING));
        assertTrue(until(() -> app.getString(R.string.te_note_program).equals(note())));
    }

    @Test
    public void stopEndsItAndTheService() throws Exception {
        process();
        LinuxHeadless.setWanted(app, true);
        start(LinuxService.ACTION_PROGRAM_START);
        assertTrue(until(() -> state() == LinuxKeeper.RUNNING));
        LinuxHeadless.setWanted(app, false); // LinuxService.programStop does, before it sends
        assertEquals(Service.START_NOT_STICKY, start(LinuxService.ACTION_PROGRAM_STOP));
        assertTrue(until(() -> state() == LinuxKeeper.OFF));
        moment();
        assertFalse("gone before the program was", gone());
        PtyShadow.end(last().pid, 143);
        assertTrue(until(this::gone));
        assertEquals("nothing may start it again", 1, PtyShadow.started.size());
    }

    @Test
    public void shutDownEndsTheProgramAndTheTerminals() throws Exception {
        process();
        LinuxHeadless.setWanted(app, true);
        start(LinuxService.ACTION_PROGRAM_START);
        assertTrue(until(() -> state() == LinuxKeeper.RUNNING));
        LinuxHeadless h = LinuxHeadless.of(app);
        h.open(24, 80, (s, why) -> assertNotNull(why, s));
        assertTrue(until(() -> h.sessions().size() == 1));
        BrowserTestKit.drainServices();
        int terminal = last().pid;
        assertEquals(2, PtyShadow.started.size());

        LinuxHeadless.setWanted(app, false); // LinuxService.shutDown does, before it sends
        start(LinuxService.ACTION_SHUTDOWN);
        assertTrue("its tab stayed", until(() -> h.sessions().isEmpty()));
        PtyShadow.end(PtyShadow.started.get(0).pid, 143);
        moment();
        PtyShadow.end(terminal, 129);
        assertTrue(until(this::gone));
        assertFalse(h.on());
        assertEquals(2, PtyShadow.started.size());
        // Or what it wrote there would not be seen over a cable.
        assertEquals("the shared folder is scanned once, at the end", List.of(Linux.SHARED_NAME), Scanner.scans);
    }

    /** "Add a desktop" takes minutes. What runs beside it is shut down at once, and what comes after that is not. */
    @Test
    public void shutDownDoesNotWaitForAnInstall() throws Exception {
        process();
        LinuxHeadless.setWanted(app, true);
        start(LinuxService.ACTION_PROGRAM_START);
        assertTrue(until(() -> state() == LinuxKeeper.RUNNING));
        int program = last().pid;
        open();
        int terminal = last().pid;
        LinuxHeadless h = LinuxHeadless.of(app);
        CountDownLatch installed = new CountDownLatch(1);
        ExecutorService io = ReflectionHelpers.getField(service, "io");
        io.execute(() -> {
            try {
                installed.await();
            } catch (InterruptedException destroyed) {
                // the test is over
            }
        });
        try {
            // The notification's button, which says nothing to anyone but the service.
            int answer = start(LinuxService.ACTION_SHUTDOWN);
            assertTrue("it waits for the install", until(() -> h.sessions().isEmpty()));
            assertEquals("Android would start it again", Service.START_NOT_STICKY, answer);
            assertFalse(LinuxHeadless.wanted(app));
            PtyShadow.end(program, 143);
            PtyShadow.end(terminal, 129);
            assertTrue(until(() -> !h.on()));
            moment();
            assertFalse("the install went with it", gone());
            LinuxHeadless.Session later = open();
            installed.countDown();
            moment();
            assertTrue("a terminal opened after it is not what was shut down", h.sessions().contains(later));
            assertFalse(gone());
        } finally {
            installed.countDown();
        }
    }

    // ── what it prints ──

    /** A server that writes down every request, or the same error over and over: megabytes in a minute. */
    @Test
    public void theLogIsCutWhileTheProgramRuns() throws Exception {
        process();
        LinuxHeadless.setWanted(app, true);
        start(LinuxService.ACTION_PROGRAM_START);
        assertTrue(until(() -> state() == LinuxKeeper.RUNNING));
        moment();
        File log = LinuxHeadless.programLog(app);
        put("rootfs/var/log/start.log", "a line of its own\n".repeat(400_000));
        assertTrue(log.length() > 5 << 20);
        assertTrue("it fills the phone", until(() -> log.length() < 1 << 20) || until(() -> log.length() < 1 << 20));
        assertEquals("the end of it is put aside", 1 << 20, new File(log.getPath() + ".1").length());
        assertEquals("nobody ended the program for that", LinuxKeeper.RUNNING, state());
        assertEquals(1, PtyShadow.started.size());
    }

    // ── brought back ──

    /** Android killed the process, and starts the service again with no intent. */
    @Test
    public void androidsRestartBringsTheProgramBack() throws Exception {
        LinuxHeadless.setWanted(app, true);
        process();
        assertEquals(Service.START_STICKY, start(null));
        assertFalse("nothing is being installed", app.getString(R.string.ln_installing).equals(note()));
        assertTrue("the program is not back", until(() -> state() == LinuxKeeper.RUNNING));
        moment();
        assertFalse(gone());
        assertEquals(1, PtyShadow.started.size());
        assertEquals(app.getString(R.string.te_note_program), note());
        // And once is enough: every other start finds it up.
        start(LinuxService.ACTION_GUEST);
        moment();
        assertEquals(1, PtyShadow.started.size());
    }

    /** Deleted in the guest while it was to be kept running: nothing to come back to. */
    @Test
    public void aProgramThatIsGoneDoesNotHoldTheService() throws Exception {
        LinuxHeadless.setWanted(app, true);
        assertTrue(LinuxHeadless.program(app).delete());
        process();
        assertEquals(Service.START_NOT_STICKY, start(null));
        assertTrue("the service stayed for nothing", until(this::gone));
        assertFalse(LinuxHeadless.wanted(app));
        assertEquals(0, PtyShadow.started.size());
    }

    /** Wanted in the last boot: this one's is "Start Linux with the phone" to decide. */
    @Test
    public void aBootWithoutTheSwitchStartsNothing() throws Exception {
        Files.write(new File(app.getFilesDir(), "linux-keep").toPath(),
                "n:-7\n".getBytes(StandardCharsets.UTF_8));
        process();
        start(null);
        assertTrue(until(this::gone));
        assertEquals(0, PtyShadow.started.size());
    }

    // ── terminals ──

    private LinuxHeadless.Session open() throws Exception {
        LinuxHeadless h = LinuxHeadless.of(app);
        LinuxHeadless.Session[] got = new LinuxHeadless.Session[1];
        h.open(24, 80, (s, why) -> got[0] = s);
        assertTrue("no terminal", until(() -> got[0] != null));
        BrowserTestKit.drainServices();
        return got[0];
    }

    /** Linux was taken off the phone and another one installed, all in the life of one process. */
    @Test
    public void anotherLinuxBeginsAtOneAndSaysHowItInstalls() throws Exception {
        process();
        LinuxHeadless h = LinuxHeadless.of(app);
        LinuxHeadless.Session first = open();
        assertEquals(1, first.number);
        assertTrue(first.term.screenText(), first.term.screenText().contains("apk add"));
        LinuxHeadless.Session second = open();
        assertEquals(2, second.number);
        assertEquals("said once", "", second.term.screenText().trim());
        // A closed one's number is not given to the one after it while a later one is open.
        h.close(first);
        assertEquals(3, open().number);

        for (LinuxHeadless.Session s : h.sessions()) h.close(s);
        for (PtyShadow.Started p : PtyShadow.started) PtyShadow.end(p.pid, 129);
        assertTrue(until(() -> !h.on()));
        try (Stream<Path> all = Files.walk(root.toPath())) {
            all.sorted(Comparator.reverseOrder()).forEach(p -> p.toFile().delete());
        }
        assertTrue(Linux.clearSelection(app));
        assertTrue(Linux.select(app, LinuxDistro.TRIXIE, true, List.of()));
        put("rootfs/bin/sh", "");
        LinuxHeadless.Session other = open();
        assertEquals(1, other.number);
        assertTrue(other.term.screenText(), other.term.screenText().contains("apt install"));
        PtyShadow.end(last().pid, 129);
        assertTrue(until(() -> !h.on()));
    }

    // ── on which cores (LinuxCores) ──

    /** The home screen is in front: the program has all of them, and has them again after a failure behind other windows. */
    @Test
    public void aProgramThatFailedInTheBackgroundKeepsItsCores() throws Exception {
        process();
        LinuxHeadless.setWanted(app, true);
        start(LinuxService.ACTION_PROGRAM_START);
        assertTrue(until(() -> state() == LinuxKeeper.RUNNING));
        assertEquals(8, last().cores);
        CoresShadow.self = 3; // the user looks at something else now
        programEnds(1);
        assertTrue("it was not started again", until(() -> PtyShadow.started.size() == 2));
        assertTrue(until(() -> state() == LinuxKeeper.RUNNING));
        assertEquals("started where the app is, not where the program was", 8, last().cores);
        assertEquals("one script starts every run", 1, PtyShadow.parents.size());

        // And it goes with the program: nothing of Linux is left after Stop.
        int script = PtyShadow.parents.get(0).pid;
        assertTrue(PtyShadow.isUp(script));
        LinuxHeadless.setWanted(app, false);
        start(LinuxService.ACTION_PROGRAM_STOP);
        assertTrue(until(() -> state() == LinuxKeeper.OFF));
        PtyShadow.end(last().pid, 143);
        assertTrue("the script stayed", until(() -> !PtyShadow.isUp(script)));
        assertTrue(until(this::gone));
    }

    /** Start pressed on the home screen, whose process is moved to the front at that moment. */
    @Test
    public void aStartWaitsForItsCores() throws Exception {
        CoresShadow.self = 3;
        process();
        LinuxHeadless.setWanted(app, true);
        start(LinuxService.ACTION_PROGRAM_START);
        moment();
        assertEquals("started on three cores, and there it stays", 0, PtyShadow.parents.size());
        assertFalse("the service went before the program came", gone());
        CoresShadow.self = 8;
        assertTrue(until(() -> state() == LinuxKeeper.RUNNING));
        assertEquals(8, last().cores);
        assertEquals(1, PtyShadow.started.size());
    }

    /** Android started the service again, with nothing of the app on screen: slow is better than not at all. */
    @Test
    public void aStartWithoutThemComesASecondLater() throws Exception {
        CoresShadow.self = 3;
        LinuxHeadless.setWanted(app, true);
        process();
        start(null);
        moment();
        assertEquals(0, PtyShadow.parents.size());
        ShadowSystemClock.advanceBy(Duration.ofSeconds(1));
        assertTrue("it waits for cores that never come", until(() -> state() == LinuxKeeper.RUNNING));
        assertEquals(3, last().cores);
        assertEquals(LinuxHeadless.now(app).pid, last().pid); // by which the home screen sees it is slow

        // Restart, pressed there: with the cores the app has now, and from then on.
        CoresShadow.self = 8;
        int slow = PtyShadow.parents.get(0).pid;
        start(LinuxService.ACTION_PROGRAM_RESTART);
        assertTrue(until(() -> PtyShadow.parents.size() == 2));
        CoresShadow.self = 3; // the window is gone before the old run is
        PtyShadow.end(last().pid, 143);
        assertTrue(until(() -> PtyShadow.started.size() == 2 && state() == LinuxKeeper.RUNNING));
        assertEquals(8, last().cores);
        assertTrue("the old script stayed", until(() -> !PtyShadow.isUp(slow)));
        programEnds(1);
        assertTrue(until(() -> PtyShadow.started.size() == 3 && state() == LinuxKeeper.RUNNING));
        assertEquals(8, last().cores);
        assertEquals(2, PtyShadow.parents.size());
    }

    @Test
    public void stopWhileAStartWaitsStartsNothing() throws Exception {
        CoresShadow.self = 3;
        process();
        LinuxHeadless.setWanted(app, true);
        start(LinuxService.ACTION_PROGRAM_START);
        moment();
        LinuxHeadless.setWanted(app, false);
        start(LinuxService.ACTION_PROGRAM_STOP);
        CoresShadow.self = 8;
        assertTrue("the service stayed for nothing", until(this::gone));
        moment();
        assertEquals(0, PtyShadow.parents.size());
        assertEquals(0, PtyShadow.started.size());
    }

    /**
     * What the app tells a program about the phone, the folder it shares among
     * it, may have changed since: a restart is what brings that to it. Its
     * cores come first, though: a server that fails at night must not come back
     * on a phone's small ones.
     */
    @Test
    public void aRestartTellsTheProgramWhatHasChanged() throws Exception {
        process();
        LinuxHeadless.setWanted(app, true);
        start(LinuxService.ACTION_PROGRAM_START);
        assertTrue(until(() -> state() == LinuxKeeper.RUNNING));
        assertEquals("none", last().env.get("LINUX_APPS"));
        assertTrue(Linux.setApps(app, List.of("git")));

        CoresShadow.self = 3; // behind other windows
        programEnds(1);
        assertTrue(until(() -> PtyShadow.started.size() == 2 && state() == LinuxKeeper.RUNNING));
        assertEquals(8, last().cores);
        assertEquals(1, PtyShadow.parents.size());

        CoresShadow.self = 8; // Restart, pressed on the home screen
        start(LinuxService.ACTION_PROGRAM_RESTART);
        assertTrue("the old script starts it again", until(() -> PtyShadow.parents.size() == 2));
        PtyShadow.end(last().pid, 143);
        assertTrue(until(() -> PtyShadow.started.size() == 3 && state() == LinuxKeeper.RUNNING));
        assertEquals("git", last().env.get("LINUX_APPS"));
        assertEquals(8, last().cores);

        programEnds(1); // and with nothing new, by the script there is
        assertTrue(until(() -> PtyShadow.started.size() == 4 && state() == LinuxKeeper.RUNNING));
        assertEquals(2, PtyShadow.parents.size());
    }

    /** "Save and start", with Linux not running yet: the service comes up for it, and one start is enough. */
    @Test
    public void aRestartInANewProcessStartsItOnce() throws Exception {
        LinuxHeadless.setWanted(app, true); // LinuxService.programRestart does, before it sends
        process();
        start(LinuxService.ACTION_PROGRAM_RESTART);
        assertTrue(until(() -> state() == LinuxKeeper.RUNNING));
        moment();
        assertEquals(1, PtyShadow.started.size());
        assertEquals(1, PtyShadow.parents.size());
    }

    // ── an install that went with the process ──

    /** "Add a desktop", as it stands on disk when Android takes the process for memory. */
    private void halfway() throws Exception {
        assertTrue(Linux.addDesktop(app));
        at(43);
    }

    private void at(int percent) throws Exception {
        put("state.env", "VERSION=" + Linux.PAYLOAD_VERSION + "\nFEATURES=" + Linux.FEATURE_LEVEL
                + "\nPHASE=installing-desktop\nPCT=" + percent + "\nMSG=installing:xfce4\n");
    }

    /**
     * Android takes the process. On a phone all its threads go with it. Here
     * the one that installs would write its end over what the next process
     * finds, and the one that keeps the program would start it once more. So
     * both are ended and waited for.
     */
    private void taken() throws Exception {
        ExecutorService io = ReflectionHelpers.getField(service, "io");
        ExecutorService keeps = ReflectionHelpers.getField(LinuxHeadless.of(app), "io");
        killed();
        controller.destroy();
        service = null;
        assertTrue("its install goes on", io.awaitTermination(20, TimeUnit.SECONDS));
        assertTrue("its program is started again", keeps.awaitTermination(20, TimeUnit.SECONDS));
        PtyShadow.reset();
    }

    /** Android started a new process for the program, which runs, and took it before what else it does came to an end. */
    private void cutOff() throws Exception {
        process();
        ExecutorService io = ReflectionHelpers.getField(service, "io");
        io.execute(() -> {
            try {
                new CountDownLatch(1).await();
            } catch (InterruptedException taken) {
                // with everything that was queued behind this
            }
        });
        start(null);
        assertTrue("the server stays down", until(() -> state() == LinuxKeeper.RUNNING));
        moment();
        taken();
    }

    /**
     * The process is back, for the server or for a terminal. An open window
     * asks for the install only while there is none (InstallWatch), so it is
     * the service that goes on with it, or "43 %" is what stays.
     */
    @Test
    public void anInstallThatWasCutOffGoesOnWithTheProcess() throws Exception {
        File script = Linux.setupScript(app);
        for (String action : new String[]{null, LinuxService.ACTION_GUEST, LinuxService.ACTION_PROGRAM_START}) {
            halfway();
            LinuxHeadless.setWanted(app, true);
            process();
            assertEquals(Service.START_STICKY, start(action));
            assertTrue(action + ": nobody goes on with it", until(script::exists));
            assertTrue(action + ": the server stays down", until(() -> state() == LinuxKeeper.RUNNING));
            assertEquals("once", 1, PtyShadow.started.size());
            taken();
            assertTrue(script.delete());
        }
        // One that has finished is not begun again.
        assertTrue(Linux.leaveDesktopOut(app));
        put("state.env", "VERSION=" + Linux.PAYLOAD_VERSION + "\nFEATURES=" + Linux.FEATURE_LEVEL
                + "\nPHASE=ready\nPCT=100\nMSG=ready\n");
        process();
        start(null);
        assertTrue(until(() -> state() == LinuxKeeper.RUNNING));
        moment();
        assertFalse(script.exists());
    }

    /** What the phone has no memory for takes the server down with it each time: so it is not tried for ever. */
    @Test
    public void anInstallThatIsCutOffEveryTimeIsSaidToHaveFailed() throws Exception {
        LinuxHeadless.setWanted(app, true);
        halfway();
        cutOff();
        assertEquals("installing-desktop", Linux.readStatus(app).phase);
        // This one comes to an end of its own. In a test that is at once, with nothing to run a script.
        process();
        start(null);
        assertTrue(until(() -> "error".equals(Linux.readStatus(app).phase)));
        taken();

        halfway(); // Try again
        cutOff();
        cutOff();
        assertEquals("twice in a row is not too often", "installing-desktop", Linux.readStatus(app).phase);
        assertEquals("and the bar is where it was", 43, Linux.readStatus(app).pct);
        cutOff(); // in which the server was started all the same
        assertEquals("error", Linux.readStatus(app).phase);
        assertTrue(LinuxHeadless.wanted(app));
    }

    /** One that got further is not the one the phone has no memory for: a small phone gets there in the end. */
    @Test
    public void anInstallThatGetsFurtherIsNotGivenUp() throws Exception {
        LinuxHeadless.setWanted(app, true);
        halfway();
        for (int percent : new int[]{43, 43, 58, 58, 66}) {
            at(percent);
            cutOff();
            assertEquals(percent + " %", "installing-desktop", Linux.readStatus(app).phase);
        }
        at(32); // each run begins with the package lists: that is not further
        cutOff();
        assertEquals("installing-desktop", Linux.readStatus(app).phase);
        at(66);
        cutOff();
        assertEquals("the third time at 66 %", "error", Linux.readStatus(app).phase);
    }

    /** Uninstall was tapped during an install, and Android took the process before it was done. */
    @Test
    public void anUninstallThatWasCutOffIsAllThatGoesOn() throws Exception {
        halfway();
        put(".cut-off", "2 43\n");
        Linux.setRemoving(app, true);
        process();
        ExecutorService io = ReflectionHelpers.getField(service, "io");
        CountDownLatch go = new CountDownLatch(1);
        io.execute(() -> {
            try {
                go.await();
            } catch (InterruptedException destroyed) {
                // the test failed before it let go
            }
        });
        start(null);
        moment();
        assertEquals("a Linux on its way out is not said to have failed",
                "installing-desktop", Linux.readStatus(app).phase);
        go.countDown();
        assertTrue(until(() -> !Linux.isRemoving(app)));
        moment();
        assertFalse(root.exists());
    }

    // ── the way in from the notification ──

    /** The window that a tap on it opens. */
    private String tap() {
        Notification n = shadowOf(service).getLastForegroundNotification();
        return shadowOf(n.contentIntent).getSavedIntent().getComponent().getClassName();
    }

    /**
     * A desktop was added while the server and a terminal ran, and is not
     * running itself. A tap leads to what is, and does not start it.
     */
    @Test
    public void aTapLeadsToWhatRuns() throws Exception {
        assertTrue(Linux.addDesktop(app));
        assertTrue(new File(root, ".no-desktop").delete());
        put(".stamp-desktop", "");
        process();
        LinuxHeadless.setWanted(app, true);
        start(LinuxService.ACTION_PROGRAM_START);
        assertTrue(until(() -> state() == LinuxKeeper.RUNNING));
        moment();
        assertEquals("the program's card is there", LinuxHomeActivity.class.getName(), tap());
        LinuxHeadless.Session s = open();
        int terminal = last().pid;
        moment();
        assertEquals(LinuxTerminalActivity.class.getName(), tap());

        // With the desktop up, that is where it leads, as ever.
        ReflectionHelpers.setField(service, "runtimeUp", true);
        LinuxHeadless.of(app).close(s);
        PtyShadow.end(terminal, 129);
        moment();
        assertEquals(LinuxAppActivity.class.getName(), tap());
        // And back to the program when it has been closed.
        start(LinuxService.ACTION_STOP);
        assertTrue("it leads to the desktop still", until(() -> LinuxHomeActivity.class.getName().equals(tap())));
        assertFalse(gone());
        assertEquals(LinuxKeeper.RUNNING, state());
    }

    // ── the desktop's own starts, where there is no desktop ──

    @Test
    public void startWithThePhoneStartsTheProgram() throws Exception {
        process();
        assertEquals(Service.START_STICKY, start(LinuxService.ACTION_BOOT_START));
        assertTrue(until(() -> state() == LinuxKeeper.RUNNING));
        assertTrue(LinuxHeadless.wanted(app));
        assertFalse(gone());
        assertFalse("no desktop", Linux.readStatus(app).running);
    }

    /** The phone was switched off with something half installed, or that had failed: a server does not wait for it. */
    @Test
    public void startWithThePhoneDoesNotWaitForAnInstall() throws Exception {
        for (String phase : new String[]{"installing-desktop", "error"}) {
            assertTrue(Linux.addDesktop(app));
            put("state.env", "VERSION=" + Linux.PAYLOAD_VERSION + "\nFEATURES=" + Linux.FEATURE_LEVEL
                    + "\nPHASE=" + phase + "\nPCT=40\nMSG=apt-install\n");
            assertTrue(Linux.needsProvision(app));
            assertNull(phase, LinuxBoot.whyNot(app));
            process();
            start(LinuxService.ACTION_BOOT_START);
            assertTrue(phase + " keeps the server down", until(() -> state() == LinuxKeeper.RUNNING));
            moment();
            assertFalse("there is no desktop yet", new File(root, "geometry").exists());
            assertFalse(gone());
            taken();
        }
        // Without a program there is nothing to start, as ever.
        assertTrue(LinuxHeadless.saveProgram(app, ""));
        assertNotNull(LinuxBoot.whyNot(app));
    }

    /** "Add a desktop" was here since: the phone brings that, and the server as before. */
    @Test
    public void startWithThePhoneStartsADesktopAddedLaterAsWell() throws Exception {
        assertTrue(Linux.addDesktop(app));
        assertTrue(new File(root, ".no-desktop").delete());
        assertFalse(Linux.needsProvision(app));
        assertNull(LinuxBoot.whyNot(app));
        process();
        int answer = start(LinuxService.ACTION_BOOT_START);
        assertTrue("the server stays down", until(() -> state() == LinuxKeeper.RUNNING));
        assertEquals(Service.START_STICKY, answer);
        assertTrue("the desktop does", until(() -> new File(root, "geometry").exists()));
        assertEquals(1, PtyShadow.started.size());
        // With an update to bring in, the desktop waits for the app to be opened, as it always has.
        taken();
        assertTrue(new File(root, "geometry").delete());
        put("state.env", "VERSION=" + Linux.PAYLOAD_VERSION + "\nFEATURES=" + (Linux.FEATURE_LEVEL - 1)
                + "\nPHASE=ready\nPCT=100\nMSG=ready\n");
        assertTrue(Linux.needsProvision(app));
        process();
        start(LinuxService.ACTION_BOOT_START);
        assertTrue(until(() -> state() == LinuxKeeper.RUNNING));
        moment();
        assertFalse(new File(root, "geometry").exists());
    }

    /** One that had its desktop from the start: a start.sh in there is its user's own, and nobody's to run. */
    @Test
    public void aLinuxThatBeganWithADesktopStartsThatAlone() throws Exception {
        assertTrue(Linux.addDesktop(app));
        assertTrue(new File(root, ".no-desktop").delete());
        assertTrue(new File(root, ".stamp-base").delete());
        assertTrue(LinuxHeadless.program(app).exists());
        assertNull(LinuxBoot.whyNot(app));
        process();
        start(LinuxService.ACTION_BOOT_START);
        assertTrue(until(() -> new File(root, "geometry").exists()));
        moment();
        assertEquals(0, PtyShadow.parents.size());
        assertFalse(LinuxHeadless.wanted(app));
        // Nor on the word of another app, which can open the home screen as our notification does (EXTRA_PROGRAM).
        for (String action : new String[]{LinuxService.ACTION_PROGRAM_START, null}) {
            LinuxHeadless.setWanted(app, true); // LinuxService.programStart does, before it sends
            start(action);
            moment();
            assertEquals(0, PtyShadow.parents.size());
            assertFalse(LinuxHeadless.wanted(app));
        }
    }

    @Test
    public void theDesktopsStartsComeToNothing() throws Exception {
        assertTrue(LinuxHeadless.saveProgram(app, ""));
        for (String action : new String[]{LinuxService.ACTION_START, LinuxService.ACTION_BOOT_START,
                LinuxService.ACTION_GUEST}) {
            process();
            assertEquals(action, Service.START_NOT_STICKY, start(action));
            assertTrue(action + " kept the service up", until(this::gone));
            assertEquals(action, 0, PtyShadow.started.size());
            controller.destroy();
            service = null;
        }
    }
}
