package com.ccrstech.openandroiddex.launcher;

import java.io.IOException;

/**
 * Keeps one program running: what makes a Linux without a desktop good for a
 * server. The user presses Start once, and from then on the program is up
 * until they press Stop: one that ends with an error, or that Android ends to
 * get its memory back, is started again.
 *
 * <p>Ending with no error is taken at its word. A script that did its work and
 * exited 0 is finished, and running it over and over would not be keeping it
 * running. The one exception is a program that puts itself in the background:
 * the script that started it ends at once with 0, and it is the program that
 * lives on under the same proot, so when that ends too, it has died.
 *
 * <p>A program that ends as soon as it starts is not started in a tight loop:
 * each try waits twice as long as the last, up to a minute, and a run of a
 * minute wipes the slate clean.
 *
 * <p>No Android classes: how a program is started and stopped, and what time
 * it is, are handed in, so all of this is tested without a phone.
 */
final class LinuxKeeper {

    /** Not asked for. */
    static final int OFF = 0;
    static final int RUNNING = 1;
    /** It ended with an error, and is started again at {@link #nextAt}. */
    static final int WAITING = 2;
    /** It ended by itself, with no error. */
    static final int DONE = 3;

    interface Runner {
        /** Start the program. Its pid; {@link #ended} is told when that pid has gone. */
        int start() throws IOException;

        /** Ask it to end. {@link #ended} follows when it has. */
        void stop(int pid);

        /** Run {@code again} in {@code ms}, in place of whatever was to run before. */
        void later(long ms, Runnable again);

        /** Milliseconds on a clock that only goes forward. */
        long now();

        /** Something the screen shows has changed. */
        void changed();
    }

    /** A run this long was a run: what follows it is a first failure again. */
    static final long STEADY_MS = 60_000;
    private static final long LONGEST_WAIT_MS = 60_000;
    /**
     * A script that ended with 0 and left something running for longer than
     * this had put it there: the something is the program.
     */
    static final long HANDOVER_MS = 2_000;
    /** Failures in a row after which the phone may sleep between two tries. */
    static final int PATIENCE = 6;

    private final Runner runner;
    // Written under this object's lock, and read without it: a start takes its
    // time (Runner.start waits for the program's pid), and the app's main
    // thread, which asks how things are, must not wait along.
    private volatile int state = OFF;
    private volatile int pid;
    /** A start is under way, and there is no pid yet. */
    private volatile boolean starting;
    private boolean wanted;
    private boolean stopping;
    /** Start was pressed while the last run was still on its way out. */
    private boolean again;
    private volatile long startedAt;
    private volatile long nextAt;
    private volatile int exit;
    private volatile int failures;
    private volatile int restarts;

    LinuxKeeper(Runner runner) {
        this.runner = runner;
    }

    /** Start, as the user means it: now, and from now on. */
    synchronized void start() {
        wanted = true;
        failures = 0;
        restarts = 0;
        if (stopping) {
            again = true;
            return;
        }
        if (state != RUNNING) spawn();
    }

    /** Stop, and leave it stopped. */
    synchronized void stop() {
        wanted = false;
        again = false;
        state = OFF;
        runner.later(0, null);
        if (pid > 0 && !stopping) {
            stopping = true;
            runner.stop(pid);
        }
        runner.changed();
    }

    /** Stop and start: a new command, or a program that no longer answers. */
    synchronized void restart() {
        if (pid <= 0) {
            start();
            return;
        }
        wanted = true;
        failures = 0;
        restarts = 0;
        again = true;
        if (!stopping) {
            stopping = true;
            runner.stop(pid);
        }
    }

    /**
     * The program's proot has gone, and everything under it.
     *
     * @param code       how the proot ended
     * @param script     what the script itself ended with, or null when it
     *                   never got to its end
     * @param lingeredMs how long the proot outlived the script
     */
    synchronized void ended(int gone, int code, Integer script, long lingeredMs) {
        if (gone != pid) return;
        stopping = false;
        if (again) {
            again = false;
            spawn();
            return;
        }
        pid = 0;
        if (!wanted) {
            state = OFF;
            runner.changed();
            return;
        }
        if (script != null && script == 0 && lingeredMs < HANDOVER_MS) {
            exit = 0;
            state = DONE;
            runner.changed();
            return;
        }
        failed(script != null && script != 0 ? script : code);
        runner.changed();
    }

    private void spawn() {
        starting = true; // before the last run's pid goes: see on()
        pid = 0;
        nextAt = 0;
        startedAt = runner.now();
        try {
            pid = runner.start();
            state = RUNNING;
        } catch (IOException e) {
            failed(-1);
        }
        starting = false;
        runner.changed();
    }

    private void failed(int code) {
        exit = code;
        long ran = runner.now() - startedAt;
        if (ran >= STEADY_MS) failures = 0;
        long wait = Math.min(LONGEST_WAIT_MS, 1000L << Math.min(failures, 6));
        failures++;
        state = WAITING;
        nextAt = runner.now() + wait;
        runner.later(wait, this::due);
    }

    private synchronized void due() {
        if (state != WAITING) return;
        restarts++;
        spawn();
    }

    // What follows never waits for a start, so any thread may ask.

    int state() {
        return state;
    }

    int pid() {
        return pid;
    }

    /** What it last ended with; -1 when it could not be started at all. */
    int exit() {
        return exit;
    }

    /** Times it has been started again by itself since Start. */
    int restarts() {
        return restarts;
    }

    /** Milliseconds until the next try, while {@link #WAITING}. */
    long waitMs() {
        return Math.max(0, nextAt - runner.now());
    }

    /** Milliseconds the running program has been up. */
    long upMs() {
        return state == RUNNING ? runner.now() - startedAt : 0;
    }

    /**
     * Running, on its way out, being started, or about to be started again.
     * In this order: from one run to the next there is always one of the three
     * to be seen, when they are looked at as {@link #spawn} goes through them.
     */
    boolean on() {
        return pid > 0 || starting || state == RUNNING || state == WAITING;
    }

    /**
     * Whether the phone should stay awake for it. Not for a program that fails
     * every time: that one is tried again when the phone is awake anyway.
     */
    boolean awake() {
        return state == RUNNING || state == WAITING && failures <= PATIENCE;
    }
}
