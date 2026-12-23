package com.ccrstech.openandroiddex.launcher;

import android.os.ParcelFileDescriptor;

import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Implementation;
import org.robolectric.annotation.Implements;
import org.robolectric.annotation.internal.DoNotInstrument;
import org.robolectric.shadows.ShadowParcelFileDescriptor;

import java.io.BufferedReader;
import java.io.File;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.nio.channels.Channels;
import java.nio.channels.Pipe;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * {@link LinuxPty} on a computer, which has neither the library nor a proot:
 * what would have been started is written down, and stays up until the test
 * ends it ({@link #end}).
 *
 * <p>Not instrumented itself, as everything else of this package is in a test
 * that shadows something: instrumenting adds a method of the very name that
 * {@link #__staticInitializer__} has to have.
 */
@DoNotInstrument
@Implements(value = LinuxPty.class, isInAndroidSdk = false)
public class PtyShadow {

    /** One call of {@link LinuxPty#start}, or one run of the program by what {@link LinuxPty#talk} started. */
    static final class Started {
        final int pid;
        final List<String> argv;
        final Map<String, String> env;
        final String cwd;
        final int rows;
        final int cols;
        /** On how many of the phone's cores it is, for good: those of what started it. */
        final int cores;
        private final CountDownLatch ended = new CountDownLatch(1);
        private volatile int status;

        Started(int pid, List<String> argv, Map<String, String> env, String cwd, int rows, int cols, int cores) {
            this.pid = pid;
            this.argv = argv;
            this.env = env;
            this.cwd = cwd;
            this.rows = rows;
            this.cols = cols;
            this.cores = cores;
            CoresShadow.born(pid, cores);
        }
    }

    static final List<Started> started = new CopyOnWriteArrayList<>();
    /** The scripts that start the program (linux-run.sh keep), each up until its input is closed. */
    static final List<Started> parents = new CopyOnWriteArrayList<>();
    /** "rows x cols" of every resize, in order. */
    static final List<String> resized = new CopyOnWriteArrayList<>();
    private static final Map<Integer, Started> up = new ConcurrentHashMap<>();
    /** Ended, and nobody has asked how: a system keeps the answer until somebody does. */
    private static final Map<Integer, Started> over = new ConcurrentHashMap<>();
    /** Say this instead of starting anything. */
    static volatile String refuse;

    /**
     * No process has pids this high, so a signal to one goes nowhere. Each is
     * used once: whoever still waits for one that has ended must not get the
     * next one's end.
     */
    private static final AtomicInteger PIDS = new AtomicInteger(1 << 24);

    static void reset() {
        for (int pid : up.keySet()) end(pid, 0);
        started.clear();
        parents.clear();
        resized.clear();
        refuse = null;
    }

    /** This one's process is over. */
    static synchronized void end(int pid, int status) {
        Started s = up.get(pid);
        if (s == null) return;
        s.status = status;
        over.put(pid, s); // first: whoever looks finds it in one of the two
        up.remove(pid);
        s.ended.countDown();
    }

    /** In place of System.loadLibrary. */
    @Implementation
    protected static void __staticInitializer__() {
    }

    @Implementation
    protected static LinuxPty.Child start(List<String> argv, Map<String, String> env, String cwd,
                                          int rows, int cols) throws IOException {
        if (refuse != null) throw new IOException(refuse);
        return new LinuxPty.Child(begin(argv, env, cwd, rows, cols, CoresShadow.self).pid, -1);
    }

    private static synchronized Started begin(List<String> argv, Map<String, String> env, String cwd,
                                              int rows, int cols, int cores) {
        Started s = new Started(PIDS.getAndIncrement(), argv, env, cwd, rows, cols, cores);
        started.add(s);
        up.put(s.pid, s);
        return s;
    }

    /** linux-run.sh keep, as it is on a phone: a line in is a run, "pid N" and "end CODE" the answer. */
    @Implementation
    protected static LinuxPty.Talk talk(List<String> argv, Map<String, String> env, String cwd) throws IOException {
        if (refuse != null) throw new IOException(refuse);
        // Real pipes, so that an end of them closed is told on the other.
        Pipe in = Pipe.open();
        Pipe out = Pipe.open();
        Started script = new Started(PIDS.getAndIncrement(), argv, env, cwd, 0, 0, CoresShadow.self);
        parents.add(script);
        up.put(script.pid, script);
        List<String> run = new ArrayList<>(argv.subList(0, argv.size() - 1));
        run.add("start");
        Thread t = new Thread(() -> {
            try (BufferedReader lines = new BufferedReader(new InputStreamReader(
                    Channels.newInputStream(in.source()), StandardCharsets.UTF_8));
                 OutputStream say = Channels.newOutputStream(out.sink())) {
                while (lines.readLine() != null) {
                    Started s = begin(run, env, cwd, 0, 0, script.cores);
                    say.write(("pid " + s.pid + "\n").getBytes(StandardCharsets.UTF_8));
                    s.ended.await();
                    say.write(("end " + s.status + "\n").getBytes(StandardCharsets.UTF_8));
                }
            } catch (IOException | InterruptedException gone) {
                // the app's end is closed, or the test is over
            }
            end(script.pid, 0);
        }, "shadow-parent");
        t.setDaemon(true);
        t.start();
        return new LinuxPty.Talk(script.pid, Channels.newOutputStream(in.sink()),
                Channels.newInputStream(out.source()));
    }

    /** Whether the script with this pid is still there. */
    static boolean isUp(int pid) {
        return up.containsKey(pid);
    }

    @Implementation
    protected static void resize(int fd, int rows, int cols) {
        resized.add(rows + "x" + cols);
    }

    @Implementation
    protected static int foreground(int fd) {
        return -1;
    }

    @Implementation
    protected static int waitFor(int pid) {
        Started s = up.get(pid);
        if (s == null) s = over.get(pid);
        if (s == null) return -1;
        try {
            s.ended.await();
        } catch (InterruptedException e) {
            return -1;
        }
        over.remove(pid);
        return s.status;
    }

    /** The terminal's descriptor: an empty file, from which nothing is ever read. */
    @Implements(ParcelFileDescriptor.class)
    public static class Master extends ShadowParcelFileDescriptor {
        @Implementation
        protected static ParcelFileDescriptor adoptFd(int fd) {
            try {
                File f = File.createTempFile("pty", "", RuntimeEnvironment.getApplication().getCacheDir());
                return ParcelFileDescriptor.open(f, ParcelFileDescriptor.MODE_READ_WRITE);
            } catch (IOException e) {
                throw new IllegalStateException(e);
            }
        }
    }
}
