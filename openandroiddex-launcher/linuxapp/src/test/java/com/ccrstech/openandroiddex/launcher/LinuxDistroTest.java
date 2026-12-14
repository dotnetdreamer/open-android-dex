package com.ccrstech.openandroiddex.launcher;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.os.Build;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.util.ReflectionHelpers;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

/** The files shared between LinuxOnDroid's chooser, service and guest scripts. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34)
public class LinuxDistroTest {
    private Context app;
    private Path root;
    private Path selection;

    @Before
    public void phone() {
        BrowserTestKit.phone();
        app = RuntimeEnvironment.getApplication();
        root = Linux.root(app).toPath();
        selection = app.getFilesDir().toPath().resolve("linux-apps");
    }

    private static void put(Path file, String text) throws IOException {
        Files.write(file, text.getBytes(java.nio.charset.StandardCharsets.UTF_8));
    }

    private void state(String phase) throws IOException {
        Files.createDirectories(root);
        put(root.resolve("state.env"), "VERSION=" + Linux.PAYLOAD_VERSION
                + "\nFEATURES=" + Linux.FEATURE_LEVEL + "\nPHASE=" + phase + "\n");
    }

    /**
     * The binaries of apps that made it into the guest. A ready guest's ticked
     * apps are there unless one failed: needsProvision retries a ticked app
     * that is missing (Linux.missingRuns).
     */
    private void bins(String... inRootfs) throws IOException {
        for (String p : inRootfs) {
            Path f = root.resolve("rootfs").resolve(p);
            Files.createDirectories(f.getParent());
            put(f, "");
        }
    }

    @Test
    public void everyOptionHasDistinctPinnedImagesForEachSupportedAbi() {
        Set<String> ids = new HashSet<>(), urls = new HashSet<>(), hashes = new HashSet<>();
        for (LinuxDistro distro : LinuxDistro.options()) {
            assertTrue(ids.add(distro.id));
            for (String abi : List.of("arm64-v8a", "armeabi-v7a", "x86_64")) {
                LinuxDistro.Image image = distro.image(abi);
                assertNotNull(distro + " " + abi, image);
                assertTrue(image.url, image.url.startsWith("https://"));
                assertTrue(image.url, urls.add(image.url));
                assertTrue(image.url, image.sha256.matches("[0-9a-f]{64}"));
                assertTrue(image.url, hashes.add(image.sha256));
            }
            assertNull(distro.image("x86"));
            assertNull(distro.image(""));
        }
        assertTrue(ids.containsAll(List.of("ubuntu", "bookworm", "trixie", "alpine", "void")));
        assertFalse(ids.contains(LinuxDistro.UNKNOWN.id));
        assertTrue(LinuxDistro.UBUNTU.image("armeabi-v7a").url.endsWith("-armhf.tar.gz"));
        assertTrue(LinuxDistro.ALPINE.image("armeabi-v7a").url.endsWith("-armv7.tar.gz"));
        assertTrue(LinuxDistro.VOID.image("arm64-v8a").url.contains("void-aarch64-"));
    }

    @Test
    public void aGuestPredatingTheChooserStaysReadyAndCannotBeReplaced() throws IOException {
        Files.createDirectories(root.resolve("rootfs"));
        bins("usr/bin/firefox", "usr/bin/chromium", "opt/vscode/bin/code", "usr/bin/git");
        put(root.resolve(".stamp-vscode"), String.valueOf(Linux.FEATURE_LEVEL));
        state("ready");
        assertEquals(LinuxDistro.UBUNTU, LinuxDistro.selected(app));
        assertEquals("firefox chromium code git", Linux.apps(app));
        assertFalse(Linux.needsAppChoice(app));
        assertFalse(Linux.needsProvision(app));
        assertFalse(Linux.select(app, LinuxDistro.ALPINE, List.of("git")));
        assertFalse(Files.exists(selection));
        assertFalse(Linux.needsProvision(app));
    }

    @Test
    public void oneLineSelectionStillMeansUbuntuAndKeepsTheOriginalApps() throws IOException {
        put(selection, "firefox git\n");
        assertEquals(LinuxDistro.UBUNTU, LinuxDistro.selected(app));
        assertEquals("firefox git", Linux.apps(app));
        assertTrue(Linux.setApps(app, List.of("git", "firefox", "code", "intellij")));
        assertEquals("firefox code git intellij", Linux.selection(app));
    }

    @Test
    public void firstChoiceReachesTheScriptAndProgressWithoutStartingAnInstallEarly() {
        assertTrue(Linux.hasHomeScreen(app));
        for (LinuxDistro distro : LinuxDistro.options()) {
            assertTrue(Linux.needsAppChoice(app));
            assertFalse(Linux.needsProvision(app));
            assertTrue(Linux.select(app, distro, List.of()));
            assertFalse(Linux.needsAppChoice(app));
            assertTrue(Linux.needsProvision(app));
            Map<String, String> env = Linux.scriptEnv(app);
            assertEquals(distro.id, env.get("LINUX_DISTRO"));
            assertEquals("none", env.get("LINUX_APPS"));
            assertEquals(distro == LinuxDistro.VOID ? "linux-rootfs.tar.xz" : "linux-rootfs.tar.gz",
                    Linux.rootfsTarball(app).getName());
            Linux.Status status = new Linux.Status();
            for (String msg : List.of("downloading-rootfs", "downloading-ubuntu", "extract-rootfs", "configure")) {
                status.msg = msg;
                assertTrue(msg, LinuxActivity.msgText(app, status).contains(distro.label));
            }
            assertTrue(Linux.clearSelection(app));
        }
    }

    @Test
    public void voidTarIsDecodedWheneverSetupWillExtract() throws IOException {
        Files.createDirectories(root);
        Path version = root.resolve(".stamp-version");
        assertTrue(Linux.needsExtraction(root.toFile()));
        put(root.resolve(".stamp-rootfs"), "");
        assertTrue(Linux.needsExtraction(root.toFile()));
        put(version, "0");
        assertTrue(Linux.needsExtraction(root.toFile()));
        put(version, Linux.PAYLOAD_VERSION + "\n");
        assertFalse(Linux.needsExtraction(root.toFile()));
    }

    @Test
    public void retryAndAddAppsKeepTheDistroAndCompareOnlyTheAppList() throws IOException {
        assertTrue(Linux.select(app, LinuxDistro.ALPINE, List.of("git", "code", "git")));
        assertEquals("git\nalpine", Linux.selection(app));
        state("installing-desktop");
        assertTrue(Linux.installInterrupted(app));
        state("error");
        assertTrue(Linux.needsProvision(app));
        assertFalse(Linux.select(app, LinuxDistro.UBUNTU, List.of()));
        assertEquals("alpine", Linux.scriptEnv(app).get("LINUX_DISTRO"));
        Files.createDirectories(root.resolve("rootfs"));
        bins("usr/bin/git");
        put(root.resolve("apps.done"), "git\n");
        state("ready");
        assertFalse(Linux.needsProvision(app));
        assertTrue(Linux.setApps(app, List.of("gimp", "git", "intellij", "unknown")));
        assertEquals(LinuxDistro.ALPINE, LinuxDistro.selected(app));
        assertEquals("git gimp", Linux.apps(app));
        assertTrue(Linux.needsProvision(app));
        put(root.resolve("apps.done"), "git gimp\n");
        bins("usr/bin/gimp");
        assertFalse(Linux.needsProvision(app));
    }

    /**
     * An app whose phase failed while the run went on: the echoed selection
     * matches, so before the count nothing ever tried it again, and Add apps
     * had nothing to press (audit, 2026-12-13).
     */
    @Test
    public void aTickedAppTheRunsFinishedWithoutIsTriedThreeTimesThenWaitsToBeAsked() throws IOException {
        assertTrue(Linux.select(app, LinuxDistro.UBUNTU, List.of("git", "intellij")));
        bins("usr/bin/git");
        put(root.resolve("apps.done"), "git intellij\n");
        put(root.resolve(".stamp-vscode"), String.valueOf(Linux.FEATURE_LEVEL));
        state("ready");
        for (int runs = 1; runs < Linux.APP_TRIES; runs++) {
            put(root.resolve(".missing-intellij"), runs + "\n");
            assertTrue(Linux.needsProvision(app));
            assertTrue(Linux.appFailed(app, "intellij"));
            assertTrue(Linux.wantsApp(app, "intellij"));
        }
        put(root.resolve(".missing-intellij"), Linux.APP_TRIES + "\n");
        assertFalse(Linux.needsProvision(app));
        assertTrue(Linux.appFailed(app, "intellij"));
        assertFalse(Linux.appFailed(app, "git"));
        // Install in Add apps: asked again, so tried again. The count starts
        // over at 0 rather than going: no count is an app taken out by hand.
        assertTrue(Linux.retryMissingApps(app));
        assertEquals("0", read(".missing-intellij"));
        assertTrue(Linux.needsProvision(app));
        assertTrue(Linux.wantsApp(app, "intellij"));
        assertFalse(Linux.appFailed(app, "intellij"));
        // In at last: nothing left to try, and nothing failed.
        bins("opt/intellij/bin/idea.sh");
        assertFalse(Linux.needsProvision(app));
        assertFalse(Linux.appFailed(app, "intellij"));
        assertFalse(Linux.retryMissingApps(app));
        // Garbage in the count reads as no run at all.
        put(root.resolve(".missing-gimp"), "x\n");
        assertEquals(0, Linux.missingRuns(app, "gimp"));
    }

    @Test
    public void askingAgainForVsCodeReopensItsSettledVerdict() throws IOException {
        assertTrue(Linux.select(app, LinuxDistro.UBUNTU, List.of("code", "git")));
        bins("usr/bin/git");
        put(root.resolve("apps.done"), "code git\n");
        put(root.resolve(".stamp-vscode"), String.valueOf(Linux.FEATURE_LEVEL));
        put(root.resolve(".missing-code"), Linux.APP_TRIES + "\n");
        state("ready");
        assertFalse(Linux.needsProvision(app));
        assertTrue(Linux.appFailed(app, "code"));
        put(root.resolve(".vscode-attempts"), "2\n");
        assertTrue(Linux.retryMissingApps(app));
        assertFalse(Files.exists(root.resolve(".stamp-vscode")));
        assertFalse(Files.exists(root.resolve(".vscode-attempts")));
        assertEquals("0", read(".missing-code"));
        assertTrue(Linux.needsProvision(app));
    }

    /**
     * Install on a phone with no Linux yet. Every ticked app is missing only
     * because nothing is installed, so there is nothing to ask again for, and
     * no guest folder to keep a record in. Every first install on the S25
     * logged "could not ask again" for each app, then "asking again for the
     * apps that did not install" (2026-12-14).
     */
    @Test
    public void aFirstInstallAsksAgainForNothing() {
        assertTrue(Linux.select(app, LinuxDistro.VOID, List.of("chromium", "git")));
        assertFalse(Files.exists(root));
        assertFalse(Linux.retryMissingApps(app));
        assertFalse(Files.exists(root));
        for (org.robolectric.shadows.ShadowLog.LogItem item
                : org.robolectric.shadows.ShadowLog.getLogsForTag(DexLog.TAG)) {
            assertFalse(item.msg, item.msg.matches(".*(could not ask again|asking again).*"));
        }
    }

    private String read(String name) throws IOException {
        return new String(Files.readAllBytes(root.resolve(name)),
                java.nio.charset.StandardCharsets.UTF_8).trim();
    }

    /**
     * apt remove gimp in the Linux terminal, then LinuxOnDroid opened: the
     * retry for a failed install read the missing GIMP as one and installed
     * it again (audit, 2026-12-14). Unticked instead, so no run brings it
     * back, an update's included, until Add apps ticks it again.
     */
    @Test
    public void anAppTakenOutInsideLinuxIsUntickedAndNotInstalledAgain() throws IOException {
        assertTrue(Linux.select(app, LinuxDistro.UBUNTU, List.of("git", "gimp")));
        bins("usr/bin/git", "usr/bin/gimp");
        put(root.resolve("apps.done"), "git gimp\n");
        state("ready");
        assertFalse(Linux.needsProvision(app));
        Files.delete(root.resolve("rootfs/usr/bin/gimp"));
        assertFalse(Linux.needsProvision(app));
        assertFalse(Linux.wantsApp(app, "gimp"));
        assertEquals("git", Linux.apps(app));
        assertEquals("git", read("apps.done"));
        assertFalse(Linux.appFailed(app, "gimp"));
        assertFalse(Linux.retryMissingApps(app));
        assertTrue(Linux.forgetRemovedApps(app).isEmpty());
        // An update's run, later, is asked for Git alone.
        put(root.resolve("state.env"), "VERSION=" + Linux.PAYLOAD_VERSION
                + "\nFEATURES=" + (Linux.FEATURE_LEVEL - 1) + "\nPHASE=ready\n");
        assertTrue(Linux.needsProvision(app));
        assertEquals("git", Linux.scriptEnv(app).get("LINUX_APPS"));
        // Ticked again in Add apps: asked for, so built.
        state("ready");
        assertTrue(Linux.setApps(app, List.of("git", "gimp")));
        assertTrue(Linux.needsProvision(app));
        assertTrue(Linux.wantsApp(app, "gimp"));
        assertEquals("git gimp", Linux.scriptEnv(app).get("LINUX_APPS"));
    }

    /** A failed install, a run under way or a guest with no count is not a removal. */
    @Test
    public void onlyAnAppAFinishedRunLeftInCountsAsTakenOut() throws IOException {
        assertTrue(Linux.select(app, LinuxDistro.UBUNTU, List.of("git", "nodejs", "gimp")));
        bins("usr/bin/git");
        // GIMP failed in the last run; Node.js was ticked after it.
        put(root.resolve("apps.done"), "git gimp\n");
        put(root.resolve(".missing-gimp"), "1\n");
        for (String phase : List.of("installing-desktop", "error", "ready")) {
            state(phase);
            assertTrue(phase, Linux.forgetRemovedApps(app).isEmpty());
        }
        assertEquals("git nodejs gimp", Linux.apps(app));
        assertTrue(Linux.needsProvision(app));
        // A last run from before the count kept none for any app.
        Files.delete(root.resolve(".missing-gimp"));
        put(root.resolve("apps.done"), "git nodejs gimp\n");
        put(root.resolve("state.env"), "VERSION=" + Linux.PAYLOAD_VERSION
                + "\nFEATURES=" + (Linux.COUNTED_SINCE - 1) + "\nPHASE=ready\n");
        assertTrue(Linux.forgetRemovedApps(app).isEmpty());
        assertTrue(Linux.needsProvision(app));
        assertEquals("git nodejs gimp", Linux.apps(app));
        // A last run that kept the count, and ended with both in: gone since,
        // so taken out.
        state("ready");
        assertEquals(List.of("nodejs", "gimp"), Linux.forgetRemovedApps(app));
        assertEquals("git", Linux.apps(app));
        assertFalse(Linux.needsProvision(app));
    }

    /**
     * The first update from a release before the count: apps taken out
     * while the release was still on the phone came back with the update's
     * run (audit, 2026-12-14). The release kept no record, so the guest
     * shows which were in once: dpkg's log, and VS Code's and IntelliJ's
     * menu entries. One it shows nothing of failed then, and is tried again.
     */
    @Test
    public void onTheFirstUpdateTheGuestShowsWhichMissingAppsWereTakenOut() throws IOException {
        assertTrue(Linux.select(app, LinuxDistro.UBUNTU,
                List.of("code", "git", "nodejs", "gimp", "intellij")));
        bins("usr/bin/git");
        put(root.resolve("apps.done"), "code git nodejs gimp intellij\n");
        put(root.resolve("state.env"), "VERSION=" + Linux.PAYLOAD_VERSION
                + "\nFEATURES=" + (Linux.COUNTED_SINCE - 1) + "\nPHASE=ready\n");
        Path log = root.resolve("rootfs/var/log/dpkg.log");
        Files.createDirectories(log.getParent());
        // GIMP's data went in, GIMP itself never did; Node.js stopped part way.
        String failed = "2026-11-20 10:00:02 status installed git:arm64 1:2.43.0-1ubuntu7.3\n"
                + "2026-11-20 10:01:00 status installed gimp-data:all 2.10.36-3ubuntu0.24.04.1\n"
                + "2026-11-20 10:01:04 status unpacked gimp:arm64 2.10.36-3ubuntu0.24.04.1\n"
                + "2026-11-20 10:01:05 status half-installed nodejs:arm64 24.11.1-1nodesource1\n";
        put(log, failed);
        assertTrue(Linux.forgetRemovedApps(app).isEmpty());
        assertEquals("code git nodejs gimp intellij", Linux.apps(app));
        assertTrue(Linux.needsProvision(app));
        assertEquals("code git nodejs gimp intellij", Linux.scriptEnv(app).get("LINUX_APPS"));
        // GIMP in and then removed with apt; VS Code's folder removed, its
        // menu entry left behind. IntelliJ still shows nothing.
        put(log, failed
                + "2026-11-20 10:01:09 status installed gimp:arm64 2.10.36-3ubuntu0.24.04.1\n"
                + "2026-12-01 09:00:00 remove gimp:arm64 2.10.36-3ubuntu0.24.04.1 <none>\n");
        bins("usr/local/share/applications/code.desktop");
        assertEquals(List.of("code", "gimp"), Linux.forgetRemovedApps(app));
        assertEquals("git nodejs intellij", Linux.apps(app));
        assertEquals("git nodejs intellij", read("apps.done"));
        // The update's run still goes ahead, for the two that failed.
        assertTrue(Linux.needsProvision(app));
        assertEquals("git nodejs intellij", Linux.scriptEnv(app).get("LINUX_APPS"));
        // Ticked again in Add apps: asked for, so built, and not taken out again.
        assertTrue(Linux.setApps(app, List.of("git", "nodejs", "gimp", "intellij")));
        assertTrue(Linux.forgetRemovedApps(app).isEmpty());
        assertEquals("git nodejs gimp intellij", Linux.scriptEnv(app).get("LINUX_APPS"));
    }

    /** The home screen said "about 3 GB" whatever was ticked (audit, 2026-12-13). */
    @Test
    public void theSpaceSaidBeforeAnInstallFollowsTheDistributionAndTheTicks() {
        long mb = 1_000_000L;
        long ubuntu = Linux.spaceNeeded(LinuxDistro.UBUNTU, List.of(), true);
        assertEquals((Linux.HEADROOM_MB + Linux.baseMb(LinuxDistro.UBUNTU)) * mb, ubuntu);
        long firstTicks = Linux.spaceNeeded(LinuxDistro.UBUNTU,
                List.of("firefox", "chromium", "code", "git"), true);
        // The README's "about 3.7 GB with Ubuntu and the four apps ticked at
        // first, and about 7.2 GB more for IntelliJ IDEA".
        assertEquals(3_700 * mb, firstTicks);
        assertEquals(7_200, Linux.appMb("intellij"));
        // IntelliJ alone: its archive and the tree it unpacks to, side by side.
        long ij = Linux.spaceNeeded(LinuxDistro.UBUNTU, List.of("intellij"), false);
        assertTrue(ij > (1758 + 5122) * mb);
        // Never under what linux-setup.sh's room_for_tarball asks for before
        // the download: the archive, three times the archive, and 200 MB.
        // Measured archives of 2026-12: IntelliJ arm64 1758 and x86_64 1744
        // MB, VS Code arm64 337. Add apps said 7.08 GB for IntelliJ while
        // the script asked 7.23 GB (audit, 2026-12-14).
        for (Object[] a : new Object[][]{{"intellij", 1758L}, {"intellij", 1744L}, {"code", 337L}}) {
            long script = 4 * (Long) a[1] + 200;
            long said = Linux.spaceNeeded(LinuxDistro.UBUNTU, List.of((String) a[0]), false) / mb;
            assertTrue(a[0] + ": said " + said + ", script " + script, said >= script);
        }
        assertEquals(ubuntu + ij - Linux.HEADROOM_MB * mb,
                Linux.spaceNeeded(LinuxDistro.UBUNTU, List.of("intellij"), true));
        // Add apps: the apps alone, the guest is there already.
        assertEquals((Linux.HEADROOM_MB + Linux.appMb("gimp")) * mb,
                Linux.spaceNeeded(LinuxDistro.VOID, List.of("gimp"), false));
        for (LinuxDistro distro : LinuxDistro.options()) {
            assertTrue(distro.id, Linux.baseMb(distro) >= 500);
        }
        for (String id : Linux.OPTIONAL_APPS) assertTrue(id, Linux.appMb(id) > 0);
        assertEquals(0, Linux.appMb("unknown"));
        String enough = Linux.spaceWords(app, 3_700 * mb, 45_000 * mb);
        String low = Linux.spaceWords(app, 7_100 * mb, 4_000 * mb);
        // A size never breaks from its unit: no plain space between them.
        for (String s : List.of(enough, low)) {
            assertFalse(s, s.matches("(?s).*\\d [kMGT]?B.*"));
        }
        enough = enough.replace(' ', ' ').replace(' ', ' ');
        low = low.replace(' ', ' ').replace(' ', ' ');
        assertTrue(enough, enough.startsWith("Needs about 3.7 GB") && enough.contains("45 GB"));
        assertTrue(low, low.contains("7.1 GB") && low.contains("4.0 GB") && low.contains("Free up"));
    }

    @Test
    public void aDefaultSelectionNamingAppsThisPhoneIsNotOfferedIsNeverRetried() throws IOException {
        ReflectionHelpers.setStaticField(Build.class, "SUPPORTED_ABIS", new String[]{"armeabi-v7a"});
        // No stored ticks: the default names Firefox, Chromium and VS Code,
        // none of which a 32-bit Ubuntu is offered, so none can be missing.
        Files.createDirectories(root.resolve("rootfs"));
        bins("usr/bin/git");
        put(root.resolve(".stamp-vscode"), String.valueOf(Linux.FEATURE_LEVEL));
        state("ready");
        assertEquals("firefox chromium code git", Linux.apps(app));
        assertFalse(Linux.needsProvision(app));
        assertFalse(Linux.appFailed(app, "firefox"));
        assertFalse(Linux.retryMissingApps(app));
    }

    @Test
    public void uninstallBlocksStaleSelectionsUntilAnExplicitFreshInstall() {
        assertTrue(Linux.select(app, LinuxDistro.TRIXIE, List.of("git")));
        Linux.setRemoving(app, true);
        assertFalse(Linux.setApps(app, List.of("gimp")));
        assertFalse(Linux.needsProvision(app));
        assertEquals("git\ntrixie", Linux.selection(app));
        Linux.setUninstalled(app, true);
        assertTrue(Linux.clearSelection(app));
        Linux.setRemoving(app, false);
        assertFalse(Linux.select(app, LinuxDistro.VOID, List.of()));
        assertFalse(Linux.needsProvision(app));
        Linux.setUninstalled(app, false);
        assertTrue(Linux.needsAppChoice(app));
        assertTrue(Linux.select(app, LinuxDistro.VOID, List.of()));
        assertEquals(LinuxDistro.VOID, LinuxDistro.selected(app));
    }

    @Test
    public void arm32StandaloneFiltersUnavailableAppsAndUnknownAbisStayUnsupported() {
        ReflectionHelpers.setStaticField(Build.class, "SUPPORTED_ABIS", new String[]{"armeabi-v7a"});
        assertTrue(Linux.abiSupported(app));
        assertFalse(Linux.abiSupported());
        assertTrue(Linux.select(app, LinuxDistro.ALPINE, List.of(Linux.OPTIONAL_APPS)));
        assertEquals("firefox git gimp", Linux.apps(app));
        assertFalse(LinuxDistro.ALPINE.offers("nodejs"));
        ReflectionHelpers.setStaticField(Build.class, "SUPPORTED_ABIS", new String[0]);
        assertFalse(Linux.abiSupported(app));
        assertNull(LinuxDistro.selected(app).image(Linux.primaryAbi()));
    }

    @Test
    public void reopeningAnOldUninstallShowsChoicesBeforeAnyDownload() throws IOException {
        put(selection, "firefox git");
        Linux.setUninstalled(app, true);
        Linux.setRemoving(app, true);
        assertFalse(Linux.reopenStandalone(app));
        assertTrue(Linux.isUninstalled(app));
        assertTrue(Files.exists(selection));
        Linux.setRemoving(app, false);
        assertTrue(Linux.reopenStandalone(app));
        assertTrue(Linux.needsAppChoice(app));
        assertFalse(Linux.needsProvision(app));
        assertTrue(Linux.select(app, LinuxDistro.TRIXIE, List.of("git")));
        assertTrue(Linux.reopenStandalone(app));
        assertEquals(LinuxDistro.TRIXIE, LinuxDistro.selected(app));
    }

    @Test
    public void failedSaveLeavesNoPartialSelection() throws IOException {
        // A directory occupying the destination forces the final rename to fail.
        Files.createDirectory(selection);
        assertFalse(Linux.select(app, LinuxDistro.UBUNTU, List.of("git")));
        assertFalse(LinuxService.skipStep(app, "git"));
        assertTrue(Files.isDirectory(selection));
        try (var files = Files.list(app.getFilesDir().toPath())) {
            assertFalse(files.anyMatch(path -> path.getFileName().toString().startsWith("linux-apps-")));
        }
    }

    @Test
    public void unknownSavedDistroCannotDownloadAnUbuntuImage() throws IOException {
        put(selection, "git\nremoved-distro");
        LinuxDistro distro = LinuxDistro.selected(app);
        assertEquals(LinuxDistro.UNKNOWN, distro);
        assertNull(distro.image(Linux.primaryAbi()));
        assertFalse(distro.offers("git"));
        assertFalse(Linux.select(app, LinuxDistro.UBUNTU, List.of()));
    }
}
