package com.ccrstech.openandroiddex.launcher;

import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.function.Supplier;

/**
 * A busy server and its PRoot, side by side on the phone's fast cores
 * (doc/linux-without-a-desktop.md, "The fast cores").
 *
 * <p>PRoot stops a program at every system call with a file's path in it, so of
 * the two one always waits for the other. Each looks half idle to Android, which
 * keeps what is half idle on the small cores: one look at a file took 316 µs like
 * that on a DOOGEE N55, and 115 µs with both of them on its two fast cores. A
 * site made with Express answers twice as many requests a second for it.
 *
 * <p>The program loses nothing by it. Two threads are placed, no more: PRoot,
 * which has only one, and the one that does most of the program's work. A
 * thread is on one core at a time anyway, and all the others keep every core.
 * Where several share the work nothing is placed: that gained them nothing.
 *
 * <p>One thing would be wrong: what a placed thread starts is born on the same
 * few cores, and a program that counts its cores then, to start as many workers,
 * would count two where the phone has eight. So nothing is placed until the
 * program has started nothing for {@link #SETTLED_MS}. When it does so all the
 * same, that ends it, whatever was born meanwhile gets all cores back, and the
 * next time takes twice as long: a server that starts others all day is left
 * as it is.
 */
final class LinuxFastCores {

    /** How often the program is looked at: with something to do, and at rest, when that is one small file to read. */
    static final long LOOK_MS = 2000, REST_MS = 5000;
    /** By then a program has counted the cores and started what it starts. */
    private static final long SETTLED_MS = 30_000;
    private static final long SETTLED_MAX_MS = 3_600_000;
    /** PRoot's work in percent of a core: enough to place it, and too little to leave it there. */
    private static final int BUSY = 8, QUIET = 2;
    /** The busiest thread's part of the program's work in percent, likewise. */
    private static final int MOST = 60, LESS = 40;
    /** Of the times in /proc, on every Android. */
    private static final long TICK_MS = 10;
    /** Every core Android leaves the app: the kernel takes away what is not there. */
    private static final long ALL = -1L;

    /** {@link LinuxPty#place}, but for a test. */
    interface Placer {
        boolean place(int thread, long cores);
    }

    private final int proot;
    private final long fast;
    private final File proc;
    private final Placer placer;

    /** When it was last looked at, and how long PRoot had worked by then. */
    private long at;
    private long worked;
    /** How long each thread of the program had, or null: PRoot was not busy, and nobody asked. */
    private Map<Integer, Long> threads;
    /** The thread that is placed beside PRoot, 0 for none. */
    private int held;
    /** With none placed any more: how many looks are still for what the last one left on its cores. */
    private int heirs;
    /** How long it has to have started nothing before one is placed. */
    private long wait = SETTLED_MS;
    /** How long all those had worked that have ended in the program, or -1, and when that was seen to grow. */
    private long ended = -1;
    private long endedAt;
    private boolean told;

    /**
     * @param proot the program's
     * @param fast  the phone's fast cores, one bit for each ({@link LinuxCores#fast})
     */
    LinuxFastCores(int proot, long fast, File proc, Placer placer) {
        this.proot = proot;
        this.fast = fast;
        this.proc = proc;
        this.placer = placer;
    }

    /**
     * @param now     since the phone started, in ms
     * @param running every process of the app; only asked for while it matters
     * @return in how many ms to look again; 0 once PRoot has gone, and with it the program
     */
    long look(long now, Supplier<List<LinuxAppRunner.Proc>> running) {
        Task p = task(proot, proot);
        if (p == null) return 0;
        long busy = 100 * (p.worked - worked) / Math.max(1, now - at);
        at = now;
        worked = p.worked;
        if (held == 0 && heirs == 0 && busy < BUSY) {
            threads = null;
            return REST_MS;
        }
        boolean search = held != 0 || heirs > 0;
        if (held == 0 && heirs > 0) heirs--;

        Map<Integer, Long> before = threads;
        threads = new HashMap<>();
        long all = 0;
        long most = 0;
        int busiest = 0;
        long youngest = 0;
        long gone = 0;
        List<LinuxAppRunner.Proc> procs = running.get();
        if (procs != null) {
            for (LinuxAppRunner.Proc r : procs) {
                String[] ids = r.tracer == proot ? new File(proc, r.pid + "/task").list() : null;
                if (ids == null) continue;
                for (String id : ids) {
                    int tid = Integer.parseInt(id);
                    Task t = task(r.pid, tid);
                    if (t == null) continue;
                    threads.put(tid, t.worked);
                    if (tid == r.pid) {
                        youngest = Math.max(youngest, t.born);
                        gone += t.children;
                    }
                    Long then = before == null ? null : before.get(tid);
                    if (then == null) {
                        // Seen for the first time, and on these cores: born there.
                        if (search && LinuxCores.within(cores(tid), fast)) placer.place(tid, ALL);
                        continue;
                    }
                    all += t.worked - then;
                    if (t.worked - then > most) {
                        most = t.worked - then;
                        busiest = tid;
                    }
                }
            }
        }

        // One that came and went between two looks is known by its parent's word.
        if (ended >= 0 && gone != ended) endedAt = now;
        ended = gone;
        boolean settled = now - Math.max(youngest, endedAt) >= wait;
        if (held != 0) {
            if (!settled) wait = Math.min(2 * wait, SETTLED_MAX_MS);
            // Placed anew each time: when Android moves the app to another group
            // of cores, the kernel forgets what was asked for here.
            if (settled && busy >= QUIET && busiest == held && most * 100 >= all * LESS) hold(held);
            else free();
        } else if (settled && busy >= BUSY && busiest != 0 && most * 100 >= all * MOST
                // Or somebody in there has chosen its cores already.
                && cores(busiest) == cores(proot)) {
            hold(busiest);
        }
        return LOOK_MS;
    }

    private void hold(int thread) {
        held = thread;
        if (!placer.place(proot, fast) || !placer.place(thread, fast)) {
            free(); // the group Android has it in is without them
        } else if (!told) {
            told = true;
            DexLog.step("linux", "the program's busiest thread (" + thread + ") and its PRoot are on the "
                    + Long.bitCount(fast) + " fast cores while there is this much to do");
        }
    }

    private void free() {
        placer.place(proot, ALL);
        placer.place(held, ALL);
        held = 0;
        heirs = 2; // one may be born this moment, and have one of its own
    }

    /**
     * One thread, in ms: how long it has worked, how long the processes had that
     * its own started and that have ended, and when it was born, counted from the
     * phone's start.
     */
    private static final class Task {
        final long worked;
        final long children;
        final long born;

        Task(long worked, long children, long born) {
            this.worked = worked;
            this.children = children;
            this.born = born;
        }
    }

    /** @return null when there is no such thread any more */
    private Task task(int pid, int tid) {
        try {
            // Not by its length: a file of /proc says it is empty.
            String s = new String(Files.readAllBytes(new File(proc, pid + "/task/" + tid + "/stat").toPath()),
                    StandardCharsets.ISO_8859_1);
            // "PID (NAME) STATE PPID …": a name may have anything in it, brackets too.
            String[] f = s.substring(s.lastIndexOf(')') + 2).split(" ");
            return new Task((Long.parseLong(f[11]) + Long.parseLong(f[12])) * TICK_MS,
                    (Long.parseLong(f[13]) + Long.parseLong(f[14])) * TICK_MS, Long.parseLong(f[19]) * TICK_MS);
        } catch (IOException | RuntimeException e) {
            return null;
        }
    }

    private long cores(int tid) {
        return LinuxCores.mask(new File(proc, tid + "/status").getPath());
    }
}
