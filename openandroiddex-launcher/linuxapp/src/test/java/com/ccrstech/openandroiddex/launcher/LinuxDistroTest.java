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
        put(root.resolve("apps.done"), "git\n");
        state("ready");
        assertFalse(Linux.needsProvision(app));
        assertTrue(Linux.setApps(app, List.of("gimp", "git", "intellij", "unknown")));
        assertEquals(LinuxDistro.ALPINE, LinuxDistro.selected(app));
        assertEquals("git gimp", Linux.apps(app));
        assertTrue(Linux.needsProvision(app));
        put(root.resolve("apps.done"), "git gimp\n");
        assertFalse(Linux.needsProvision(app));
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
