package com.ccrstech.openandroiddex.launcher;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.File;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.Arrays;

/**
 * The phone's time zone in a Linux without a desktop (LinuxZone): set in a guest
 * as it came, moved along when the phone travels, and never over what somebody
 * chose in the guest.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34)
public class LinuxZoneTest {

    @Rule
    public final TemporaryFolder tmp = new TemporaryFolder();
    private File rootfs;
    private File tzdata;
    private String none;

    @Before
    public void guest() throws Exception {
        rootfs = tmp.newFolder("rootfs");
        assertTrue(new File(rootfs, "etc").mkdirs());
        tzdata = tmp.newFile("tzdata");
        Files.write(tzdata.toPath(), android("Asia/Dubai", "Europe/Berlin", "UTC"));
        none = new File(tmp.getRoot(), "not-on-this-phone").getPath();
    }

    /** A zone's file: what tells it from another one here is its last line, as the real ones have it. */
    private static byte[] zone(String name) {
        byte[] b = Arrays.copyOf("TZif2".getBytes(StandardCharsets.US_ASCII), 60 + name.length());
        byte[] end = ("\n<" + name + ">\n").getBytes(StandardCharsets.US_ASCII);
        System.arraycopy(end, 0, b, b.length - end.length, end.length);
        return b;
    }

    /** Android's one file for all of them. */
    private static byte[] android(String... names) throws Exception {
        ByteArrayOutputStream index = new ByteArrayOutputStream();
        ByteArrayOutputStream data = new ByteArrayOutputStream();
        for (String n : names) {
            byte[] z = zone(n);
            DataOutputStream i = new DataOutputStream(index);
            i.write(Arrays.copyOf(n.getBytes(StandardCharsets.US_ASCII), 40));
            i.writeInt(data.size());
            i.writeInt(z.length);
            i.writeInt(0);
            data.write(z);
        }
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        DataOutputStream o = new DataOutputStream(out);
        o.write("tzdata2026b\0".getBytes(StandardCharsets.US_ASCII));
        o.writeInt(24);
        o.writeInt(24 + index.size());
        o.writeInt(24 + index.size() + data.size());
        o.write(index.toByteArray());
        o.write(data.toByteArray());
        return out.toByteArray();
    }

    private boolean set(String zone) throws Exception {
        return LinuxZone.set(rootfs, zone, none, tzdata.getPath());
    }

    private Path localtime() {
        return new File(rootfs, "etc/localtime").toPath();
    }

    private void link(String to) throws Exception {
        Files.deleteIfExists(localtime());
        Files.createSymbolicLink(localtime(), Paths.get(to));
    }

    /** What the guest reads there: its own path, not one of this computer's. */
    private String linked() throws Exception {
        return Files.readSymbolicLink(localtime()).toString().replace('\\', '/');
    }

    private byte[] file(String zone) throws Exception {
        return Files.readAllBytes(new File(rootfs, "usr/share/zoneinfo/" + zone).toPath());
    }

    @Test
    public void aZoneIsReadFromAndroidsOwnFile() throws Exception {
        assertArrayEquals(zone("Europe/Berlin"), LinuxZone.read(tzdata, "Europe/Berlin"));
        assertArrayEquals(zone("UTC"), LinuxZone.read(tzdata, "UTC"));
        assertNull(LinuxZone.read(tzdata, "Europe/Ber"));
        assertNull("GMT+05:30, set by hand on some phones, is no zone", LinuxZone.read(tzdata, "GMT+05:30"));
        assertNull(LinuxZone.read(new File(none), "UTC"));
        // Cut off, or something else altogether.
        byte[] whole = Files.readAllBytes(tzdata.toPath());
        for (int length : new int[]{0, 11, 23, 60, 24 + 3 * 52, whole.length - 1}) {
            Files.write(tzdata.toPath(), Arrays.copyOf(whole, length));
            assertNull("the first " + length + " bytes of it", LinuxZone.read(tzdata, "UTC"));
        }
        Files.write(tzdata.toPath(), new byte[4096]);
        assertNull(LinuxZone.read(tzdata, "UTC"));
    }

    /** Alpine, Ubuntu and Void: no zone set, and in the first two not one zone's file. */
    @Test
    public void aGuestAsItCameGetsThePhonesZone() throws Exception {
        assertTrue(set("Europe/Berlin"));
        assertEquals("/usr/share/zoneinfo/Europe/Berlin", linked());
        assertArrayEquals(zone("Europe/Berlin"), file("Europe/Berlin"));
        assertFalse("only Debian writes the name down", new File(rootfs, "etc/timezone").exists());
        assertFalse("again at each start", set("Europe/Berlin"));
    }

    @Test
    public void debiansUtcIsNobodysChoice() throws Exception {
        link("/usr/share/zoneinfo/Etc/UTC");
        Files.write(new File(rootfs, "etc/timezone").toPath(), "Etc/UTC\n".getBytes(StandardCharsets.UTF_8));
        // It has the file, newer or older than the phone's: its own.
        File own = new File(rootfs, "usr/share/zoneinfo/Asia/Dubai");
        assertTrue(own.getParentFile().mkdirs());
        Files.write(own.toPath(), new byte[]{1, 2, 3});
        assertTrue(set("Asia/Dubai"));
        assertEquals("/usr/share/zoneinfo/Asia/Dubai", linked());
        assertArrayEquals(new byte[]{1, 2, 3}, file("Asia/Dubai"));
        assertEquals("Asia/Dubai", Linux.readFile(new File(rootfs, "etc/timezone")).trim());
    }

    @Test
    public void itTravelsWithThePhone() throws Exception {
        assertTrue(set("Europe/Berlin"));
        assertTrue(set("Asia/Dubai"));
        assertEquals("/usr/share/zoneinfo/Asia/Dubai", linked());
        assertTrue("and home again", set("Europe/Berlin"));
        assertEquals("/usr/share/zoneinfo/Europe/Berlin", linked());
    }

    @Test
    public void aZoneSetInTheGuestStays() throws Exception {
        // Before the first start of ours,
        link("/usr/share/zoneinfo/America/New_York");
        assertFalse(set("Europe/Berlin"));
        assertEquals("/usr/share/zoneinfo/America/New_York", linked());
        // as a file and not a link, as setup-timezone and many a howto leave it,
        Files.delete(localtime());
        Files.write(localtime(), zone("America/New_York"));
        assertFalse(set("Europe/Berlin"));
        assertTrue(Files.isRegularFile(localtime(), LinkOption.NOFOLLOW_LINKS));
        // and after: UTC, for a server that is to log in it.
        Files.delete(localtime());
        assertTrue(set("Europe/Berlin"));
        link("/usr/share/zoneinfo/UTC");
        assertFalse(set("Europe/Berlin"));
        assertFalse(set("Asia/Dubai"));
        assertEquals("/usr/share/zoneinfo/UTC", linked());
    }

    /** Nothing half done: without the zone's file, a link to it would be worse than none. */
    @Test
    public void aZoneNobodyHasChangesNothing() throws Exception {
        assertFalse(set("Europe/Atlantis"));
        assertFalse(Files.exists(localtime(), LinkOption.NOFOLLOW_LINKS));
        assertEquals(1, rootfs.list().length);
        assertEquals(0, new File(rootfs, "etc").list().length);
        assertFalse(LinuxZone.set(rootfs, "Europe/Berlin", none));
        assertEquals(0, new File(rootfs, "etc").list().length);
    }
}
