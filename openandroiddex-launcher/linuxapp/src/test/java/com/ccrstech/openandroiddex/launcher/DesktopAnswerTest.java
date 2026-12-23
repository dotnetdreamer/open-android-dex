package com.ccrstech.openandroiddex.launcher;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.content.Context;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.LooperMode;
import org.robolectric.util.ReflectionHelpers;

import java.io.File;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.List;

/**
 * What is said of Linux's desktop to whoever wants to open it: a computer that
 * comes through the tunnel (the daemon's {@code desktop} line), and one on the
 * cable or a browser on the same Wi-Fi ({@link RemoteHost#desktopForCable}).
 * The switch of Linux's remote access is about the first alone.
 */
@RunWith(RobolectricTestRunner.class)
@LooperMode(LooperMode.Mode.PAUSED)
@Config(sdk = 34, shadows = {BrowserDisplayShadow.class},
        instrumentedPackages = {"com.ccrstech.openandroiddex.launcher"})
public class DesktopAnswerTest {

    private Context app;
    private File root;

    @Before
    public void phone() throws Exception {
        BrowserTestKit.phone();
        app = RuntimeEnvironment.getApplication();
        root = Linux.root(app);
        ReflectionHelpers.setStaticField(RemoteHost.class, "instance", null);
        LinuxRemote.setEnabled(app, false);
    }

    private static void put(File f, String text) throws Exception {
        File dir = f.getParentFile();
        if (dir != null) dir.mkdirs();
        Files.write(f.toPath(), text.getBytes(StandardCharsets.UTF_8));
    }

    private void linux(boolean desktop) throws Exception {
        assertTrue(Linux.select(app, LinuxDistro.ALPINE, !desktop, List.of()));
        put(new File(root, "rootfs/etc/passwd"), "root:x:0:0:root:/root:/bin/sh\n");
        put(new File(root, "rootfs/bin/sh"), "");
        if (!desktop) put(new File(root, ".no-desktop"), "");
        put(new File(root, ".stamp-version"), Linux.PAYLOAD_VERSION + "\n");
        put(new File(root, "state.env"), "VERSION=" + Linux.PAYLOAD_VERSION + "\nFEATURES="
                + Linux.FEATURE_LEVEL + "\nPHASE=ready\nPCT=100\nMSG=ready\n");
    }

    /** The word the daemon is given at the next look, as it would be written to it. */
    private String throughTheTunnel(RemoteHost h) {
        ReflectionHelpers.callInstanceMethod(h, "reportDesktop",
                ReflectionHelpers.ClassParameter.from(Linux.Status.class, Linux.readStatus(app)));
        String line = ReflectionHelpers.getField(h, "desktopLine");
        return line.split(" ")[1];
    }

    @Test
    public void theCableAndABrowserNeedNoRemoteAccess() throws Exception {
        linux(true);
        RemoteHost h = RemoteHost.of(app);
        assertEquals("off for the tunnel, which only Remote desktop has up", "off", throughTheTunnel(h));
        assertEquals("there to be started", "stopped", h.desktopForCable());
        LinuxRemote.setEnabled(app, true);
        assertEquals("stopped", throughTheTunnel(h));
        assertEquals("stopped", h.desktopForCable());
    }

    @Test
    public void aLinuxWithoutADesktopSaysSo() throws Exception {
        linux(false);
        RemoteHost h = RemoteHost.of(app);
        assertEquals("none", h.desktopForCable());
        LinuxRemote.setEnabled(app, true);
        assertEquals("none", h.desktopForCable());
        // The daemon, and the computers there are, know no such word. This one
        // sends a person to Linux on the phone, where the reason is on screen.
        assertEquals("failed", throughTheTunnel(h));
    }

    @Test
    public void aLinuxThatIsNotThereIsMissing() throws Exception {
        RemoteHost h = RemoteHost.of(app);
        assertEquals("missing", h.desktopForCable());
        LinuxRemote.setEnabled(app, true);
        assertEquals("missing", throughTheTunnel(h));
    }
}
