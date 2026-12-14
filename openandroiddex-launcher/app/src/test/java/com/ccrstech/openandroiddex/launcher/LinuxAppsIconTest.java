package com.ccrstech.openandroiddex.launcher;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;

import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

import java.io.File;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.Locale;

/**
 * IntelliJ in the apps list, which is where the PC gets an app's icon: the
 * menu entry linux-setup.sh writes (intellij_desktop), over a tree laid out as
 * JetBrains' tarball is. 2026.3.1 ships bin/idea.png beside bin/idea.svg, and
 * the list draws an icon given as a path only when it is a PNG, so the entry's
 * old idea.svg left IntelliJ with no icon on the PC (audit, 2026-12-13).
 */
public class LinuxAppsIconTest {
    @Rule
    public TemporaryFolder tmp = new TemporaryFolder();

    /** The entry as intellij_desktop writes it, for a build whose product-info says these. */
    private static String entry(String icon) {
        return "[Desktop Entry]\nVersion=1.0\nType=Application\nName=IntelliJ IDEA\n"
                + "GenericName=Java IDE\nComment=Capable and Ergonomic IDE for JVM\n"
                + "Icon=" + icon + "\nExec=/opt/intellij/bin/idea.sh %f\nTerminal=false\n"
                + "StartupNotify=true\nStartupWMClass=jetbrains-idea\nCategories=Development;IDE;\n";
    }

    private File guest(String icon) throws Exception {
        File rootfs = tmp.newFolder("rootfs");
        Path bin = rootfs.toPath().resolve("opt/intellij/bin");
        Files.createDirectories(bin);
        Files.write(bin.resolve("idea.sh"), "#!/bin/sh\n".getBytes(StandardCharsets.UTF_8));
        Files.write(bin.resolve("idea.png"), new byte[]{(byte) 0x89, 'P', 'N', 'G'});
        Files.write(bin.resolve("idea.svg"), "<svg/>".getBytes(StandardCharsets.UTF_8));
        Path apps = rootfs.toPath().resolve("usr/local/share/applications");
        Files.createDirectories(apps);
        Files.write(apps.resolve("intellij.desktop"), entry(icon).getBytes(StandardCharsets.UTF_8));
        return rootfs;
    }

    private static LinuxApps.App intellij(File rootfs) {
        List<LinuxApps.App> apps = LinuxApps.scan(rootfs, Locale.ENGLISH, "Adwaita");
        for (LinuxApps.App app : apps) {
            if (app.id.equals("intellij")) return app;
        }
        throw new AssertionError("no intellij in " + apps);
    }

    @Test
    public void theEntryNamingThePngGivesThePcAnIcon() throws Exception {
        File rootfs = guest("/opt/intellij/bin/idea.png");
        LinuxApps.App app = intellij(rootfs);
        assertNotNull(app.icon);
        assertEquals(new File(rootfs, "opt/intellij/bin/idea.png").getCanonicalFile(),
                app.icon.getCanonicalFile());
        assertEquals("jetbrains-idea", app.wmClass);
        assertEquals("IntelliJ IDEA", app.name);
    }

    @Test
    public void theOldEntryNamingTheSvgGaveNone() throws Exception {
        assertNull(intellij(guest("/opt/intellij/bin/idea.svg")).icon);
    }
}
