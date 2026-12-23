package com.ccrstech.openandroiddex.launcher;

import android.os.ParcelFileDescriptor;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.Map;

/**
 * Java's half of libdexpty.so (openandroiddex-linux/pty/dexpty.c): programs
 * started on a terminal of their own, which ProcessBuilder cannot do, and the
 * one script that starts others ({@link #talk}), as clean as a terminal's.
 *
 * <p>Only a Linux without a desktop uses it, so only LinuxOnDroid ships the
 * library: nothing in the desktop launcher may touch this class.
 */
final class LinuxPty {

    private LinuxPty() {
    }

    static {
        System.loadLibrary("dexpty");
    }

    /** What {@link #start} started. */
    static final class Child {
        final int pid;
        /** The terminal's descriptor, the caller's to close. */
        final int fd;

        Child(int pid, int fd) {
            this.pid = pid;
            this.fd = fd;
        }
    }

    /** What {@link #talk} started: it reads what is written here, and what it prints is read here. */
    static final class Talk {
        final int pid;
        final OutputStream in;
        /** Its errors too. At its end once nothing has it open to write any more. */
        final InputStream out;

        Talk(int pid, OutputStream in, InputStream out) {
            this.pid = pid;
            this.in = in;
            this.out = out;
        }
    }

    /**
     * Start {@code argv} on a terminal of this size, as the leader of a session
     * of its own, so its pid is also a process-group id.
     *
     * <p>The caller waits for the pid ({@link #waitFor}) on a thread of its
     * own: nothing else reaps it.
     */
    static Child start(List<String> argv, Map<String, String> env, String cwd,
                       int rows, int cols) throws IOException {
        int[] r = spawn(packed(argv), vars(env), packed(java.util.Collections.singletonList(cwd)),
                rows, cols, -1, -1);
        return new Child(r[0], r[1]);
    }

    /** The same without a terminal, on two pipes. The streams are the caller's to close. */
    static Talk talk(List<String> argv, Map<String, String> env, String cwd) throws IOException {
        ParcelFileDescriptor[] in = ParcelFileDescriptor.createPipe();
        ParcelFileDescriptor[] out = null;
        int pid = 0;
        try {
            out = ParcelFileDescriptor.createPipe();
            pid = spawn(packed(argv), vars(env), packed(java.util.Collections.singletonList(cwd)),
                    0, 0, in[0].getFd(), out[1].getFd())[0];
            return new Talk(pid, new ParcelFileDescriptor.AutoCloseOutputStream(in[1]),
                    new ParcelFileDescriptor.AutoCloseInputStream(out[0]));
        } finally {
            // The child's two ends, and all four when there is no child.
            in[0].close();
            if (out != null) out[1].close();
            if (pid == 0) {
                in[1].close();
                if (out != null) out[0].close();
            }
        }
    }

    private static byte[] vars(Map<String, String> env) {
        java.util.List<String> vars = new java.util.ArrayList<>();
        for (Map.Entry<String, String> e : env.entrySet()) vars.add(e.getKey() + "=" + e.getValue());
        return packed(vars);
    }

    /** Each string followed by a NUL, which is what the C half takes apart again. */
    static byte[] packed(List<String> strings) {
        ByteArrayOutputStream b = new ByteArrayOutputStream();
        for (String s : strings) {
            byte[] raw = s.getBytes(StandardCharsets.UTF_8);
            b.write(raw, 0, raw.length);
            b.write(0);
        }
        return b.toByteArray();
    }

    private static native int[] spawn(byte[] argv, byte[] envp, byte[] cwd,
                                      int rows, int cols, int in, int out) throws IOException;

    /** Tell the terminal its size; the kernel tells the program, if it changed. */
    static native void resize(int fd, int rows, int cols);

    /** The process group that has the terminal now, or -1. */
    static native int foreground(int fd);

    /**
     * Have this thread, by its id, run on these of the phone's cores only, one bit for each.
     * Those Android does not leave the app are none of them: false when no other is among them.
     */
    static native boolean place(int thread, long cores);

    /** Blocks until {@code pid} ends: its exit status, 128 + the signal that ended it, or -1. */
    static native int waitFor(int pid);
}
