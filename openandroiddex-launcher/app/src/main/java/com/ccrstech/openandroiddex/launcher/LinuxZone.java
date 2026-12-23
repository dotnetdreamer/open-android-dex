package com.ccrstech.openandroiddex.launcher;

import java.io.File;
import java.io.IOException;
import java.io.RandomAccessFile;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.nio.file.StandardCopyOption;

/**
 * The phone's time zone, for a Linux without a desktop. The images come set to
 * UTC, and a server's log would tell another time than the phone beside it.
 *
 * <p>Set the way every program on Linux looks for it: /etc/localtime, a link to
 * the zone's file. The C library reads the file, and Node.js the zone's name
 * from the link. Alpine and Ubuntu come without those files, and Android has
 * the same ones, all in one (tzdata), so nothing needs to be downloaded.
 */
final class LinuxZone {

    /** Android's zones: the updated ones, and those the phone was built with. */
    static final String[] TZDATA = {
            "/apex/com.android.tzdata/etc/tz/tzdata", "/system/usr/share/zoneinfo/tzdata"};
    private static final String ZONES = "/usr/share/zoneinfo/";
    /** In the guest, the zone that was set last: with the guest it goes. */
    private static final String RECORD = "etc/.phone-zone";

    private LinuxZone() {
    }

    /**
     * Give a guest the phone's zone, again when the phone has another one than
     * the last time. Not when somebody has set one in the guest.
     *
     * @return whether there was something to do
     */
    static boolean set(File rootfs, String zone, String... tzdata) throws IOException {
        Path link = new File(rootfs, "etc/localtime").toPath();
        Path now = Files.isSymbolicLink(link) ? Files.readSymbolicLink(link) : null;
        if (now == null && Files.exists(link, LinkOption.NOFOLLOW_LINKS)) return false; // copied there by hand
        File record = new File(rootfs, RECORD);
        // As the images come: Debian's with a link to .../Etc/UTC, the others without one.
        boolean untouched = record.exists() ? Paths.get(ZONES + Linux.readFile(record).trim()).equals(now)
                : now == null || now.endsWith("UTC");
        Path to = Paths.get(ZONES + zone);
        if (!untouched || to.equals(now)) return false;
        File file = new File(rootfs, ZONES.substring(1) + zone);
        if (!file.isFile()) { // Debian and Void have it
            byte[] data = null;
            for (int i = 0; i < tzdata.length && data == null; i++) data = read(new File(tzdata[i]), zone);
            if (data == null) return false;
            File dir = file.getParentFile();
            if (dir != null) dir.mkdirs();
            Files.write(file.toPath(), data);
        }
        Files.write(record.toPath(), (zone + "\n").getBytes(StandardCharsets.UTF_8));
        Path tmp = new File(rootfs, "etc/.localtime.tmp").toPath();
        Files.deleteIfExists(tmp);
        Files.createSymbolicLink(tmp, to);
        Files.move(tmp, link, StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
        // Debian writes the name down as well, where it has the file.
        File name = new File(rootfs, "etc/timezone");
        if (name.isFile()) Files.write(name.toPath(), (zone + "\n").getBytes(StandardCharsets.UTF_8));
        return true;
    }

    /**
     * One zone out of Android's tzdata: its version in 12 bytes, where the index
     * and the zones begin, and for each zone 40 bytes of name, where it is and
     * how long it is. Null when it is not in there.
     */
    static byte[] read(File tzdata, String zone) {
        try (RandomAccessFile in = new RandomAccessFile(tzdata, "r")) {
            byte[] head = new byte[24];
            in.readFully(head);
            int index = ByteBuffer.wrap(head).getInt(12);
            int zones = ByteBuffer.wrap(head).getInt(16);
            if (!new String(head, 0, 6, StandardCharsets.US_ASCII).equals("tzdata")
                    || index < 24 || zones < index || zones - index > 1 << 20) {
                return null;
            }
            byte[] list = new byte[zones - index];
            in.seek(index);
            in.readFully(list);
            ByteBuffer b = ByteBuffer.wrap(list);
            for (int at = 0; at + 52 <= list.length; at += 52) {
                String name = new String(list, at, 40, StandardCharsets.US_ASCII);
                int end = name.indexOf('\0');
                if (!zone.equals(end < 0 ? name : name.substring(0, end))) continue;
                int length = b.getInt(at + 44);
                if (length < 44 || length > 1 << 20) return null;
                byte[] data = new byte[length];
                in.seek(zones + (long) b.getInt(at + 40));
                in.readFully(data);
                return new String(data, 0, 4, StandardCharsets.US_ASCII).equals("TZif") ? data : null;
            }
        } catch (IOException e) {
            // not on this phone
        }
        return null;
    }
}
