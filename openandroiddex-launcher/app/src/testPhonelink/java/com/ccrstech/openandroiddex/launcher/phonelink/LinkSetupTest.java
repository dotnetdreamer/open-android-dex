package com.ccrstech.openandroiddex.launcher.phonelink;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static com.ccrstech.openandroiddex.launcher.FakeHelper.until;
import static org.robolectric.Shadows.shadowOf;

import android.app.job.JobInfo;
import android.app.job.JobScheduler;
import android.content.ComponentName;
import android.content.Context;
import android.content.ContextWrapper;
import android.content.Intent;
import android.os.Looper;

import com.ccrstech.openandroiddex.launcher.FakeHelper;
import com.ccrstech.openandroiddex.launcher.FakeLinux;
import com.ccrstech.openandroiddex.launcher.FakeNet;
import com.ccrstech.openandroiddex.launcher.PhoneLinkHost;

import org.json.JSONException;
import org.json.JSONObject;
import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowSystemClock;

import java.io.File;
import java.util.Arrays;
import java.util.concurrent.TimeUnit;

/**
 * One press, and everything that follows from it, over the files Linux's setup
 * leaves behind: what is started when, what a computer is told meanwhile, and
 * what "off" puts back.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34)
public class LinkSetupTest {

    private Context app;
    private FakeLinux linux;
    private FakeNet net;
    private LinkFiles files;
    private LinkSetup setup;

    @Before
    public void phone() {
        app = RuntimeEnvironment.getApplication();
        linux = new FakeLinux(app);
        net = new FakeNet(app);
        files = LinkFiles.of(app);
        setup = new LinkSetup(app, new LinkGuest(app, new CarriedFiles()));
        net.wifi("home", true);
    }

    @After
    public void end() throws Exception {
        linux.inItsProcess(false);
        linux.close();
    }

    private JobInfo job() {
        JobScheduler jobs = app.getSystemService(JobScheduler.class);
        return jobs.getAllPendingJobs().isEmpty() ? null : jobs.getAllPendingJobs().get(0);
    }

    /** "installing/download/0" and the problem behind it, if there is one. */
    private String says() throws Exception {
        JSONObject s = setup.status();
        return s.getString("linux") + "/" + (s.isNull("step") ? "-" : s.getString("step")) + "/" + s.getInt("pct")
                + (s.isNull("problem") ? "" : " " + s.getString("problem"));
    }

    /** The wait after a failure is over. */
    private void later() {
        LinkFiles.Progress p = files.progress();
        p.nextTry = System.currentTimeMillis() - 1;
        files.progress(p);
    }

    /** What failed lies some seconds back, and the wait after it is not over. */
    private void settled() {
        LinkFiles.Progress p = files.progress();
        p.failedAt -= 6_000;
        files.progress(p);
    }

    /** Linux was closed on the phone by a person, which the service says then (LinkSession.ended). */
    private void closedByAPerson() {
        files.remove(LinkFiles.SESSION);
        app.getSystemService(JobScheduler.class).cancelAll();
    }

    /** How the link stands. The helper is looked for every two seconds at most. */
    private String link() throws Exception {
        ShadowSystemClock.advanceBy(3, TimeUnit.SECONDS);
        return setup.status().getString("link");
    }

    private void failed(String msg, String log) {
        linux.phase("error", 0, msg);
        linux.log(log);
        linux.atWork(false);
        setup.ended();
    }

    // ── what is said ──

    @Test
    public void aPhoneAsItComes_saysWhatItIs_andNothingIsTouched() throws Exception {
        JSONObject s = setup.status();
        assertTrue(s.getBoolean("ok"));
        assertFalse(s.getBoolean("on"));
        assertTrue(s.getBoolean("supported"));
        assertTrue(s.isNull("distro"));
        assertEquals("missing", s.getString("linux"));
        assertEquals("off", s.getString("link"));
        assertEquals("1.0", s.getString("app"));
        assertTrue("what would be set up is a small one", s.getBoolean("small"));
        assertTrue(s.getInt("needMb") > 500 && s.getInt("needMb") < 1500);
        assertEquals(10_000, s.getInt("freeMb"));
        assertFalse(linux.isChosen());
        assertEquals(FakeLinux.NOTHING, linux.asked());
        assertEquals(PhoneLinkHost.SMALL_LOAD_MB, s.getInt("loadMb"));
        for (String name : new String[]{"v", "why", "step", "pct", "problem", "helper", "paired", "left", "sims", "metered", "autostart"}) {
            assertTrue(name, s.has(name));
        }
    }

    @Test
    public void aTabletWithoutAPhone_andAnotherProcessor_areToldSo() throws Exception {
        shadowOf(app.getPackageManager()).setSystemFeature("android.hardware.telephony", false);
        assertEquals("notexts", setup.status().getString("why"));
        assertFalse(setup.status().getBoolean("supported"));
        setup.on(false);
        assertFalse(files.on());
        assertFalse(linux.isChosen());

        shadowOf(app.getPackageManager()).setSystemFeature("android.hardware.telephony", true);
        CarriedFiles none = new CarriedFiles();
        none.files.remove("phonelink/bin/aarch64/oadx-phone");
        assertEquals("processor", new LinkSetup(app, new LinkGuest(app, none)).status().getString("why"));
    }

    // ── on ──

    @Test
    public void onePress_choosesASmallVoid_andStartsItsSetup() throws Exception {
        setup.on(false);
        assertTrue(files.on());
        assertEquals("none\nvoid\nsmall", linux.choice());
        assertEquals(Arrays.asList(FakeLinux.SET_UP), linux.asked());
        JSONObject s = setup.status();
        assertTrue(s.getBoolean("on"));
        assertTrue(s.getBoolean("small"));
        assertEquals("void", s.getString("distro"));
        assertEquals("installing/download/0", says());
    }

    @Test
    public void theBarNeverGoesBack_andTheStepsHaveTheirNames() throws Exception {
        setup.on(false);
        linux.atWork(true);
        linux.phase("pushing", 25, "downloading-rootfs");
        assertEquals("installing/download/25", says());
        // The script counts from 5 again when it unpacks.
        linux.phase("extracting", 15, "extract-rootfs");
        assertEquals("installing/unpack/25", says());
        linux.unpacked();
        linux.phase("apt-update", 32, "apt-update");
        assertEquals("installing/update/32", says());
        int before = setup.status().getInt("loadMb");
        assertTrue(before + " MB", before > 0 && before < PhoneLinkHost.SMALL_LOAD_MB);
        // The packages of its screen are most of the setup, and its own bar stands still for them.
        linux.phase("installing-desktop", 45, "installing:tigervnc", 20);
        assertEquals("installing/desktop/53", says());
        int left = setup.status().getInt("loadMb");
        assertTrue(left + " MB", left > 0 && left < before);
        linux.phase("installing-desktop", 45, "installing:tigervnc", 100);
        assertEquals("installing/desktop/85", says());
        assertEquals(0, setup.status().getInt("loadMb"));
        linux.phase("installing-desktop", 93, "sound");
        assertEquals("installing/finish/93", says());
        linux.ready();
        assertEquals("installed/-/100", says());
    }

    @Test
    public void whileTheSetupIsAtWork_nothingIsStartedTwice() {
        setup.on(false);
        linux.asked();
        linux.atWork(true);
        linux.phase("pushing", 5, "downloading-rootfs");
        setup.goOn(false);
        assertEquals(FakeLinux.NOTHING, linux.asked());
        // Cut off: the process is gone, and the phase still says "on its way".
        linux.atWork(false);
        setup.goOn(false);
        assertEquals(Arrays.asList(FakeLinux.SET_UP), linux.asked());
    }

    @Test
    public void somebodysOwnLinux_isToldAndLeftAlone() throws Exception {
        linux.chosen("alpine", true);
        linux.ready();
        setup.on(false);
        JSONObject s = setup.status();
        assertEquals("alpine", s.getString("distro"));
        assertEquals("distro", s.getString("problem"));
        assertEquals("installed", s.getString("linux"));
        assertEquals("none\nalpine", linux.choice());
        assertEquals(FakeLinux.NOTHING, linux.asked());
        assertFalse(files.has(LinkFiles.PLACED));
        assertFalse(new File(linux.root, "rootfs/usr/local").exists());
        assertEquals("nolinux", setup.open());
        // A Void that was asked for without a desktop has no place for a window either.
        linux.chosen("void", false);
        assertEquals("distro", setup.status().getString("problem"));
    }

    @Test
    public void aVoidThatIsThere_getsTheProgramAtOnce() throws Exception {
        linux.chosen("void", true);
        linux.ready();
        setup.on(false);
        assertEquals("no setup, and the texts come at once", Arrays.asList(FakeLinux.DESKTOP), linux.asked());
        assertTrue(new File(linux.root, "rootfs/usr/local/lib/oadx-phone/oadx-phone").isFile());
        assertEquals("installed/-/100", says());
        assertFalse(setup.unfinished());
        linux.desktopUp();
        assertEquals("running/-/100", says());
    }

    // ── what goes wrong ──

    @Test
    public void noRoom_isSaidWithNumbers_andNothingIsBegun_untilThereIs() throws Exception {
        linux.freeMb(700);
        setup.on(false);
        assertFalse(linux.isChosen());
        assertEquals(FakeLinux.NOTHING, linux.asked());
        assertEquals("missing/download/0 space", says());
        JSONObject s = setup.status();
        assertEquals(700, s.getInt("freeMb"));
        assertTrue(s.getInt("needMb") > 700);
        assertNotNull(job());

        linux.freeMb(5000);
        assertEquals("installing/download/0 space", says());
        later();
        setup.goOn(false);
        assertEquals(Arrays.asList(FakeLinux.SET_UP), linux.asked());
        assertEquals("installing/download/0", says());
    }

    @Test
    public void roomThatIsMade_isUsedAtOnce_butNotWhereTheCountHasBeenWrongBefore() throws Exception {
        linux.freeMb(700);
        setup.on(false);
        settled();
        setup.goOn(false);
        assertEquals(FakeLinux.NOTHING, linux.asked());
        linux.freeMb(5000);
        setup.goOn(false);
        assertEquals(Arrays.asList(FakeLinux.SET_UP), linux.asked());
        failed("apt-install", "tar: write error: No space left on device\n");
        settled();
        setup.goOn(false);
        assertEquals(FakeLinux.NOTHING, linux.asked());
        later();
        setup.goOn(false);
        assertEquals(Arrays.asList(FakeLinux.SET_UP), linux.asked());
    }

    @Test
    public void theWordForTheLink_isNoOlderThanTheHelper() throws Exception {
        linux.chosen("void", true);
        linux.ready();
        setup.on(false);
        linux.desktopUp();
        assertEquals("no helper, and no pairing to start one with", "pc", link());
        files.write(LinkFiles.LINK, "{\"state\":\"ready\"}");
        assertEquals("pc", link());
        files.write(LinkFiles.LINK, "{\"state\":\"wifi\"}");
        assertEquals("wifi", link());
        try (FakeHelper helper = new FakeHelper(app)) {
            until("the helper is seen", () -> link().equals("ready"));
            files.write(LinkFiles.LINK, "{\"state\":\"failed\",\"why\":\"it cannot\"}");
            assertEquals("failed", link());
            assertEquals("looked for, and asked for nothing", Arrays.asList(), helper.asked);
        }
    }

    @Test
    public void roomIsCountedFromWhereItStands() throws Exception {
        setup.on(false);
        linux.unpacked();
        linux.atWork(false);
        linux.phase("installing-desktop", 80, "installing:thunar");
        linux.asked();
        linux.freeMb(400);
        assertTrue("less than all of it takes", setup.status().getInt("needMb") < 400);
        setup.goOn(false);
        assertEquals("80 % of it is in already", Arrays.asList(FakeLinux.SET_UP), linux.asked());
        linux.freeMb(210);
        setup.goOn(false);
        assertEquals(FakeLinux.NOTHING, linux.asked());
        assertEquals("failed/desktop/80 space", says());
    }

    @Test
    public void aLostNetwork_isWaitedFor_andItGoesOnByItself() throws Exception {
        setup.on(false);
        linux.asked();
        linux.phase("pushing", 12, "downloading-rootfs");
        assertEquals("installing/download/12", says());
        net.wifi("home", false);
        failed("download-failed", "");
        assertEquals("installing/download/12 network", says());
        assertEquals(JobInfo.NETWORK_TYPE_ANY, job().getNetworkType());
        setup.goOn(false);
        assertEquals("nothing before there is a network", FakeLinux.NOTHING, linux.asked());

        net.wifi("home", true);
        LinkFiles.Progress p = files.progress();
        p.failedAt -= 6000;
        p.nextTry = System.currentTimeMillis() + 60_000;
        files.progress(p);
        setup.goOn(false);
        assertEquals(Arrays.asList(FakeLinux.SET_UP), linux.asked());
        assertEquals("installing/download/12", says());
        assertEquals("only a look now and then", PhoneLinkJob.SETUP_MS, job().getMinLatencyMillis());
    }

    @Test
    public void overMobileData_nothingIsFetched_untilThereIsWifi() throws Exception {
        net.mobileData();
        setup.on(false);
        assertFalse(linux.isChosen());
        assertEquals(FakeLinux.NOTHING, linux.asked());
        assertEquals("installing/download/0 mobile", says());
        assertTrue(setup.status().getBoolean("metered"));
        assertEquals(JobInfo.NETWORK_TYPE_UNMETERED, job().getNetworkType());
        for (int i = 0; i < 5; i++) setup.goOn(false);
        assertEquals(FakeLinux.NOTHING, linux.asked());
        assertEquals("nothing has failed", 0, files.progress().fails);

        net.wifi("home", true);
        setup.goOn(false);
        assertEquals(Arrays.asList(FakeLinux.SET_UP), linux.asked());
        assertEquals("installing/download/0", says());
    }

    @Test
    public void overMobileData_itGoesOn_whenThePersonHasSaidSo() throws Exception {
        net.mobileData();
        setup.on(false);
        setup.on(true);
        assertEquals(Arrays.asList(FakeLinux.SET_UP), linux.asked());
        assertFalse(setup.waits());
        assertEquals("installing/download/0", says());
        // That word was for this setup. The next one asks again.
        linux.ready();
        setup.ended();
        assertFalse(files.has(LinkFiles.MOBILE));
    }

    @Test
    public void aRunThatIsAboutToBegin_waitsForWifiToo_butNotForWhatIsThereAlready() throws Exception {
        setup.on(false);
        assertFalse(setup.waits());
        net.mobileData();
        assertTrue(setup.waits());
        assertEquals("mobile", setup.status().getString("problem"));
        linux.unpacked();
        linux.phase("installing-desktop", 90, "sound");
        assertFalse("everything has been fetched", setup.waits());
        // One that a person set up on the phone is that person's own business.
        files.write(LinkFiles.ON, new LinkFiles.Record(false, false).words());
        linux.phase("installing-desktop", 40, "installing:desktop");
        assertFalse(setup.waits());
    }

    @Test
    public void thePhoneLeavesItsWifi_andTheRunIsEnded() {
        setup.on(false);
        linux.phase("pushing", 5, "downloading-rootfs");
        Thread fetching = new Thread(() -> { });
        setup.leftWifi(fetching);
        assertFalse("on Wi-Fi still", fetching.isInterrupted());
        boolean[] ended = new boolean[1];
        Thread image = new Thread(() -> {
            try {
                Thread.sleep(60_000);
            } catch (InterruptedException e) {
                ended[0] = true;
            }
        });
        image.start();
        net.mobileData();
        setup.leftWifi(image);
        try {
            image.join(30_000);
        } catch (InterruptedException e) {
            throw new AssertionError(e);
        }
        assertTrue(ended[0]);
        assertEquals("told at once", LinkSetup.MOBILE, files.progress().problem);
        assertEquals(JobInfo.NETWORK_TYPE_UNMETERED, job().getNetworkType());
    }

    @Test
    public void aRunThatWaitsForWifi_isNotTheFailureOfTheOneBefore() throws Exception {
        setup.on(false);
        failed("provision-failed", "something\n");
        assertEquals("unknown", files.progress().problem);
        // Somebody presses Retry on the phone, which is on mobile data by now.
        net.mobileData();
        assertTrue(setup.waits());
        setup.ended();
        assertEquals(LinkSetup.MOBILE, files.progress().problem);
        assertEquals(1, files.progress().fails);
        net.wifi("home", true);
        assertFalse(setup.waits());
        assertEquals("", files.progress().problem);
    }

    @Test
    public void aRunThatWaitsForNothing_isEnded_andItIsTheNetworkThatWasMissing() throws Exception {
        setup.on(false);
        linux.unpacked();
        linux.atWork(true);
        linux.phase("installing-desktop", 40, "installing:desktop");
        linux.log("[*] Downloading packages\nfonts-1.0_1.x86_64.xbps: [22MB 45%] 5MB/s ETA: 00m10s\r");
        assertEquals("installing/desktop/40", says());
        linux.asked();
        setup.goOn(false);
        assertEquals("it moves", PhoneLinkJob.SETUP_MS, job().getMinLatencyMillis());

        linux.quietFor(LinkStall.FETCH_MS + 1000);
        setup.goOn(false);
        assertEquals("only the process it runs in can end it", 0, job().getMinLatencyMillis());
        assertFalse(files.progress().stalled);
        linux.inItsProcess(true);
        setup.look();
        linux.inItsProcess(false);
        assertTrue(files.progress().stalled);
        assertEquals("Linux's service begins the next run itself", FakeLinux.NOTHING, linux.asked());
        assertEquals("nothing to tell yet", "installing/desktop/40", says());

        failed("provision-failed", "");
        assertEquals("installing/desktop/40 network", says());
        assertFalse(files.progress().stalled);
    }

    @Test
    public void aSetupThatNobodyIsAt_goesOn_whateverElseKeepsTheProcess() {
        setup.on(false);
        linux.phase("pushing", 12, "downloading-rootfs");
        linux.atWork(true);
        linux.asked();
        setup.look();
        assertEquals("the service is at it", FakeLinux.NOTHING, linux.asked());

        // Android took the service, and the process is back for something else: a key to hand over, or this look.
        linux.atWork(false);
        linux.process(true);
        setup.look();
        assertEquals(Arrays.asList(FakeLinux.SET_UP), linux.asked());
    }

    @Test
    public void whatXbpsSaysOfTheNetwork_isUnderstood() throws Exception {
        setup.on(false);
        linux.unpacked();
        for (String line : new String[]{"ERROR: [reposync] failed to fetch file `https://…': Operation timed out",
                "curl: (28) Connection timed out after 30001 milliseconds", "curl: (6) Could not resolve host: repo.example"}) {
            failed("apt-install", "one\ntwo\n" + line + "\n");
            assertEquals(line, "network", setup.status().getString("problem"));
        }
        failed("apt-install", "tar: write error: No space left on device\n");
        assertEquals("space", setup.status().getString("problem"));
        failed("configure", "something nobody has seen before\n");
        assertEquals("unknown", setup.status().getString("problem"));
    }

    /**
     * A run that was killed at a bad moment can leave a Linux in which nothing starts any
     * more. The script takes its stamps away then (void_small_resume in linux-void.sh), so
     * the next try begins with the image, and that is what it is counted as.
     */
    @Test
    public void aLinuxInWhichNothingStartsAnyMore_isMadeAnew() throws Exception {
        setup.on(false);
        linux.unpacked();
        linux.phase("apt-update", 32, "apt-update");
        JSONObject before = setup.status();
        for (String stamp : new String[]{".stamp-rootfs", ".stamp-version"}) assertTrue(new File(linux.root, stamp).delete());
        failed("provision-failed", "Void: this Linux does not run any more, the next try begins with a new image");
        JSONObject s = setup.status();
        assertEquals("tried again by itself, and the bar stays where it was", "installing/update/32 unknown", says());
        assertTrue("the image is to be fetched again", s.getInt("loadMb") > before.getInt("loadMb"));
        assertTrue(s.getInt("needMb") > before.getInt("needMb"));

        linux.asked();
        later();
        net.mobileData();
        setup.goOn(false);
        assertEquals("and not over mobile data", FakeLinux.NOTHING, linux.asked());
        net.wifi("home", true);
        setup.goOn(false);
        assertEquals(Arrays.asList(FakeLinux.SET_UP), linux.asked());
    }

    @Test
    public void whatNobodyKnows_isTriedThreeTimesMore_andThenWaitsForAPerson() throws Exception {
        setup.on(false);
        linux.unpacked();
        linux.asked();
        for (int i = 0; i < 3; i++) {
            failed("configure", "something\n");
            assertEquals("installing/download/0 unknown", says());
            setup.goOn(false);
            assertEquals(FakeLinux.NOTHING, linux.asked());
            later();
            setup.goOn(false);
            assertEquals(Arrays.asList(FakeLinux.SET_UP), linux.asked());
        }
        failed("configure", "something\n");
        assertEquals("failed/download/0 unknown", says());
        assertNull(job());
        setup.goOn(false);
        assertEquals(FakeLinux.NOTHING, linux.asked());

        setup.on(false);
        assertEquals(Arrays.asList(FakeLinux.SET_UP), linux.asked());
        assertEquals("installing/download/0", says());
        assertEquals(0, files.progress().fails);
    }

    @Test
    public void theLastRun_putsTheProgramIn_andWhatShowsIt() throws Exception {
        setup.on(false);
        linux.ready();
        setup.ended();
        assertTrue(files.has(LinkFiles.PLACED));
        assertFalse(files.has(LinkFiles.PROGRESS));
        assertTrue(linux.isSmall());
        assertTrue(linux.in("usr/local/lib/oadx-phone/oadx-phone").isFile());
        assertTrue(linux.in("usr/local/lib/oadx-phone/oadx-stage").isFile());
        assertEquals("installed/-/100", says());
        JSONObject s = setup.status();
        assertTrue(s.getBoolean("small"));
        assertFalse(s.getBoolean("stays"));
        assertTrue("and it is there for the texts alone", files.record().ours);
        assertEquals(0, s.getInt("loadMb"));
        assertEquals("the setup once, and Linux after it", Arrays.asList(FakeLinux.SET_UP, FakeLinux.DESKTOP), linux.asked());
    }

    @Test
    public void aLinuxWithADesktopThatWasBegunForTheTexts_isThePersonsOnceItIsFinished() throws Exception {
        // As the app before this one began it, and an update came in the middle.
        linux.chosen("void", true);
        files.write(LinkFiles.ON, new LinkFiles.Record(true, false).words());
        linux.phase("installing-desktop", 50, "installing:mesa");
        assertFalse(setup.status().getBoolean("small"));
        assertFalse("off would take it away still", setup.status().getBoolean("stays"));
        linux.ready();
        setup.ended();
        assertFalse(files.record().ours);
        assertTrue(setup.status().getBoolean("stays"));
        linux.asked();
        setup.off();
        assertEquals("a finished Linux stays", FakeLinux.NOTHING, linux.asked());
        assertTrue(linux.isChosen());
        assertTrue("and that is still said", setup.status().getBoolean("stays"));
        assertFalse(linux.in("usr/local/lib/oadx-phone").exists());
        assertTrue(linux.in("usr/bin").isDirectory());
    }

    // ── off ──

    private static final String TEXTS = "root/.local/share/oadx-phone/";

    /** "Turn on" on a phone without Linux, all of it done, and Messages used for a while. */
    private void smallAndUsed() {
        setup.on(false);
        linux.packages("what the setup brings");
        linux.ready();
        setup.ended();
        for (String f : new String[]{"messages.db", "outbox-texts.jsonl", "outbox-7.jpg", "drafts.json", "settings.json"}) {
            linux.wrote(TEXTS + f, "my " + f);
        }
        linux.asked();
    }

    private String read(File f) throws Exception {
        return new String(java.nio.file.Files.readAllBytes(f.toPath()), java.nio.charset.StandardCharsets.UTF_8);
    }

    /** What the service does with the uninstall that was asked for. */
    private void gone() {
        setup.removing();
        linux.wiped();
        setup.removed();
    }

    @Test
    public void aSmallLinux_goesWithOff_andWhatWasNotSentYetWaitsForTheNextOne() throws Exception {
        smallAndUsed();
        assertTrue(setup.status().getBoolean("small"));
        assertFalse(setup.status().getBoolean("stays"));
        setup.off();
        assertFalse(files.on());
        assertEquals(Arrays.asList(FakeLinux.UNINSTALL), linux.asked());
        assertTrue(linux.isRemoving());
        assertEquals("missing/-/0", says());
        assertFalse(setup.status().getBoolean("stays"));
        assertTrue("cut off in the middle, it is to be finished", setup.sticky());
        gone();
        assertFalse(setup.sticky());
        assertFalse("nothing is chosen, as before", linux.isChosen());
        assertFalse(linux.isUninstalled());
        assertFalse(linux.root.exists());
        assertFalse(setup.unfinished());
        File kept = LinkGuest.kept(app);
        assertArrayEquals("nothing of what has come in", new String[]{"drafts.json", "off", "outbox-7.jpg", "outbox-texts.jsonl", "settings.json"},
                names(kept));

        setup.on(false);
        assertEquals("none\nvoid\nsmall", linux.choice());
        assertTrue("until there is a Linux to put it into", kept.isDirectory());
        linux.ready();
        setup.ended();
        assertFalse(kept.exists());
        assertEquals("my outbox-texts.jsonl", read(linux.in(TEXTS + "outbox-texts.jsonl")));
        assertEquals("my outbox-7.jpg", read(linux.in(TEXTS + "outbox-7.jpg")));
        assertEquals("my drafts.json", read(linux.in(TEXTS + "drafts.json")));
        assertEquals("my settings.json", read(linux.in(TEXTS + "settings.json")));
        assertTrue("so nothing that waited is sent by itself", linux.in(TEXTS + "off").isFile());
        assertFalse(linux.in(TEXTS + "messages.db").exists());
    }

    private static String[] names(File dir) {
        String[] names = dir.list();
        Arrays.sort(names);
        return names;
    }

    @Test
    public void offOnAPhoneWhereAPersonHadUninstalledLinux_isSuchAPhoneAgain() throws Exception {
        linux.chosen("ubuntu", true);
        linux.uninstalled(true);
        smallAndUsed();
        setup.off();
        gone();
        assertTrue(linux.isUninstalled());
        assertEquals("missing/-/0", says());
    }

    @Test
    public void offThatWasCutOff_isFinishedLater_whereverThatWas() throws Exception {
        // Written down that Linux goes, and nothing was asked of the service yet.
        smallAndUsed();
        linux.wrote(TEXTS + "off", "");
        assertTrue(files.becomes(LinkFiles.ON, LinkFiles.UNDO));
        assertTrue(setup.unfinished());
        assertFalse(setup.status().getBoolean("stays"));
        setup.resume("a restart");
        assertEquals(Arrays.asList(FakeLinux.UNINSTALL), linux.asked());
        assertTrue(linux.isRemoving());

        // Half of what is to be kept is out, and the app is ended again.
        setup.removing();
        File kept = LinkGuest.kept(app);
        assertTrue(new File(kept, "drafts.json").renameTo(linux.in(TEXTS + "drafts.json")));
        linux.process(false);
        setup.resume("a restart");
        assertEquals("the service has it still to do", Arrays.asList(FakeLinux.UNINSTALL), linux.asked());
        setup.removing();
        assertArrayEquals(new String[]{"drafts.json", "off", "outbox-7.jpg", "outbox-texts.jsonl", "settings.json"}, names(kept));

        // All of Linux has gone, and nobody was told any more.
        linux.wiped();
        setup.removing();
        assertEquals("nothing there takes the place of what is kept", 5, names(kept).length);
        assertTrue(setup.unfinished());
        setup.resume("a restart");
        assertFalse(files.has(LinkFiles.UNDO));
        assertFalse(linux.isUninstalled());
        assertFalse(setup.unfinished());
        assertEquals(FakeLinux.NOTHING, linux.asked());
        assertEquals(5, names(kept).length);
    }

    @Test
    public void onAgainBeforeAnythingOfItWent_goesOnWithThatLinux() throws Exception {
        smallAndUsed();
        assertTrue(files.becomes(LinkFiles.ON, LinkFiles.UNDO));
        setup.on(false);
        assertTrue(files.on());
        assertFalse(files.has(LinkFiles.UNDO));
        assertEquals("nothing is uninstalled, and nothing set up", Arrays.asList(FakeLinux.DESKTOP), linux.asked());
        assertEquals("installed/-/100", says());
        setup.off();
        assertEquals("and it still goes with off", Arrays.asList(FakeLinux.UNINSTALL), linux.asked());
        linux.wiped();
        setup.on(false);
        assertFalse(files.has(LinkFiles.UNDO));
        assertEquals("a new one", Arrays.asList(FakeLinux.SET_UP), linux.asked());
        assertEquals("none\nvoid\nsmall", linux.choice());
    }

    @Test
    public void onAgainWhileTheSmallOneGoes_getsANewOne_withWhatWasKept() throws Exception {
        smallAndUsed();
        setup.off();
        setup.on(false);
        linux.asked();
        gone();
        assertEquals(Arrays.asList(FakeLinux.SET_UP), linux.asked());
        assertTrue(files.on());
        linux.ready();
        setup.ended();
        assertEquals("my drafts.json", read(linux.in(TEXTS + "drafts.json")));
        assertFalse(setup.status().getBoolean("stays"));
    }

    /** Off leaves this Linux on the phone, without Messages. */
    private void staysWithoutMessages() throws Exception {
        linux.asked();
        setup.off();
        assertFalse(files.on());
        assertEquals(FakeLinux.NOTHING, linux.asked());
        assertFalse(files.has(LinkFiles.UNDO));
        assertTrue(linux.isSmall());
        assertFalse(linux.in("usr/local/lib/oadx-phone").exists());
        assertFalse(linux.in(TEXTS + "messages.db").exists());
        assertEquals("my outbox-texts.jsonl", read(linux.in(TEXTS + "outbox-texts.jsonl")));
        JSONObject s = setup.status();
        assertTrue(s.getBoolean("stays"));
        assertTrue(s.getBoolean("small"));
        assertEquals("installed/-/100", says());
    }

    @Test
    public void aSmallLinuxWithAFileOfAPersons_stays() throws Exception {
        smallAndUsed();
        linux.wrote("root/.bash_history", "what a program writes down for itself");
        linux.wrote("root/.config/one/two", "the same");
        assertTrue(linux.in("root/Desktop/LinuxOnDeX").mkdirs());
        assertTrue(linux.in("root/storage").mkdirs());
        new LinkGuest(app, new CarriedFiles()).lookWhose();
        assertFalse(setup.status().getBoolean("stays"));

        File picture = linux.wrote("root/Downloads/picture.jpg", "a picture out of a text");
        assertFalse("looked at when Linux starts, and not at every question", setup.status().getBoolean("stays"));
        staysWithoutMessages();

        // Switched on again it is the same Linux, and goes once nothing of anybody's is in it.
        setup.on(false);
        assertEquals("installed/-/100", says());
        assertTrue(picture.delete());
        assertTrue("what the card says is kept to", setup.status().getBoolean("stays"));
        new LinkGuest(app, new CarriedFiles()).lookWhose();
        assertFalse(setup.status().getBoolean("stays"));
        linux.asked();
        setup.off();
        assertEquals(Arrays.asList(FakeLinux.UNINSTALL), linux.asked());
    }

    @Test
    public void aSmallLinuxInWhichAPersonHasInstalledSomething_stays_alsoAfterAnUpdateOfOurs() throws Exception {
        smallAndUsed();
        linux.packages("what the setup brings, and an editor");
        // The app is updated, and its setup writes the same list.
        assertFalse(setup.waits());
        linux.packages("what the setup brings, an editor, and something new of ours");
        linux.ready();
        setup.ended();
        assertTrue(setup.status().getBoolean("stays"));
        staysWithoutMessages();
    }

    @Test
    public void aSmallLinuxThatOnlyOurSetupHasChanged_goes() throws Exception {
        smallAndUsed();
        assertFalse(setup.waits());
        linux.packages("what the setup brings, and something new of ours");
        linux.ready();
        setup.ended();
        linux.asked();
        setup.off();
        assertEquals(Arrays.asList(FakeLinux.UNINSTALL), linux.asked());
    }

    @Test
    public void whatTheSetupItselfLeavesWherePeoplePutTheirs_isNobodys() throws Exception {
        setup.on(false);
        linux.wrote("root/Desktop/Shared files.desktop", "an icon");
        linux.wrote("opt/something/of/the/image", "the same");
        linux.ready();
        setup.ended();
        LinkGuest guest = new LinkGuest(app, new CarriedFiles());
        guest.lookWhose();
        assertFalse(setup.status().getBoolean("stays"));
        // The next run of it finds a person's file there, and that does not become one of its own.
        linux.wrote("opt/something/else", "a program from elsewhere");
        setup.waits();
        setup.ended();
        guest.lookWhose();
        assertTrue(setup.status().getBoolean("stays"));
    }

    @Test
    public void aSmallLinuxThatIsReachedFromAComputer_stays() throws Exception {
        smallAndUsed();
        linux.remoteAccess(true);
        assertTrue(setup.status().getBoolean("stays"));
        staysWithoutMessages();
        linux.remoteAccess(false);
        assertTrue("off already, so nothing takes it away", setup.status().getBoolean("stays"));
    }

    @Test
    public void aSmallLinuxThatIsGettingItsDesktop_isThePersons() throws Exception {
        smallAndUsed();
        linux.addDesktop();
        JSONObject s = setup.status();
        assertFalse(s.getBoolean("small"));
        assertTrue(s.getBoolean("stays"));
        linux.phase("installing-desktop", 50, "installing:xfwm4");
        linux.atWork(true);
        net.mobileData();
        assertFalse("the person has read on the phone how much it is", setup.waits());
        setup.off();
        assertEquals(FakeLinux.NOTHING, linux.asked());
        assertTrue(linux.isChosen());
        assertEquals("none\nvoid", linux.choice());
    }

    /** ...also when that person was so quick that Messages is not in it yet. */
    @Test
    public void aDesktopAskedForBeforeMessagesIsIn_isThePersonsToo() throws Exception {
        setup.on(false);
        linux.ready();
        linux.addDesktop();
        linux.phase("installing-desktop", 50, "installing:xfwm4");
        linux.atWork(true);
        linux.asked();
        setup.off();
        assertEquals(FakeLinux.NOTHING, linux.asked());
        assertEquals("none\nvoid", linux.choice());
    }

    @Test
    public void aSmallLinuxThatHasGotItsDesktop_isALinuxLikeAnyOther() throws Exception {
        smallAndUsed();
        linux.addDesktop();
        linux.ready();
        setup.ended();
        assertFalse(files.record().ours);
        assertTrue(linux.in("root/Desktop/oadx-messages.desktop").isFile());
        assertFalse(linux.in("usr/local/lib/oadx-phone/oadx-stage").exists());
        assertTrue(setup.status().getBoolean("stays"));
        assertFalse(setup.status().getBoolean("small"));
        linux.asked();
        setup.off();
        assertEquals(FakeLinux.NOTHING, linux.asked());
        assertFalse("its icon goes, as it always has", linux.in("root/Desktop/oadx-messages.desktop").exists());
    }

    @Test
    public void whoUninstallsLinuxOnThePhone_getsWhatWasAsked_allOfItGoes() throws Exception {
        smallAndUsed();
        gone();
        assertFalse(files.on());
        assertFalse("everything in it was to be deleted", LinkGuest.kept(app).exists());
        assertTrue("the person's word stands", linux.isUninstalled());
    }

    @Test
    public void offInTheMiddleOfItsOwnSetup_leavesThePhoneAsItWas() throws Exception {
        setup.on(false);
        linux.atWork(true);
        linux.phase("installing-desktop", 50, "installing:mesa");
        says();
        linux.asked();
        setup.off();
        assertFalse(files.on());
        assertEquals(Arrays.asList(FakeLinux.UNINSTALL), linux.asked());
        assertTrue(linux.isRemoving());
        assertEquals("missing/-/0", says());
        assertTrue("cut off in the middle, the clearing away is to be finished", setup.sticky());
        linux.wiped();
        setup.removed();
        assertFalse(setup.sticky());
        assertFalse("nothing is chosen, as before", linux.isChosen());
        assertFalse(linux.isUninstalled());
        assertEquals("missing/-/0", says());
        assertEquals(FakeLinux.NOTHING, linux.asked());
    }

    @Test
    public void aPhoneThatHadLinuxTakenOff_isSuchAPhoneAgain() {
        linux.chosen("ubuntu", true);
        linux.uninstalled(true);
        setup.on(false);
        assertEquals("none\nvoid\nsmall", linux.choice());
        assertFalse(linux.isUninstalled());
        setup.off();
        linux.wiped();
        setup.removed();
        assertTrue(linux.isUninstalled());
    }

    @Test
    public void onAgainWhileTheOldOneGoes_goesOnAfterwards() throws Exception {
        setup.on(false);
        linux.phase("installing-desktop", 50, "installing:mesa");
        linux.atWork(true);
        says();
        setup.off();
        setup.on(false);
        assertEquals("installing/download/0", says());
        linux.asked();
        linux.wiped();
        setup.removed();
        assertEquals("none\nvoid\nsmall", linux.choice());
        assertEquals(Arrays.asList(FakeLinux.SET_UP), linux.asked());
        assertTrue(files.on());
        assertTrue(files.record().ours);
        assertEquals("installing/download/0", says());
    }

    @Test
    public void linuxUninstalledOnThePhone_isTheEndOfTheTexts() throws Exception {
        linux.chosen("void", true);
        linux.ready();
        setup.on(false);
        linux.asked();
        linux.wiped();
        setup.removed();
        assertFalse(files.on());
        assertEquals(FakeLinux.NOTHING, linux.asked());
        assertEquals("missing/-/0", says());
        assertTrue("the person's word stands", linux.isUninstalled());
    }

    // ── the first start ──

    /** Everything after which this phone looks whether there is something to do. */
    private void everyReasonToLook() {
        setup.goOn(false);
        setup.look();
        setup.resume("a restart");
        setup.ended();
        setup.on(false);
    }

    /** Whoever pressed "Turn on" has walked away, and the computer may be off. */
    @Test
    public void theEndOfTheSetup_startsLinux_onceAndNotAgainstAPerson() throws Exception {
        setup.on(false);
        linux.asked();
        linux.ready();
        setup.ended();
        assertEquals(Arrays.asList(FakeLinux.DESKTOP), linux.asked());
        assertFalse("it is on its way", setup.unfinished());
        assertTrue("and brought back, should Android take it", setup.sticky());
        assertEquals(PhoneLinkJob.DESKTOP_MS, job().getMinLatencyMillis());

        closedByAPerson();
        everyReasonToLook();
        assertEquals(FakeLinux.NOTHING, linux.asked());
        assertFalse(setup.sticky());
    }

    @Test
    public void aLinuxAtRest_isStartedByTheClickToo_andByTheNextOneAfterOff() {
        linux.chosen("void", true);
        linux.ready();
        setup.on(false);
        assertEquals(Arrays.asList(FakeLinux.DESKTOP), linux.asked());
        closedByAPerson();
        everyReasonToLook();
        assertEquals(FakeLinux.NOTHING, linux.asked());
        setup.off();
        assertEquals(FakeLinux.NOTHING, linux.asked());
        setup.on(false);
        assertEquals(Arrays.asList(FakeLinux.DESKTOP), linux.asked());
    }

    @Test
    public void oneThatRunsAlready_isLeftAlone_andStaysClosedWhenAPersonClosesIt() throws Exception {
        linux.chosen("void", true);
        linux.ready();
        linux.desktopUp();
        setup.on(false);
        assertEquals(FakeLinux.NOTHING, linux.asked());
        linux.close();
        closedByAPerson();
        everyReasonToLook();
        assertEquals(FakeLinux.NOTHING, linux.asked());
    }

    @Test
    public void theFirstStart_isMadeUpFor_whereverTheAppWasEnded() throws Exception {
        linux.chosen("void", true);
        linux.ready();
        // Messages had just been put into it.
        files.write(LinkFiles.ON, new LinkFiles.Record(false, false).words());
        assertTrue(new LinkGuest(app, new CarriedFiles()).putInPlace());
        setup.resume("a restart");
        assertEquals(Arrays.asList(FakeLinux.DESKTOP), linux.asked());
        // It was written down that Linux is to be started, and nothing was asked of the service.
        files.sessionIsDue();
        setup.look();
        assertEquals("by the job", Arrays.asList(FakeLinux.DESKTOP), linux.asked());
        files.sessionIsDue();
        assertTrue(setup.unfinished());
        PhoneLink.goOnLater(app);
        until("the computer's question does it", () -> linux.asked().equals(Arrays.asList(FakeLinux.DESKTOP)));
        assertFalse(setup.unfinished());
    }

    @Test
    public void aFirstStartThatAndroidRefuses_isTriedAgainByTheJob() {
        linux.chosen("void", true);
        linux.ready();
        Context refusing = new ContextWrapper(app) {
            @Override
            public ComponentName startForegroundService(Intent service) {
                return null;
            }
        };
        new LinkSetup(refusing, new LinkGuest(app, new CarriedFiles())).on(false);
        assertEquals(FakeLinux.NOTHING, linux.asked());
        assertEquals(PhoneLinkJob.DESKTOP_MS, job().getMinLatencyMillis());
        startedMinutesAgo(15);
        setup.look();
        assertEquals(Arrays.asList(FakeLinux.DESKTOP), linux.asked());
    }

    @Test
    public void whatKeepsLinuxClosedAfterARestart_keepsItClosedHereToo() {
        linux.chosen("void", true);
        linux.readyBefore();
        files.write(LinkFiles.ON, new LinkFiles.Record(false, false).words());
        files.sessionIsDue();
        setup.back("an update to bring in first");
        assertEquals(FakeLinux.NOTHING, linux.asked());
        linux.ready();
        linux.removing();
        setup.back("an uninstall that goes on");
        setup.ended();
        assertEquals(FakeLinux.NOTHING, linux.asked());
        assertTrue(files.has(LinkFiles.SESSION));
    }

    /** "Linux is closed on your phone" is what a computer makes of "installed" with nothing in the way. */
    @Test
    public void untilLinuxIsUp_nobodyIsToldThatItIsClosed() throws Exception {
        try (FakeHelper helper = new FakeHelper(app)) {
            setup.on(false);
            until("the helper is seen", () -> link().equals("ready"));
            // The script has ended, and the service is still busy with the end of that run.
            linux.ready();
            assertEquals("installed/-/100", says());
            assertEquals("starting", link());
            setup.ended();
            assertEquals("starting", link());
            files.sessionIsDue();
            assertEquals("nor when nobody has started it yet", "starting", link());
            linux.desktopUp();
            assertEquals("running/-/100", says());
            assertEquals("ready", link());

            linux.close();
            startedMinutesAgo(600);
            assertEquals("the phone was restarted, and has not looked yet", "starting", link());
            setup.resume("a restart");
            assertEquals("on its way back", "starting", link());
            startedMinutesAgo(3);
            assertEquals("it did not come, and the next look tries it again", "starting", link());
            files.session(3, System.currentTimeMillis(), 0);
            startedMinutesAgo(3);
            assertEquals("it did not come again and again", "ready", link());
            closedByAPerson();
            assertEquals("installed/-/100", says());
            assertEquals("ready", link());
        }
    }

    /** The card on the computer opens Messages by itself, in the same second. That there is one session then, see LinuxSmallSessionTest. */
    @Test
    public void theStartOfOurOwn_andThenOpen() throws Exception {
        setup.on(false);
        linux.ready();
        setup.ended();
        linux.asked();
        assertNull(setup.open());
        assertEquals(Arrays.asList(FakeLinux.DESKTOP), linux.asked());
        linux.desktopUp();
        assertNull("the same a second later", setup.open());
        assertEquals(FakeLinux.NOTHING, linux.asked());
        assertTrue("whoever starts it, Messages comes to the front", files.has(LinkFiles.OPEN));
        assertTrue(files.has(LinkFiles.SESSION));
    }

    @Test
    public void open_andThenTheStartOfOurOwn() throws Exception {
        setup.on(false);
        linux.asked();
        linux.atWork(true);
        linux.ready();
        assertNull("the script has ended, and the service is still busy with it", setup.open());
        assertEquals(Arrays.asList(FakeLinux.DESKTOP), linux.asked());
        setup.ended();
        assertEquals(Arrays.asList(FakeLinux.DESKTOP), linux.asked());
        assertTrue(files.has(LinkFiles.OPEN));
        assertTrue(files.has(LinkFiles.SESSION));
    }

    // ── a window on the computer that finds no desktop ──

    /** Linux ran for hours until the phone was restarted, and the phone has not looked after it yet. */
    private void restarted() {
        linux.chosen("void", true);
        linux.ready();
        setup.on(false);
        startedMinutesAgo(600);
        linux.asked();
    }

    /** One that was open all the time asks for the picture, maybe sooner than the phone starts Linux. */
    @Test
    public void aWindowIsToldThatADesktopComes_andStartsNothingByAsking() throws Exception {
        restarted();
        String mark = files.read(LinkFiles.SESSION);
        assertTrue(setup.comesUp());
        assertEquals(FakeLinux.NOTHING, linux.asked());
        assertEquals(mark, files.read(LinkFiles.SESSION));
        setup.resume("a restart");
        assertTrue("on its way", setup.comesUp());
        linux.desktopUp();
        assertTrue("its script runs, and has not said so yet", setup.comesUp());
    }

    @Test
    public void noneComes_whereAPersonHasClosedIt_orWhereItFellOverAgainAndAgain() {
        restarted();
        files.session(3, System.currentTimeMillis(), 0);
        startedMinutesAgo(3);
        assertFalse(setup.comesUp());
        files.session(2, System.currentTimeMillis(), 0);
        startedMinutesAgo(3);
        assertTrue("once more", setup.comesUp());
        closedByAPerson();
        assertFalse(setup.comesUp());
    }

    @Test
    public void noneComes_beforeWhatAnUpdateBrings() {
        restarted();
        linux.readyBefore();
        assertFalse("that may have to wait for Wi-Fi", setup.comesUp());
    }

    @Test
    public void noneComes_whileLinuxIsBeingUninstalled() {
        restarted();
        linux.removing();
        assertFalse(setup.comesUp());
    }

    @Test
    public void noneComes_withTheTextsOff() {
        linux.chosen("void", true);
        linux.ready();
        assertFalse(setup.comesUp());
    }

    // ── open, and back again ──

    @Test
    public void open_startsTheDesktop_orSaysWhyNot() throws Exception {
        assertEquals("off", setup.open());
        setup.on(false);
        linux.phase("pushing", 3, "downloading-rootfs");
        assertEquals("setup", setup.open());
        linux.ready();
        setup.ended();
        linux.asked();
        assertNull(setup.open());
        assertEquals(Arrays.asList(FakeLinux.DESKTOP), linux.asked());
        assertTrue(files.has(LinkFiles.OPEN));
        linux.desktopUp();
        assertNull(setup.open());
        assertEquals(FakeLinux.NOTHING, linux.asked());
    }

    @Test
    public void theDesktopThatWasCutOff_comesBack_aFewTimes() throws Exception {
        linux.chosen("void", true);
        linux.ready();
        setup.on(false);
        linux.asked();
        closedByAPerson();
        setup.resume("a restart");
        assertEquals(FakeLinux.NOTHING, linux.asked());

        files.session(0, System.currentTimeMillis(), 0);
        assertTrue(setup.sticky());
        for (int i = 0; i < 3; i++) {
            setup.resume(LinkSetup.TAKEN);
            assertEquals(Arrays.asList(FakeLinux.DESKTOP), linux.asked());
        }
        setup.resume(LinkSetup.TAKEN);
        assertEquals("not at once and again for ever", FakeLinux.NOTHING, linux.asked());
        assertTrue(files.has(LinkFiles.SESSION));

        // An hour later it is tried again, and if that was no better, after two hours, and so on.
        files.session(3, System.currentTimeMillis() - 61 * 60_000, 0);
        setup.resume(LinkSetup.TAKEN);
        assertEquals(Arrays.asList(FakeLinux.DESKTOP), linux.asked());
        assertEquals(1, files.json(LinkFiles.SESSION).getInt("n"));
        files.session(3, System.currentTimeMillis() - 61 * 60_000, 1);
        setup.back(LinkSetup.FELL);
        assertEquals(FakeLinux.NOTHING, linux.asked());
        files.session(3, System.currentTimeMillis() - 121 * 60_000, 1);
        setup.back(LinkSetup.FELL);
        assertEquals(Arrays.asList(FakeLinux.DESKTOP), linux.asked());
        assertEquals(2, files.json(LinkFiles.SESSION).getInt("longer"));
        // One that ran well for hours after that starts from the beginning.
        files.session(1, System.currentTimeMillis() - 9 * 60 * 60_000, 2);
        setup.back(LinkSetup.FELL);
        assertEquals(Arrays.asList(FakeLinux.DESKTOP), linux.asked());
        assertEquals(0, files.json(LinkFiles.SESSION).getInt("longer"));
    }

    @Test
    public void aDesktopThatAndroidTook_isBroughtBackByTheNextLook_butNotForEver() {
        linux.chosen("void", true);
        linux.ready();
        setup.on(false);
        linux.asked();
        closedByAPerson();
        setup.waitOn();
        assertNull("nothing there that Android could take", job());

        files.session(0, System.currentTimeMillis(), 0);
        setup.waitOn();
        assertEquals(PhoneLinkJob.DESKTOP_MS, job().getMinLatencyMillis());
        setup.look();
        assertEquals("it may be coming still", FakeLinux.NOTHING, linux.asked());
        for (int i = 0; i < 3; i++) {
            startedMinutesAgo(15);
            setup.look();
            assertEquals(Arrays.asList(FakeLinux.DESKTOP), linux.asked());
        }
        startedMinutesAgo(15);
        setup.look();
        assertEquals(FakeLinux.NOTHING, linux.asked());
        assertTrue("later on", files.has(LinkFiles.SESSION));
    }

    /** The desktop was started last so long ago. */
    private void startedMinutesAgo(int minutes) {
        try {
            files.write(LinkFiles.SESSION, files.json(LinkFiles.SESSION)
                    .put("at", System.currentTimeMillis() - TimeUnit.MINUTES.toMillis(minutes)).toString());
        } catch (JSONException e) {
            throw new AssertionError(e);
        }
    }

    @Test
    public void aDesktopThatNobodyLooksAfterAnyMore_isBroughtBackWhenTheComputerAsks() throws Exception {
        linux.chosen("void", true);
        linux.ready();
        setup.on(false);
        linux.asked();
        closedByAPerson();
        assertFalse(setup.unfinished());

        // The app was ended by force, and with that its looks as well.
        files.session(0, System.currentTimeMillis(), 0);
        assertFalse("it may be coming still", setup.unfinished());
        startedMinutesAgo(3);
        assertTrue(setup.unfinished());
        PhoneLink.goOnLater(app);
        until("the desktop is started", () -> linux.asked().equals(Arrays.asList(FakeLinux.DESKTOP)));
        assertFalse(setup.unfinished());
        startedMinutesAgo(3);
        linux.desktopUp();
        assertFalse(setup.unfinished());
    }

    @Test
    public void withLinuxAtRest_itIsLookedAtOnceADay_andADesktopThatStartsIsLookedAtSooner() throws Exception {
        linux.chosen("void", true);
        linux.ready();
        FakeHelper.paired(app);
        setup.on(false);
        closedByAPerson();
        setup.waitOn();
        assertEquals(PhoneLinkJob.IDLE_MS, job().getMinLatencyMillis());
        files.session(0, System.currentTimeMillis(), 0);
        setup.waitOn();
        assertEquals(PhoneLinkJob.DESKTOP_MS, job().getMinLatencyMillis());
        files.remove(LinkFiles.SESSION);
        setup.waitOn();
        assertEquals("the look that is planned finds out", PhoneLinkJob.DESKTOP_MS, job().getMinLatencyMillis());
    }

    @Test
    public void withLinuxAtRest_aLateYesToAndroidsQuestion_isLookedForEachHour() throws Exception {
        linux.chosen("void", true);
        linux.ready();
        FakeHelper.paired(app);
        net.wifi("home", true);
        new LinkWifis(files).closed(PhoneLinkHost.wifi(app));
        setup.on(false);
        closedByAPerson();
        setup.waitOn();
        assertEquals(TimeUnit.HOURS.toMillis(1), job().getMinLatencyMillis());
    }

    @Test
    public void theJob_looks_andPlansItsNextLook() throws Exception {
        setup.on(false);
        linux.phase("pushing", 12, "downloading-rootfs");
        linux.asked();
        // The one that runs now is over when this is asked again.
        app.getSystemService(JobScheduler.class).cancelAll();
        PhoneLinkJob job = Robolectric.buildService(PhoneLinkJob.class).create().get();
        assertTrue(job.onStartJob(null));
        until("the look is over", () -> shadowOf(job).getIsJobFinished());
        assertFalse("its next look is a job of its own", shadowOf(job).getIsRescheduleNeeded());
        until("the setup goes on", () -> linux.asked().equals(Arrays.asList(FakeLinux.SET_UP)));
        until("the next look is planned", () -> {
            shadowOf(Looper.getMainLooper()).idle();
            return job() != null;
        });
        assertEquals(PhoneLinkJob.SETUP_MS, job().getMinLatencyMillis());
    }

    @Test
    public void theEndOfASessionWithTheComputer_orARestart_neverCounts() {
        linux.chosen("void", true);
        linux.ready();
        setup.on(false);
        linux.asked();
        files.session(0, System.currentTimeMillis(), 0);
        for (int i = 0; i < 10; i++) {
            setup.resume("the computer has left");
            assertEquals(Arrays.asList(FakeLinux.DESKTOP), linux.asked());
        }
        assertTrue(files.has(LinkFiles.SESSION));
    }

    @Test
    public void aTryThatWaits_isWaitedForAgain_afterTheAppWasEnded() {
        setup.on(false);
        linux.asked();
        linux.phase("error", 0, "provision-failed");
        setup.ended();
        assertNotNull(job());
        // A forced stop takes an app's jobs with it.
        app.getSystemService(JobScheduler.class).cancelAll();
        setup.resume("the computer has left");
        assertNotNull(job());
        assertEquals("not before its time", FakeLinux.NOTHING, linux.asked());
    }

    @Test
    public void anUpdateThatChangesLinux_isBroughtInFirst_andThenTheDesktopComesBack() {
        linux.chosen("void", true);
        linux.ready();
        setup.on(false);
        linux.asked();

        // The app was updated: its processes are gone, and Linux was set up by the build before.
        linux.readyBefore();
        assertTrue(setup.unfinished());
        setup.resume("an update");
        assertEquals("not the desktop yet", Arrays.asList(FakeLinux.SET_UP), linux.asked());
        assertEquals("setup", setup.open());
        assertEquals(Arrays.asList(FakeLinux.SET_UP), linux.asked());

        linux.ready();
        setup.ended();
        assertEquals(Arrays.asList(FakeLinux.DESKTOP), linux.asked());
        assertFalse(setup.unfinished());
    }

    @Test
    public void anUpdateThatChangesLinux_startsNothing_whereNoDesktopRan() {
        linux.chosen("void", true);
        linux.readyBefore();
        setup.on(false);
        assertEquals("an old one: what is new comes first", Arrays.asList(FakeLinux.SET_UP), linux.asked());
        linux.ready();
        setup.ended();
        assertEquals("and that was a click on the computer", Arrays.asList(FakeLinux.DESKTOP), linux.asked());

        closedByAPerson();
        linux.readyBefore();
        setup.resume("an update");
        assertEquals(Arrays.asList(FakeLinux.SET_UP), linux.asked());
        linux.ready();
        setup.ended();
        assertEquals(FakeLinux.NOTHING, linux.asked());
    }

    @Test
    public void switchedOff_nothingComesBack() {
        linux.chosen("void", true);
        linux.ready();
        files.session(0, System.currentTimeMillis(), 0);
        assertFalse(setup.sticky());
        setup.resume("a restart");
        assertEquals(FakeLinux.NOTHING, linux.asked());
        assertFalse(files.has(LinkFiles.SESSION));
    }
}
