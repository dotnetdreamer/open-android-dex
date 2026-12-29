package com.ccrstech.openandroiddex.launcher.phonelink;

import java.io.File;
import java.io.IOException;
import java.io.RandomAccessFile;
import java.nio.charset.StandardCharsets;
import java.util.regex.Pattern;

/**
 * Tells a setup of Linux that works from one that waits for bytes which will never
 * come.
 *
 * <p>Void's package tool has no limit of its own. When the network went away under
 * an open connection and nobody told the tool, it waited on without end, also once
 * the network was back (measured in a container, 2026-12-26: a plain read, and no
 * timer on the connection). A phone does tell when it leaves a Wi-Fi, but not when
 * the internet behind that Wi-Fi is gone for a while. Nobody watches this setup, so
 * such a run is ended here, and the next one goes on with what was fetched.
 *
 * <p>It is read off what the run writes, its log and the packages. The processes
 * would say more, but Android does not show an app even its own on every phone.
 */
final class LinkStall {

    /** No byte of a package for this long: that connection is dead. */
    static final long FETCH_MS = 3 * 60_000;
    /** Not a word for this long, in any other step: longer than the longest of them takes on a slow phone. */
    static final long STEP_MS = 10 * 60_000;

    /** What the package tool says last while it fetches: its lists, or a package and the signature of one. */
    private static final Pattern FETCHING = Pattern.compile("\\[\\*] (Updating repository|Downloading)|-repodata: |\\.xbps(\\.sig2?)?: ");

    private LinkStall() {
    }

    /** Nothing has moved in the run under {@code root} for so long that nothing will. */
    static boolean stands(File root, long now) {
        File log = new File(root, "setup.log");
        long last = log.lastModified();
        if (last == 0 || now - last < FETCH_MS) return false;
        last = Math.max(last, Math.max(newest(new File(root, "tmp")), newest(new File(root, "tmp/.oadx-xbps-cache"))));
        long quiet = now - last;
        return quiet >= STEP_MS || quiet >= FETCH_MS && FETCHING.matcher(lastWords(log)).find();
    }

    private static long newest(File dir) {
        long last = 0;
        File[] all = dir.listFiles();
        if (all != null) for (File f : all) last = Math.max(last, f.lastModified());
        return last;
    }

    /** The log's last line. The tool ends the lines about its progress with a return, and starts them over. */
    private static String lastWords(File log) {
        try (RandomAccessFile r = new RandomAccessFile(log, "r")) {
            byte[] b = new byte[(int) Math.min(r.length(), 1000)];
            r.seek(r.length() - b.length);
            r.readFully(b);
            String[] lines = new String(b, StandardCharsets.UTF_8).split("[\\r\\n]+");
            return lines.length == 0 ? "" : lines[lines.length - 1];
        } catch (IOException e) {
            return "";
        }
    }
}
