package com.ccrstech.openandroiddex.wmd;

import java.io.File;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;

/**
 * The other app servers on this phone. There can be two at a time, and both
 * right to be there: the app's own, for its windows, and the one of the program
 * that shows the phone's own screen (doc/phone-screen.md), which runs without
 * the app. So nothing one of them holds — a Mute, a file waiting for the
 * installer, the launcher's leave to draw over other apps — is a leftover while
 * its server is running.
 */
final class AppServers {

    /**
     * After its own name, a second one a server has while none of its computers
     * says anything ({@link AppWindow#silent}): their connections are there
     * still, with nobody on them. A socket's name and not a file, so that it
     * goes with the server however that ends.
     */
    static final String SILENT = "-silent";

    private AppServers() {
    }

    /** Whether process {@code pid} is an app server still. */
    static boolean running(String pid) {
        try {
            byte[] cmd = Files.readAllBytes(new File("/proc/" + Integer.parseInt(pid) + "/cmdline").toPath());
            return new String(cmd, StandardCharsets.US_ASCII).contains("AppServer");
        } catch (Exception e) {
            return false;
        }
    }

    /**
     * Whether a computer is on the server listening on {@code socket} now. One
     * whose computer has gone, or gone silent, keeps running for a while, in
     * case it comes back; it holds nothing a new one may not take over.
     */
    static boolean inUse(String socket) {
        try {
            return heard(new String(Files.readAllBytes(new File("/proc/net/unix").toPath()), StandardCharsets.UTF_8), socket);
        } catch (Exception e) {
            return false;
        }
    }

    /**
     * {@link #inUse}, from {@code /proc/net/unix}: a line for each socket, its
     * state in the sixth column and its name in the last. A connection carries
     * the name of the socket it was made on, so the listening one (state 01)
     * alone is a server nobody is on; a connection's state is 03.
     */
    static boolean heard(String unix, String socket) {
        boolean connected = false;
        for (String line : unix.split("\n")) {
            String[] f = line.trim().split("\\s+");
            if (f.length < 8) continue;
            if (f[7].equals("@" + socket + SILENT)) return false;
            connected |= f[5].equals("03") && f[7].equals("@" + socket);
        }
        return connected;
    }
}
