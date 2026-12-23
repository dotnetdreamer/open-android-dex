package com.ccrstech.openandroiddex.launcher;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.net.wifi.WifiManager;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.os.ParcelFileDescriptor;
import android.os.PowerManager;
import android.os.SystemClock;
import android.system.ErrnoException;
import android.system.Os;
import android.system.OsConstants;

import java.io.BufferedReader;
import java.io.File;
import java.io.FileDescriptor;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.io.RandomAccessFile;
import java.nio.channels.FileLock;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TimeZone;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.RejectedExecutionException;
import java.util.concurrent.ScheduledFuture;
import java.util.concurrent.ScheduledThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.regex.Pattern;

/**
 * A Linux without a desktop, at work (doc/linux-without-a-desktop.md): its
 * terminals, and the one program its user asked to keep running.
 *
 * <p>There is one of these, in the {@code :linux} process, which is where both
 * {@link LinuxService} and {@link LinuxTerminalActivity} live. The terminal's
 * window shares the process with what runs in it on purpose: what a program
 * prints goes from its terminal to the screen with nothing in between, and a
 * window on screen keeps the process, and everything it started, among the
 * last Android would end. Closing the window ends nothing. What runs is held
 * here, and the service keeps the process up for as long as {@link #on} says.
 *
 * <p>Every process of the guest is started and ended on one thread of this
 * class's own ({@link #io}). A proot is told apart by its pid, and what runs
 * under it by who traces it.
 *
 * <p>Only LinuxOnDroid has any of this: it is the build with a home screen to
 * start it from, and the only one that ships libdexpty.so.
 */
final class LinuxHeadless {

    // ── files: what the other processes of the app read and write ──

    /** Locked while anything of the guest runs. {@link RuntimeLock}'s rules hold for it too. */
    private static File liveLock(Context ctx) {
        return new File(ctx.getFilesDir(), "linux-live.lock");
    }

    /** What runs, in words for {@link #now}. */
    private static File liveFile(Context ctx) {
        return new File(ctx.getFilesDir(), "linux-live");
    }

    /**
     * The program is to be kept running: from Start until Stop, in the boot it
     * names. A later boot is {@link LinuxBoot}'s to decide.
     */
    private static File keepFile(Context ctx) {
        return new File(ctx.getFilesDir(), "linux-keep");
    }

    /** "Keep working with the screen off", switched off. */
    private static File restFile(Context ctx) {
        return new File(ctx.getFilesDir(), "linux-rest");
    }

    /** The program, as the guest has it: root's to edit there too. */
    static File program(Context ctx) {
        return new File(Linux.root(ctx), "rootfs/root/start.sh");
    }

    /**
     * There is a program to keep running. In a Linux that began without a
     * desktop, whatever was added since: a start.sh in one that had its desktop
     * from the start is its user's own, and nobody's to run.
     */
    static boolean hasProgram(Context ctx) {
        return (Linux.builtWithoutDesktop(ctx) || Linux.startedWithoutDesktop(ctx)) && program(ctx).exists();
    }

    /** What the program prints. */
    static File programLog(Context ctx) {
        return new File(Linux.root(ctx), "rootfs/var/log/start.log");
    }

    /** The line that begins each run in the log. */
    static final Pattern START_MARK = Pattern.compile(
            "^--- \\d{4}-\\d\\d-\\d\\d \\d\\d:\\d\\d:\\d\\d ---$", Pattern.MULTILINE);

    /** As many bytes as {@link #START_MARK} and the end of its line are. */
    private static final int START_LINE = 28;

    /**
     * What the program printed first in the run that begins here in the log
     * ({@link Now#log}): no more than this many bytes of it, and then whole lines.
     */
    static String logHead(Context ctx, long from, int max) {
        File f = programLog(ctx);
        if (from <= 0 || !f.isFile()) return "";
        try (RandomAccessFile in = new RandomAccessFile(f, "r")) {
            byte[] b = new byte[(int) Math.max(0, Math.min(max, in.length() - from))];
            in.seek(from);
            in.readFully(b);
            String s = new String(b, StandardCharsets.UTF_8);
            // A last line without its end is one that is still being written, unless it was cut off here.
            return printed(b.length < max ? s : s.substring(0, s.lastIndexOf('\n') + 1));
        } catch (IOException e) {
            return "";
        }
    }

    /** The end of what the program printed, for reading: whole lines, no more than this many bytes of it. */
    static String logTail(Context ctx, int max) {
        File f = programLog(ctx);
        if (!f.isFile()) return ""; // the guest decides what is there, a pipe included
        try (RandomAccessFile in = new RandomAccessFile(f, "r")) {
            long from = Math.max(0, in.length() - max);
            byte[] b = new byte[(int) (in.length() - from)];
            in.seek(from);
            in.readFully(b);
            String s = new String(b, StandardCharsets.UTF_8);
            int line = from == 0 ? -1 : s.indexOf('\n');
            return printed(s.substring(line + 1));
        } catch (IOException e) {
            return ""; // cut this very moment (trim): there is a next look
        }
    }

    /** What a program wrote for a terminal, as text: no colours, and of a line drawn over again its last state. */
    static String printed(String s) {
        s = ESCAPES.matcher(s).replaceAll("").replace("\r\n", "\n");
        StringBuilder out = new StringBuilder(s.length());
        for (int from = 0, end; from < s.length(); from = end + 1) {
            end = s.indexOf('\n', from);
            if (end < 0) end = s.length();
            // Not the return a line ends with: nothing was drawn over that one yet.
            int again = s.lastIndexOf('\r', end - 2);
            for (int i = Math.max(from, again + 1); i < end; i++) {
                char c = s.charAt(i);
                if (c >= ' ' && c != 0x7f || c == '\t') out.append(c);
            }
            if (end < s.length()) out.append('\n');
        }
        return out.toString();
    }

    private static final Pattern ESCAPES = Pattern.compile(
            "\\x1b\\[[0-?]*[ -/]*[@-~]|\\x1b\\][^\\x07\\x1b]*(\\x07|\\x1b\\\\)?|\\x1b.");

    static boolean keepAwake(Context ctx) {
        return !restFile(ctx).exists();
    }

    static void setKeepAwake(Context ctx, boolean on) {
        File f = restFile(ctx);
        if (on) f.delete();
        else write(f, "1\n");
    }

    /** The user pressed Start in this boot and has not pressed Stop. */
    static boolean wanted(Context ctx) {
        File f = keepFile(ctx);
        return f.exists() && !Linux.isRemoving(ctx)
                && LinuxBoot.sameBoot(LinuxBoot.bootId(ctx), Linux.readFile(f).trim());
    }

    static void setWanted(Context ctx, boolean on) {
        File f = keepFile(ctx);
        if (on) write(f, LinuxBoot.bootId(ctx) + "\n");
        else f.delete();
    }

    /** The commands to keep running, without the line that only says what runs them; "" for none. */
    static String programText(Context ctx) {
        String s;
        try {
            // All of it: what is saved again after an edit is this.
            File f = program(ctx);
            s = f.isFile() ? new String(Files.readAllBytes(f.toPath()), StandardCharsets.UTF_8) : "";
        } catch (IOException e) {
            s = "";
        }
        return s.startsWith(SHEBANG) ? s.substring(SHEBANG.length()).trim() : s.trim();
    }

    private static final String SHEBANG = "#!/bin/sh\n";

    /**
     * Save the commands to keep running; empty is none. Written beside the old
     * file and renamed over it, so a program starting this moment reads one or
     * the other.
     */
    static boolean saveProgram(Context ctx, String text) {
        File f = program(ctx);
        text = text.replace("\r\n", "\n").replace('\r', '\n').trim();
        if (text.isEmpty()) return !f.exists() || f.delete();
        if (!write(f, (text.startsWith("#!") ? "" : SHEBANG) + text + "\n")) return false;
        f.setExecutable(true, false);
        return true;
    }

    /** What runs, as anyone in the app may ask. */
    static final class Now {
        /** Something of the guest runs: a terminal, the program, or what one of them left running. */
        boolean on;
        /** One of {@link LinuxKeeper}'s states. */
        int program;
        /** Wall clock the program has been up since, or is tried again at; 0 for neither. */
        long at;
        /** What it last ended with. */
        int exit;
        int restarts;
        /** The running program's proot, 0 without one: a process anyone in the app may look at. */
        int pid;
        /** Where in its log what this run prints begins; 0 for no telling. */
        long log;
        int terminals;
        /** Terminals closed with something still running in them. */
        int left;

        String pack() {
            return "program=" + program + "\nat=" + at + "\nexit=" + exit + "\nrestarts=" + restarts
                    + "\npid=" + pid + "\nlog=" + log + "\nterminals=" + terminals + "\nleft=" + left + "\n";
        }

        static Now unpack(String s) {
            Now n = new Now();
            for (String line : s.split("\n")) {
                int eq = line.indexOf('=');
                if (eq < 0) continue;
                long v;
                try {
                    v = Long.parseLong(line.substring(eq + 1).trim());
                } catch (NumberFormatException e) {
                    continue;
                }
                switch (line.substring(0, eq)) {
                    case "program": n.program = (int) v; break;
                    case "at": n.at = v; break;
                    case "exit": n.exit = (int) v; break;
                    case "restarts": n.restarts = (int) v; break;
                    case "pid": n.pid = (int) v; break;
                    case "log": n.log = v; break;
                    case "terminals": n.terminals = (int) v; break;
                    case "left": n.left = (int) v; break;
                    default: break;
                }
            }
            return n;
        }
    }

    /**
     * What runs now. From any process: the one it runs in looks at itself, and
     * the others at what that one wrote, which counts only while the kernel
     * says it is still there ({@link RuntimeLock#heldElsewhere}). Written words
     * outlive a process that was killed; a lock does not.
     */
    static Now now(Context ctx) {
        LinuxHeadless here = one;
        if (here != null) return here.snapshot();
        Now n = Now.unpack(Linux.readFile(liveFile(ctx)));
        Boolean held = RuntimeLock.heldElsewhere(liveLock(ctx));
        n.on = held != null && held;
        if (!n.on) {
            n.pid = 0;
            n.terminals = 0;
            n.left = 0;
            // Finished stays finished. Running does not outlive its process.
            if (n.program != LinuxKeeper.DONE) {
                n.program = LinuxKeeper.OFF;
                n.at = 0;
            }
        }
        return n;
    }

    // ── the one there is ──

    interface Listener {
        /** Main thread: something started, ended, or changed its name. */
        void changed();
    }

    private static volatile LinuxHeadless one;

    /** Only ever from the {@code :linux} process. */
    static LinuxHeadless of(Context ctx) {
        LinuxHeadless h = one;
        if (h != null) return h;
        synchronized (LinuxHeadless.class) {
            if (one == null) one = new LinuxHeadless(ctx.getApplicationContext());
            return one;
        }
    }

    private final Context ctx;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final ScheduledThreadPoolExecutor io = new ScheduledThreadPoolExecutor(1, r -> {
        Thread t = new Thread(() -> {
            // What it starts is born with this thread's priority.
            android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_DEFAULT);
            r.run();
        }, "linux-guest");
        t.setDaemon(true);
        return t;
    });
    private final LinuxAppRunner.Census census = new LinuxAppsService.ProcCensus();
    private final LinuxKeeper keeper = new LinuxKeeper(new ProgramRunner());

    /** Everything below is guarded by {@code this}. */
    private final List<Session> sessions = new ArrayList<>();
    /** Every proot that is up: a terminal's, open or closed, by its session, and the program's by null. */
    private final Map<Integer, Session> proots = new HashMap<>();
    private int opening;
    /** The distribution whose words were last put above a prompt. Only on {@link #io}. */
    private LinuxDistro greeted;

    private volatile Listener service;
    private volatile Listener window;

    private LinuxHeadless(Context ctx) {
        this.ctx = ctx;
        io.setRemoveOnCancelPolicy(true);
    }

    void setService(Listener l) {
        service = l;
    }

    /** The terminal's window while it is on screen, or null: nothing has to keep the phone awake then. */
    void setWindow(Listener l) {
        window = l;
        later(this::awake);
    }

    /** Something of the guest runs, or is about to. */
    boolean on() {
        synchronized (this) {
            if (opening > 0 || !proots.isEmpty()) return true;
        }
        return keeper.on();
    }

    synchronized List<Session> sessions() {
        return new ArrayList<>(sessions);
    }

    private Now snapshot() {
        Now n = new Now();
        n.on = on();
        n.program = keeper.state();
        n.exit = keeper.exit();
        n.restarts = keeper.restarts();
        long wall = System.currentTimeMillis();
        if (n.program == LinuxKeeper.RUNNING) {
            n.at = wall - keeper.upMs();
            n.pid = keeper.pid();
            n.log = runAt;
        } else if (n.program == LinuxKeeper.WAITING) {
            n.at = wall + keeper.waitMs();
        }
        synchronized (this) {
            n.terminals = sessions.size();
            for (Session s : proots.values()) if (s != null && s.closed) n.left++;
        }
        return n;
    }

    /** Tell everyone who shows it, and see whether the phone still has to stay awake. */
    private void changed() {
        main.post(() -> {
            Listener s = service;
            if (s != null) s.changed();
            Listener w = window;
            if (w != null) w.changed();
        });
        later(() -> {
            write(liveFile(ctx), snapshot().pack());
            awake();
        });
    }

    private void later(Runnable r) {
        try {
            io.execute(() -> {
                try {
                    r.run();
                } catch (RuntimeException e) {
                    // The executor would keep it to itself.
                    DexLog.warn("linux", "the guest", e);
                }
            });
        } catch (RejectedExecutionException e) {
            DexLog.warn("linux", "the guest's thread is gone", e);
        }
    }

    // ── starting ──

    private boolean staged;

    /** What linux-run.sh needs beside it, and what a new guest needs told. On {@link #io}. */
    private void stage() throws IOException {
        File script = new File(Linux.root(ctx), "linux-run.sh");
        if (staged && script.exists()) return;
        // Fresh from the APK once in this process's life, so an update's reaches
        // a guest that is set up already; whole or not at all.
        File tmp = new File(script.getPath() + ".tmp");
        try (InputStream in = ctx.getAssets().open("linux/linux-run.sh");
             OutputStream out = new FileOutputStream(tmp)) {
            byte[] buf = new byte[1 << 14];
            for (int n; (n = in.read(buf)) > 0; ) out.write(buf, 0, n);
        }
        if (!tmp.renameTo(script)) throw new IOException("cannot replace " + script);
        write(new File(Linux.root(ctx), "proc-stat"), procStat((int) Os.sysconf(OsConstants._SC_NPROCESSORS_CONF),
                (System.currentTimeMillis() - SystemClock.elapsedRealtime()) / 1000));
        nameGroups(new File(Linux.root(ctx), "rootfs/etc/group"));
        staged = true;
    }

    /**
     * A name in the guest for every group Android has this app in. They come
     * along into it (proot makes root of the user and leaves the groups), and
     * Ubuntu's shell begins each terminal with a complaint about every one that
     * has none. linux-setup.sh names those that any app or shell can be in. Not
     * known there are the ones with this app's own number in them, and what a
     * later Android adds.
     */
    private static void nameGroups(File groups) {
        try {
            String has = new String(Files.readAllBytes(groups.toPath()), StandardCharsets.UTF_8);
            String add = unnamed(has, new String(Files.readAllBytes(
                    new File("/proc/self/status").toPath()), StandardCharsets.UTF_8));
            if (add.isEmpty()) return;
            try (FileOutputStream out = new FileOutputStream(groups, true)) {
                out.write(((has.isEmpty() || has.endsWith("\n") ? "" : "\n") + add).getBytes(StandardCharsets.UTF_8));
            }
        } catch (IOException | RuntimeException e) {
            // Only names, for people to read. Nothing in the guest needs them.
            DexLog.warn("linux", "Android's groups have no names in Linux", e);
        }
    }

    /** The lines /etc/group lacks for the groups of a process, as /proc has them ("Groups: 3003 9997 20275"). */
    static String unnamed(String groups, String status) {
        StringBuilder add = new StringBuilder();
        for (String line : status.split("\n")) {
            if (!line.startsWith("Groups:")) continue;
            for (String id : line.substring("Groups:".length()).trim().split("\\s+")) {
                if (id.isEmpty() || groups.contains(":" + id + ":")) continue;
                add.append("aid_").append(id).append(":x:").append(id).append(":\n");
            }
        }
        return add.toString();
    }

    /**
     * /proc/stat for a phone that hides its own from apps, which is all of them
     * since Android 8: a line for each core, and when the phone started. The
     * times are made up and stand still, so a monitor shows an idle phone; what
     * counts is the number of lines, which is how Node.js counts the cores.
     */
    static String procStat(int cores, long bootedAt) {
        StringBuilder b = new StringBuilder("cpu  ").append(100L * cores).append(" 0 ")
                .append(100L * cores).append(' ').append(10000L * cores).append(" 0 0 0 0 0 0\n");
        for (int i = 0; i < cores; i++) b.append("cpu").append(i).append(" 100 0 100 10000 0 0 0 0 0 0\n");
        return b.append("intr 0\nctxt 0\nbtime ").append(bootedAt)
                .append("\nprocesses 1\nprocs_running 1\nprocs_blocked 0\nsoftirq 0\n").toString();
    }

    /** Before anything of the guest is started, on {@link #io}: what it needs is there, and the lock is held. */
    private void ready() throws IOException {
        File root = Linux.root(ctx);
        if (Linux.isRemoving(ctx) || !new File(root, "rootfs/bin/sh").exists()
                && !new File(root, "rootfs/etc/passwd").exists()) {
            throw new IOException("there is no Linux to run it in");
        }
        stage();
        try {
            String zone = TimeZone.getDefault().getID();
            if (LinuxZone.set(new File(root, "rootfs"), zone, LinuxZone.TZDATA)) {
                DexLog.step("linux", "time zone: " + zone);
            }
        } catch (IOException | RuntimeException e) {
            DexLog.warn("linux", "Linux keeps the time zone it has", e);
        }
        hold();
    }

    private List<String> script(String mode) {
        return Arrays.asList("/system/bin/sh", new File(Linux.root(ctx), "linux-run.sh").getAbsolutePath(), mode);
    }

    private Map<String, String> env() {
        // The app's own environment under the scripts', as ProcessBuilder has it
        // for every other script of the guest.
        Map<String, String> env = new HashMap<>(System.getenv());
        env.putAll(Linux.scriptEnv(ctx));
        env.put("LINUX_PROC_STAT", new File(Linux.root(ctx), "proc-stat").getAbsolutePath());
        env.put("LINUX_LOG", programLog(ctx).getAbsolutePath());
        return env;
    }

    private LinuxPty.Child terminal(int rows, int cols) throws IOException {
        ready();
        LinuxPty.Child c = LinuxPty.start(script("term"), env(), Linux.root(ctx).getAbsolutePath(), rows, cols);
        DexLog.step("linux", "started a terminal (" + c.pid + ") in " + LinuxCores.where("self"));
        return c;
    }

    /** A process of {@link #proots} has gone. Any thread. */
    private void gone(int pid) {
        synchronized (this) {
            proots.remove(pid);
        }
        later(this::release);
        changed();
    }

    // ── the lock that says something runs ──

    private RandomAccessFile lockFile;
    private FileLock lock;

    /** On {@link #io}, before a spawn: there is no moment with a guest and no lock. */
    private void hold() {
        if (lock != null && lock.isValid()) return;
        try {
            if (lockFile == null) lockFile = new RandomAccessFile(liveLock(ctx), "rw");
            // The home screen asking takes the same lock for an instant.
            for (int i = 0; i < 200 && lock == null; i++) {
                lock = lockFile.getChannel().tryLock();
                if (lock == null) Thread.sleep(10);
            }
        } catch (IOException | InterruptedException | IllegalStateException e) {
            DexLog.warn("linux", "the guest's lock was not taken; the home screen will not see it run", e);
        }
    }

    private void release() {
        // Up between two runs, and not beyond the last.
        if (parent != null && !keeper.on()) {
            parent.close();
            parent = null;
        }
        if (on()) return;
        try {
            if (lock != null) lock.release();
            if (lockFile != null) lockFile.close();
        } catch (IOException ignored) {
            // closed or not, nothing of it is used again
        }
        lock = null;
        lockFile = null;
    }

    // ── terminals ──

    interface Opened {
        /** Main thread. {@code s} is null when it did not open, and {@code why} says why not. */
        void done(Session s, String why);
    }

    /** Asked for by the window, so with the app in front: the service may be started. */
    void open(int rows, int cols, Opened then) {
        synchronized (this) {
            opening++;
        }
        // Counted above first: the service looks whether there is anything to stay for.
        LinuxService.guestStarts(ctx);
        later(() -> {
            Session s = null;
            String why = null;
            try {
                LinuxPty.Child c = terminal(rows, cols);
                s = new Session(c, rows, cols);
                greet(s);
            } catch (IOException | RuntimeException | LinkageError e) {
                DexLog.warn("linux", "no terminal", e);
                why = String.valueOf(e.getMessage());
            }
            synchronized (this) {
                opening--;
                if (s != null) {
                    s.number = 1;
                    for (Session o : sessions) s.number = Math.max(s.number, o.number + 1);
                    sessions.add(s);
                    proots.put(s.pid, s);
                }
            }
            if (s != null) s.begin();
            else release();
            Session opened = s;
            String reason = why;
            main.post(() -> then.done(opened, reason));
            changed();
        });
    }

    /**
     * Above the first prompt, how this Linux installs a program: the one thing no
     * two of them share. Again after another distribution was installed, which
     * does not need a new process.
     */
    private void greet(Session s) {
        LinuxDistro d = LinuxDistro.selected(ctx);
        if (d.add.isEmpty() || d == greeted) return;
        greeted = d;
        String words = words().getString(R.string.te_welcome, d.label, d.add).replace("\n", "\r\n");
        byte[] b = ("\033[2m" + words + "\033[0m\r\n").getBytes(StandardCharsets.UTF_8);
        s.term.feed(b, 0, b.length);
    }

    /** The app in the language chosen for it. */
    private Context words() {
        return DexLocale.wrap(ctx);
    }

    /** One terminal: a proot with root's shell in it, and what they have printed. */
    final class Session implements Term.Host {
        /** What its tab is called: one more than the last of those open, so the first is 1. */
        int number;
        final int pid;
        final Term term;
        /** Drawn anew when something was printed. Any thread calls it. */
        volatile Runnable onOutput;
        /** Rung by a program: on the main thread. */
        volatile Runnable onBell;
        /** Its shell has ended, or its tab was closed. It may still be running something. */
        private volatile boolean closed;
        /** The proot has gone. */
        private volatile boolean over;

        private final int fd;
        private final ParcelFileDescriptor master;
        private final LinkedBlockingQueue<byte[]> typed = new LinkedBlockingQueue<>();

        private Session(LinuxPty.Child c, int rows, int cols) {
            pid = c.pid;
            fd = c.fd;
            master = ParcelFileDescriptor.adoptFd(c.fd);
            term = new Term(rows, cols, this);
        }

        private void begin() {
            Thread r = new Thread(this::read, "linux-term-" + number);
            r.setDaemon(true);
            r.start();
            // Writing waits when a program does not read, so it has a thread too:
            // a long paste must not hold up the screen.
            Thread w = new Thread(this::write, "linux-type-" + number);
            w.setDaemon(true);
            w.start();
        }

        private void read() {
            byte[] buf = new byte[1 << 16];
            try (FileInputStream in = new FileInputStream(master.getFileDescriptor())) {
                for (int n; (n = in.read(buf)) > 0; ) {
                    if (closed) continue; // read on, or what still runs in it would stop at a full terminal
                    try {
                        term.feed(buf, 0, n);
                    } catch (RuntimeException e) {
                        // Whatever a program printed, the guest must not end over it.
                        DexLog.warn("linux", "terminal " + number, e);
                    }
                    Runnable r = onOutput;
                    if (r != null) r.run();
                }
            } catch (IOException ended) {
                // EIO: nothing has the other end open any more
            }
            int code = LinuxPty.waitFor(pid);
            over = true;
            synchronized (this) {
                try {
                    master.close();
                } catch (IOException ignored) {
                }
            }
            typed.offer(new byte[0]); // the writer's sign to go
            if (!closed) {
                // The proot went without its shell saying goodbye: it never
                // started, or something killed it. What it printed stays to be
                // read, with this under it.
                byte[] b = ("\r\n\033[0;7m " + words().getString(R.string.te_ended, code) + " \033[0m\r\n")
                        .getBytes(StandardCharsets.UTF_8);
                term.feed(b, 0, b.length);
                Runnable r = onOutput;
                if (r != null) r.run();
            }
            DexLog.step("linux", "terminal " + number + " ended (" + code + ")");
            gone(pid);
        }

        private void write() {
            try (FileOutputStream out = new FileOutputStream(master.getFileDescriptor())) {
                while (!over) {
                    byte[] b = typed.take();
                    if (b.length > 0) out.write(b);
                }
            } catch (IOException | InterruptedException e) {
                // the terminal has gone
            }
        }

        /** What was typed, pasted or pressed. */
        void send(byte[] b) {
            if (b != null && b.length > 0 && !over) typed.offer(b);
        }

        void resize(int rows, int cols) {
            if (rows == term.rows() && cols == term.cols()) return;
            term.resize(rows, cols);
            synchronized (this) {
                if (!over) LinuxPty.resize(fd, rows, cols);
            }
        }

        /** Nothing more will come from it: Enter closes it. */
        boolean over() {
            return over;
        }

        @Override
        public void reply(byte[] data) {
            send(data);
        }

        @Override
        public void title(String title) {
            // tabs are numbered, and stay that way
        }

        @Override
        public void bell() {
            Runnable r = onBell;
            if (r != null) main.post(r);
        }

        @Override
        public void clipboard(String text) {
            main.post(() -> {
                try {
                    ClipboardManager cm = ctx.getSystemService(ClipboardManager.class);
                    if (cm != null) cm.setPrimaryClip(ClipData.newPlainText("Linux", text));
                } catch (RuntimeException e) {
                    DexLog.warn("linux", "clipboard", e);
                }
            });
        }

        /** `exit`, or Ctrl+D: the tab goes. A server started from it in the background stays. */
        @Override
        public void shellEnded(int status) {
            shut(this);
        }
    }

    /** The user closed its tab: the shell is told, as when any terminal's window closes. */
    void close(Session s) {
        if (!shut(s)) return;
        later(() -> {
            if (s.over) return;
            Set<Integer> tell = new HashSet<>();
            List<LinuxAppRunner.Proc> all = census.ours();
            if (all == null) { // no telling what runs under it: all of it goes
                signal(s.pid, OsConstants.SIGQUIT);
                return;
            }
            tell.addAll(shellOf(all, s.pid));
            int front;
            synchronized (s) {
                front = s.over ? -1 : LinuxPty.foreground(s.fd);
            }
            // Never the group the proot itself is in.
            if (front > 1 && front != s.pid) signal(-front, OsConstants.SIGHUP);
            for (int pid : tell) signal(pid, OsConstants.SIGHUP);
        });
    }

    /** Off the list of tabs. @return false when it was already */
    private boolean shut(Session s) {
        synchronized (this) {
            if (s.closed) return false;
            s.closed = true;
            sessions.remove(s);
        }
        changed();
        return true;
    }

    /**
     * A terminal's own two processes: linux-run.sh's `sh`, which the proot
     * started, and root's shell, which that one did.
     */
    static Set<Integer> shellOf(List<LinuxAppRunner.Proc> all, int proot) {
        Set<Integer> own = new HashSet<>();
        int first = -1;
        for (LinuxAppRunner.Proc p : all) {
            if (p.tracer == proot && p.ppid == proot && (first < 0 || p.pid < first)) first = p.pid;
        }
        if (first < 0) return own;
        own.add(first);
        int shell = -1;
        for (LinuxAppRunner.Proc p : all) {
            if (p.tracer == proot && p.ppid == first && (shell < 0 || p.pid < shell)) shell = p.pid;
        }
        if (shell > 0) own.add(shell);
        return own;
    }

    // ── the program ──

    /** Start pressed, or the phone started and Linux starts with it. */
    void startProgram() {
        boolean any = hasProgram(ctx);
        setWanted(ctx, any);
        if (any) soon(keeper::start);
    }

    /** What {@link #startProgram} asked for, once this process was killed; nothing when it is up. */
    void resumeProgram() {
        if (keeper.on() || !wanted(ctx)) return;
        if (!hasProgram(ctx)) {
            // Deleted in the guest. Still wanted, it would hold the service up for nothing.
            setWanted(ctx, false);
            return;
        }
        soon(() -> {
            if (!keeper.on()) keeper.start();
        });
    }

    /** With the text it has now. */
    void restartProgram() {
        setWanted(ctx, true);
        soon(() -> {
            try {
                // Now, while the home screen holds this process up: the program
                // may take seconds to end, and the window may be gone by then.
                renew();
            } catch (IOException | LinkageError e) {
                DexLog.warn("linux", "no new parent for the program", e);
            }
            keeper.restart();
        });
    }

    /** By then a process that was brought to the front has its cores, or is not getting them. */
    private static final long LIFT_MS = 1000;

    /**
     * Have the program started, on {@link #io}, and counted from this moment:
     * the service looks at {@link #on} straight after.
     *
     * <p>The program is born where this process is ({@link Parent}), and this
     * process may be on its way up: the home screen asks for that just before
     * (LinuxHomeProgram), and after a restart by Android the service is still
     * becoming one in the foreground. So it is given a second to get there.
     */
    private void soon(Runnable r) {
        synchronized (this) {
            opening++;
        }
        lifted(r, SystemClock.elapsedRealtime() + LIFT_MS);
    }

    private void lifted(Runnable r, long until) {
        later(() -> {
            boolean waits = false;
            try {
                if (SystemClock.elapsedRealtime() < until
                        && LinuxCores.few(LinuxCores.of("self"), LinuxCores.all())) {
                    io.schedule(() -> lifted(r, until), 50, TimeUnit.MILLISECONDS);
                    waits = true;
                } else if (wanted(ctx)) { // or Stop was pressed meanwhile
                    r.run();
                }
            } finally {
                if (!waits) {
                    synchronized (this) {
                        opening--;
                    }
                    changed();
                }
            }
        });
    }

    void stopProgram() {
        setWanted(ctx, false);
        later(() -> {
            keeper.stop();
            release();
        });
    }

    /** What the next run is started by, or null. On {@link #io}, like all that is done with it. */
    private Parent parent;
    /** {@link Now#log} of the last run that was started. Set on {@link #io}. */
    private volatile long runAt;

    /**
     * See to {@link #parent}: a new one when there is none, or when this process
     * has more cores now than it. Or when it was told something else than holds
     * now: the shared folder, for one, is there once the user has allowed it.
     * But not for fewer cores than it has, since nothing gets those back to a
     * program that failed behind other windows.
     */
    private void renew() throws IOException {
        Parent was = parent;
        Map<String, String> env = env();
        if (was != null) {
            int has = LinuxCores.of(String.valueOf(was.pid));
            int now = LinuxCores.of("self");
            if (has > now || has == now && env.equals(was.env)) return;
        }
        ready();
        parent = new Parent(env);
        if (was != null) was.close();
    }

    /**
     * The script that starts the program, each time ({@code linux-run.sh keep}).
     * What an app starts stays for good on the cores the app had at that moment
     * ({@link LinuxCores}), and a server fails, and is started again, when no
     * window of the app is on screen: on a Samsung it would be on three or four
     * small cores from its first failure on. So the user's press on Start starts
     * this, and this starts the program, the first time and every other time.
     */
    private final class Parent {
        final int pid;
        /** What it was told about the phone, and tells every program it starts. */
        final Map<String, String> env;
        private final LinuxPty.Talk sh;
        /** For each run asked for, the program's pid; 0 when none came of it. */
        private final LinkedBlockingQueue<Integer> begun = new LinkedBlockingQueue<>();
        /** It did not answer, and nobody waits for it any more. */
        private volatile boolean lost;

        Parent(Map<String, String> env) throws IOException {
            this.env = env;
            sh = LinuxPty.talk(script("keep"), env, Linux.root(ctx).getAbsolutePath());
            pid = sh.pid;
            DexLog.step("linux", "the program is started from (" + pid + ") in "
                    + LinuxCores.where(String.valueOf(pid)));
            Thread t = new Thread(this::listen, "linux-program");
            t.setDaemon(true);
            t.start();
        }

        /** Have it start the program. */
        int run() throws IOException {
            sh.in.write('\n');
            sh.in.flush();
            Integer child = null;
            try {
                child = begun.poll(20, TimeUnit.SECONDS);
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
            }
            if (child == null) {
                lost = true;
                signal(-pid, OsConstants.SIGKILL);
            }
            if (child == null || child == 0) throw new IOException("linux-run.sh did not start it");
            return child;
        }

        private void listen() {
            int child = 0;
            try (BufferedReader in = new BufferedReader(new InputStreamReader(sh.out, StandardCharsets.UTF_8))) {
                for (String line; (line = in.readLine()) != null; ) {
                    if (line.startsWith("pid ")) {
                        child = Integer.parseInt(line.substring(4));
                        if (lost) signal(-child, OsConstants.SIGKILL);
                        begun.offer(child);
                    } else if (line.startsWith("end ")) {
                        if (child == 0) begun.offer(0);
                        else ended(child, Integer.parseInt(line.substring(4)));
                        child = 0;
                    } else {
                        DexLog.warn("linux", "linux-run.sh: " + line);
                    }
                }
            } catch (IOException | NumberFormatException e) {
                DexLog.warn("linux", "the program's parent", e);
            }
            LinuxPty.waitFor(pid);
            LinuxHeadless.this.later(() -> {
                if (parent == this) parent = null;
            });
            begun.offer(0);
            if (child == 0) return;
            // Something ended it and left the program running, which is no
            // reason to end that too. Nobody tells when it does, so: a look.
            DexLog.warn("linux", "the program runs on without its parent");
            while (alive(child)) SystemClock.sleep(1000);
            ended(child, 128 + OsConstants.SIGKILL);
        }

        /** The program's proot has gone, and everything under it. */
        private void ended(int child, int code) {
            long at = System.currentTimeMillis();
            File verdict = verdict();
            Integer said = null;
            try {
                said = Integer.parseInt(Linux.readFile(verdict).trim());
            } catch (NumberFormatException neverGotThere) {
            }
            long lingered = said == null ? 0 : at - verdict.lastModified();
            DexLog.step("linux", "the program ended (" + code + ", its script "
                    + (said == null ? "cut off" : said) + ")");
            Integer script = said;
            LinuxHeadless.this.later(() -> {
                // What the keeper starts in its place is there before this
                // one is forgotten: no moment in between with nothing up.
                keeper.ended(child, code, script, lingered);
                // It did what it was for: the next start of the service
                // must not run it again.
                if (keeper.state() == LinuxKeeper.DONE) setWanted(ctx, false);
                gone(child);
            });
        }

        /** Nothing more to start. It goes when what it runs has ended. */
        void close() {
            try {
                sh.in.close();
            } catch (IOException ignored) {
                // it has gone already
            }
        }
    }

    /** What the program's script ended with, once it has (linux-run.sh start). */
    private File verdict() {
        return new File(Linux.root(ctx), "tmp/.oadx-start");
    }

    private static boolean alive(int pid) {
        try {
            Os.kill(pid, 0);
            return true;
        } catch (ErrnoException e) {
            return false;
        }
    }

    private final class ProgramRunner implements LinuxKeeper.Runner {
        private ScheduledFuture<?> next;

        @Override
        public int start() throws IOException {
            try {
                return run();
            } catch (IOException | RuntimeException e) {
                // Tried again like any other failure, but nothing of the
                // program's own says why: its log has no line of this.
                DexLog.warn("linux", "the program did not start", e);
                throw e instanceof IOException ? (IOException) e : new IOException(e);
            }
        }

        private int run() throws IOException {
            if (!program(ctx).exists()) {
                // Deleted in the guest while it was to be kept running.
                LinuxHeadless.this.later(LinuxHeadless.this::stopProgram);
                throw new IOException("nothing to run");
            }
            ready();
            verdict().delete();
            File log = programLog(ctx);
            File dir = log.getParentFile();
            if (dir != null && !dir.isDirectory()) dir.mkdirs();
            trim(log, 0);
            runAt = begin(log);
            int pid;
            try {
                renew();
                pid = parent.run();
            } catch (LinkageError e) {
                throw new IOException(e.getMessage(), e);
            }
            synchronized (LinuxHeadless.this) {
                proots.put(pid, null);
            }
            DexLog.step("linux", "started the program (" + pid + ") in " + LinuxCores.where(String.valueOf(pid)));
            long fast = LinuxCores.fast();
            if (fast != 0) mind(new LinuxFastCores(pid, fast, new File("/proc"), LinuxPty::place), LinuxFastCores.LOOK_MS);
            return pid;
        }

        /**
         * The log's line for a run ({@link #START_MARK}), and with it the file,
         * which the script then appends to. Never through a link: the guest
         * decides what is at that path.
         *
         * @return where the line ends, and with it what this run prints begins
         */
        private long begin(File log) throws IOException {
            byte[] line = ("--- " + new java.text.SimpleDateFormat("yyyy-MM-dd HH:mm:ss", java.util.Locale.ROOT)
                    .format(new java.util.Date()) + " ---\n").getBytes(StandardCharsets.UTF_8);
            FileDescriptor out = null;
            try {
                out = Os.open(log.getPath(), OsConstants.O_WRONLY | OsConstants.O_CREAT
                        | OsConstants.O_APPEND | OsConstants.O_NOFOLLOW, 0644);
                Os.write(out, line, 0, line.length);
                return Os.lseek(out, 0, OsConstants.SEEK_CUR);
            } catch (ErrnoException e) {
                throw new IOException("cannot write the log: " + e.getMessage(), e);
            } finally {
                try {
                    if (out != null) Os.close(out);
                } catch (ErrnoException ignored) {
                }
            }
        }

        @Override
        public void stop(int pid) {
            LinuxHeadless.this.later(() -> end(java.util.Collections.singleton(pid)));
        }

        @Override
        public void later(long ms, Runnable again) {
            if (next != null) next.cancel(false);
            next = again == null ? null : io.schedule(again, ms, TimeUnit.MILLISECONDS);
        }

        @Override
        public long now() {
            return SystemClock.elapsedRealtime();
        }

        @Override
        public void changed() {
            LinuxHeadless.this.changed();
        }
    }

    /** For as long as the program runs: is it held up by PRoot, and better off on the fast cores? On {@link #io}. */
    private void mind(LinuxFastCores cores, long ms) {
        io.schedule(() -> {
            try {
                long next = cores.look(SystemClock.elapsedRealtime(), census::ours);
                if (next > 0) mind(cores, next);
            } catch (RuntimeException e) {
                DexLog.warn("linux", "the fast cores", e); // it runs on, wherever Android puts it
            }
        }, ms, TimeUnit.MILLISECONDS);
    }

    private static final long LOG_MAX = 5L << 20;
    private static final int LOG_KEPT = 1 << 20;
    /** What stays of a run's beginning: a server says there which port it is at. */
    private static final int HEAD_KEPT = 8 << 10;

    /**
     * A server that logs every request fills a phone in time: past 5 MB the
     * last 1 MB is put aside as start.log.1 and the log begins again, with the
     * line of the run that goes on and the first it printed.
     *
     * @param from where that run begins ({@link Now#log}), 0 without one
     * @return where it begins now
     */
    static long trim(File log, long from) {
        if (log.length() <= LOG_MAX) return from;
        try (RandomAccessFile f = new RandomAccessFile(log, "rw")) {
            byte[] end = new byte[LOG_KEPT];
            f.seek(f.length() - end.length);
            f.readFully(end);
            try (FileOutputStream out = new FileOutputStream(log.getPath() + ".1")) {
                out.write(end);
            }
            byte[] head = head(f, from);
            f.setLength(0); // the program appends, so it goes on from here
            f.seek(0);
            f.write(head);
            return head.length == 0 ? 0 : START_LINE;
        } catch (IOException e) {
            DexLog.warn("linux", "the program's log could not be cut", e);
            return from;
        }
    }

    /** The line of the run that begins here and the first it printed, up to the end of a line; empty when it is not there. */
    private static byte[] head(RandomAccessFile f, long from) throws IOException {
        long at = from - START_LINE;
        if (at < 0 || from > f.length()) return new byte[0];
        byte[] b = new byte[(int) Math.min(START_LINE + HEAD_KEPT, f.length() - at)];
        f.seek(at);
        f.readFully(b);
        // Whoever uses the guest may have written the file anew.
        String line = new String(b, 0, START_LINE - 1, StandardCharsets.UTF_8);
        if (b[START_LINE - 1] != '\n' || !START_MARK.matcher(line).matches()) return new byte[0];
        int n = b.length;
        while (b[n - 1] != '\n') n--;
        byte[] cut = "…\n".getBytes(StandardCharsets.UTF_8);
        byte[] out = Arrays.copyOf(b, n + cut.length);
        System.arraycopy(cut, 0, out, n, cut.length);
        return out;
    }

    // ── ending ──

    /** How long a program has to end by itself once it has been asked to. */
    private static final long GRACE_MS = 5000;

    /**
     * End these proots and everything under them, on {@link #io}: each process
     * is asked (SIGTERM, and a shell with a prompt SIGHUP, since it ignores the
     * other), and what is left after {@link #GRACE_MS} is ended by the proot.
     */
    private void end(Set<Integer> which) {
        boolean asked = false;
        List<LinuxAppRunner.Proc> all = census.ours();
        if (all != null) {
            Set<Integer> shells = new HashSet<>();
            synchronized (this) {
                for (int p : which) if (proots.get(p) != null) shells.addAll(shellOf(all, p));
            }
            for (LinuxAppRunner.Proc p : all) {
                if (!which.contains(p.tracer)) continue;
                signal(p.pid, OsConstants.SIGTERM);
                if (shells.contains(p.pid)) signal(p.pid, OsConstants.SIGHUP);
                asked = true;
            }
        }
        long wait = asked ? GRACE_MS : 0;
        for (int p : which) {
            // The second one is for a process forked in the instant of the first.
            io.schedule(() -> signalLive(p, p, OsConstants.SIGQUIT), wait, TimeUnit.MILLISECONDS);
            io.schedule(() -> signalLive(p, p, OsConstants.SIGQUIT), wait + 300, TimeUnit.MILLISECONDS);
            io.schedule(() -> signalLive(p, -p, OsConstants.SIGKILL), wait + 1500, TimeUnit.MILLISECONDS);
        }
    }

    /** To a proot that is still ours: its pid is somebody else's once it has gone. */
    private void signalLive(int proot, int to, int sig) {
        boolean live;
        synchronized (this) {
            live = proots.containsKey(proot);
        }
        if (live) signal(to, sig);
    }

    private static void signal(int pid, int sig) {
        try {
            Os.kill(pid, sig);
        } catch (ErrnoException ignored) {
            // gone already
        }
    }

    /**
     * Everything of the guest, ended; back when it is. Never on {@link #io} or
     * the main thread. What the user keeps running is not wanted after it:
     * whoever calls this for a reason of their own says so by starting it again.
     */
    void shutDown() {
        setWanted(ctx, false);
        CountDownLatch asked = new CountDownLatch(1);
        later(() -> {
            keeper.stop();
            release();
            Set<Integer> terminals = new HashSet<>();
            List<Session> open;
            synchronized (this) {
                for (Map.Entry<Integer, Session> e : proots.entrySet()) {
                    if (e.getValue() != null) terminals.add(e.getKey());
                }
                open = new ArrayList<>(sessions);
            }
            for (Session s : open) shut(s);
            if (!terminals.isEmpty()) end(terminals);
            asked.countDown();
        });
        try {
            asked.await(10, TimeUnit.SECONDS);
            long until = SystemClock.uptimeMillis() + GRACE_MS + 3000;
            while (on() && SystemClock.uptimeMillis() < until) Thread.sleep(50);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
        if (on()) DexLog.warn("linux", "something of the guest did not end");
    }

    // ── staying awake ──

    private static final long LOOK_AGAIN_S = 30;
    /**
     * And the log of a running program. All it takes is the length of a file, and
     * one that writes the same error over and over has filled a phone in minutes.
     */
    private static final long LOG_LOOK_S = 5;

    private PowerManager.WakeLock wake;
    private WifiManager.WifiLock wifi;
    private ScheduledFuture<?> look;

    /**
     * With the screen off the phone sleeps within seconds, and a server on it
     * answers when the phone next happens to wake. So the processor stays on
     * for the program, and for whatever a closed or covered terminal still has
     * running; for a shell that waits at its prompt it does not. On {@link #io}.
     */
    private void awake() {
        boolean program = keeper.awake();
        boolean work = !program && window == null && working();
        boolean want = (program || work) && keepAwake(ctx);
        try {
            if (want && wake == null) {
                PowerManager pm = ctx.getSystemService(PowerManager.class);
                if (pm != null) {
                    wake = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "OpenDeX:linux-guest");
                    wake.setReferenceCounted(false);
                }
            }
            if (wake != null && want != wake.isHeld()) {
                if (want) wake.acquire();
                else wake.release();
                DexLog.step("linux", want ? "holding the CPU awake for " + (program ? "the program" : "a terminal")
                        : "letting the CPU sleep");
            }
            // From Android 14 on, the lock that keeps Wi-Fi quick is one that
            // only holds with the screen on: see RemoteHost.updateLocks.
            if (want && wifi == null && Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                WifiManager wm = ctx.getSystemService(WifiManager.class);
                if (wm != null) {
                    @SuppressWarnings("deprecation")
                    int mode = WifiManager.WIFI_MODE_FULL_HIGH_PERF;
                    wifi = wm.createWifiLock(mode, "OpenDeX:linux-guest");
                    wifi.setReferenceCounted(false);
                }
            }
            if (wifi != null && want != wifi.isHeld()) {
                if (want) wifi.acquire();
                else wifi.release();
            }
        } catch (RuntimeException e) {
            DexLog.warn("linux", "wake lock", e);
        }
        // Held for a terminal's work: over when the work is, which nobody tells.
        // And the log of a program must not fill the phone: looked at here, and
        // not only when the time is over, since that begins anew with everything
        // that changes.
        if (look != null) look.cancel(false);
        look = program ? io.schedule(this::awake, LOG_LOOK_S, TimeUnit.SECONDS)
                : work && want ? io.schedule(this::awake, LOOK_AGAIN_S, TimeUnit.SECONDS) : null;
        long at = program ? trim(programLog(ctx), runAt) : runAt;
        if (at != runAt) {
            runAt = at;
            changed(); // whoever shows the program looks there for its port
        }
    }

    /** A terminal runs something other than its shell, or cannot be asked. */
    private boolean working() {
        Map<Integer, Session> up;
        synchronized (this) {
            up = new HashMap<>(proots);
        }
        up.values().removeIf(java.util.Objects::isNull);
        if (up.isEmpty()) return false;
        List<LinuxAppRunner.Proc> all = census.ours();
        if (all == null) return true;
        for (int proot : up.keySet()) {
            Set<Integer> own = shellOf(all, proot);
            for (LinuxAppRunner.Proc p : all) {
                if (p.tracer == proot && !own.contains(p.pid)) return true;
            }
        }
        return false;
    }

    /** The switch for it was changed, by whichever process. */
    void awakeChanged() {
        later(this::awake);
    }

    // ── small helpers ──

    /** Whole or not at all: another process may be reading it. */
    private static boolean write(File f, String text) {
        File tmp = new File(f.getPath() + ".tmp");
        try (FileOutputStream out = new FileOutputStream(tmp)) {
            out.write(text.getBytes(StandardCharsets.UTF_8));
        } catch (IOException e) {
            DexLog.warn("linux", "cannot write " + f, e);
            tmp.delete();
            return false;
        }
        try {
            Files.move(tmp.toPath(), f.toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
            return true;
        } catch (IOException e) {
            DexLog.warn("linux", "cannot write " + f, e);
            tmp.delete();
            return false;
        }
    }
}
