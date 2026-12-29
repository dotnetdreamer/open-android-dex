package com.ccrstech.openandroiddex.launcher.phonelink;

import android.os.SystemClock;

import com.ccrstech.openandroiddex.launcher.PhoneLinkHost;

import java.io.Closeable;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayDeque;
import java.util.function.BooleanSupplier;

/**
 * Between our program in Linux and the helper on the phone: sees to it that there
 * is a helper, gives every program in Linux a connection of its own to it, and has
 * a word for each reason why there is none.
 *
 * <p>The helper comes and goes. It lives as long as adb does on the phone, and
 * that ends with a restart, with the developer options, and on some phones a few
 * seconds after the cable is pulled. A computer on the cable starts it again, and
 * from Android 11 on the phone can do it alone over its own Wireless debugging
 * ({@link Phone#start}).
 *
 * <p>One thread does all of it, and only while a program in Linux waits for a
 * connection: nothing is looked at for nobody. It waits longer after each failure,
 * and is woken ({@link #wake}) by whatever could change the answer: Wi-Fi, the
 * phone's debugging switches, a new helper's key, a person who says "Try again".
 * Its waits stand still while the phone sleeps, so somebody who is woken by
 * Android's clock has it look at the time now and then ({@link #nudge}).
 */
final class LinkKeeper implements Closeable {

    /** The words for how things stand; the program in Linux and the computer show a line for each. */
    static final String STARTING = "starting";
    static final String READY = "ready";
    static final String PC = "pc";
    static final String WIFI = "wifi";
    static final String ASK = "ask";
    static final String DEV_OFF = "devoff";
    static final String OFF = "off";
    static final String FAILED = "failed";

    /** The phone, as far as this class goes; the tests have one of their own. */
    interface Phone {
        /** The texts are switched on. */
        boolean on();

        /** A connection to the helper that carries the texts from here on, or null when none answers. Throws what it said when it says no. */
        Wire connect() throws IOException;

        /**
         * What stands in the way of the phone starting its helper by itself, in one
         * of the words above; "" when nothing does. {@code asked}: a person wants it
         * tried, so a question that Android puts to that person is none.
         */
        String hindrance(boolean asked);

        /** Has the phone start it, and waits: "" once it answers, else one of the words above. {@code asked} as before. */
        String start(boolean asked);

        /** For how long still no start is worth it, in ms: the Wi-Fi it needs has only just come. */
        long settling();

        /** A clock that goes on while the phone sleeps, in ms. */
        default long now() {
            return SystemClock.elapsedRealtime();
        }

        /** How things stand now, for whoever else wants to know. */
        void stands(String state, String why);
    }

    /** One connection to the helper. */
    interface Wire extends Closeable {
        InputStream in();

        OutputStream out();
    }

    /** What a program in Linux has not been told yet: a connection that is its own now, or how things stand. */
    static final class News {
        final String state;
        final String why;
        /** Not null with {@link #READY} only. */
        final Wire wire;
        private final long number;

        News(String state, String why, Wire wire, long number) {
            this.state = state;
            this.why = why;
            this.wire = wire;
            this.number = number;
        }
    }

    /** The first start may meet an adb that is just coming up again: once more, before anything is said about it. */
    private static final int QUIET_FAILURES = 2;
    /** A connection that broke sooner than this never did any good. */
    private static final long SHORT_MS = 2_000;
    /** Android's question is on the screen: the answer is looked for this often, for so long. */
    private static final long ANSWER_LOOK_MS = 15_000;
    private static final long ANSWER_FOR_MS = 10 * 60_000;

    private final Phone phone;
    /** The waits after a start that failed, or a "no", in ms; the last one from then on. */
    private final long[] waits;
    /** With something in the way that only a person or the network can change: looked at again after this. */
    private final long look;

    private final ArrayDeque<Wire> wires = new ArrayDeque<>();
    private int waiting;
    private String state = "";
    private String why;
    private long number;
    /** Starts in a row that failed, and when the last one did. */
    private int fails;
    private long failedAt;
    /** No start by itself before this time. */
    private long notBefore;
    /** Connections in a row that broke at once, and whether that has been waited for. */
    private int shortOnes;
    private boolean rested;
    private boolean asked;
    private long questionSince;
    private boolean woken;
    private boolean starting;
    private boolean closed;
    private Thread thread;

    LinkKeeper(Phone phone) {
        // Each start has Wireless debugging on for a moment. One that has failed all day fails the
        // next time too, unless something has changed, and then it is woken.
        this(phone, new long[]{3_000, 30_000, 60_000, 2 * 60_000, 5 * 60_000, 10 * 60_000,
                60 * 60_000, 3 * 60 * 60_000, 6 * 60 * 60_000}, 10 * 60_000);
    }

    LinkKeeper(Phone phone, long[] waits, long look) {
        this.phone = phone;
        this.waits = waits;
        this.look = look;
    }

    void open() {
        thread = new Thread(this::run, "phone-link-keeper");
        thread.setDaemon(true);
        thread.start();
    }

    @Override
    public void close() {
        synchronized (this) {
            closed = true;
            while (!wires.isEmpty()) close(wires.poll());
            notifyAll();
        }
        if (thread != null) thread.interrupt();
    }

    // ── for the programs in Linux ──

    /**
     * Waits for something to tell: a connection, or a state that is newer than
     * {@code heard} (null at first). null when there is nobody left to tell:
     * {@code gone}, or this keeper is closed.
     */
    synchronized News news(News heard, BooleanSupplier gone) {
        waiting++;
        notifyAll();
        try {
            while (!closed && !gone.getAsBoolean()) {
                if (!wires.isEmpty()) return new News(READY, null, wires.poll(), number);
                if (!state.isEmpty() && !READY.equals(state) && (heard == null || heard.number < number)) {
                    return new News(state, why, null, number);
                }
                wait();
            }
            return null;
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            return null;
        } finally {
            waiting--;
            // Made for somebody who has left meanwhile: the helper keeps no more than a few open.
            while (wires.size() > waiting) close(wires.poll());
        }
    }

    /** A connection has broken, after this long. */
    synchronized void lost(long lastedMs) {
        shortOnes = lastedMs < SHORT_MS ? shortOnes + 1 : 0;
        // The helper has most likely gone: news, whatever was waited for until now.
        if (shortOnes == 0) woken = true;
    }

    /** Somebody who waits for news may be gone, or the time for another look has come while the phone slept. */
    synchronized void nudge() {
        notifyAll();
    }

    // ── what could change the answer ──

    /**
     * Something about the phone has changed: tried again now. Not while a start is
     * under way, which switches half of what is watched itself.
     */
    synchronized void wake() {
        if (starting) return;
        fails = 0;
        notBefore = 0;
        woken = true;
        notifyAll();
    }

    /**
     * Wi-Fi has come. That is worth another look at once. But where it comes and goes
     * all the time, as at the edge of its reach, every start would fail with it and
     * have Wireless debugging on for nothing, so after some of them there are pauses.
     */
    synchronized void wifi() {
        if (starting) return;
        if (fails < QUIET_FAILURES) {
            wake();
            return;
        }
        notBefore = failedAt + look;
        woken = true;
        notifyAll();
    }

    /** A person said "Try again": also where the phone would have to ask that person something. */
    synchronized void retry() {
        asked = true;
        wake();
    }

    synchronized boolean starting() {
        return starting;
    }

    // ── the one thread ──

    private void run() {
        try {
            for (long next = phone.now(); rest(next); ) next = phone.now() + step();
        } catch (InterruptedException closing) {
            // close()
        }
    }

    /** Until somebody waits for a connection and it is time for another look, or something has changed. False once closed. */
    private synchronized boolean rest(long until) throws InterruptedException {
        while (!closed) {
            long left = until - phone.now();
            if (waiting <= wires.size()) {
                wait();
            } else if (!woken && left > 0) {
                wait(left);
            } else {
                woken = false;
                return true;
            }
        }
        return false;
    }

    /** One look at the phone, and what can be done about it. How long to wait before the next one, in ms. */
    private long step() {
        if (!phone.on()) {
            stands(OFF, null);
            return look;
        }
        synchronized (this) {
            // One may break as its helper ends. A helper that lets go every time is not asked without a pause.
            if (shortOnes >= 2 && !rested) {
                rested = true;
                stands(FAILED, "the connection to the phone does not last");
                return waits[Math.min(shortOnes - 2, waits.length - 1)];
            }
            rested = false;
        }
        boolean byHand;
        synchronized (this) {
            byHand = asked;
            asked = false;
        }
        try {
            if (connected()) return 0;
            String hindrance = phone.hindrance(byHand);
            if (!hindrance.isEmpty()) return inTheWay(hindrance);
            long rest = byHand ? 0 : Math.max(phone.settling(), untilAllowed());
            if (rest > 0) {
                stands(quiet() ? STARTING : PC, null);
                return rest;
            }
            synchronized (this) {
                starting = true;
                // After two failures the program shows what to do instead, and it is tried on without a word.
                if (fails < QUIET_FAILURES) stands(STARTING, null);
            }
            String said;
            try {
                said = phone.start(byHand);
            } finally {
                synchronized (this) {
                    starting = false;
                }
            }
            if (said.isEmpty() && connected()) return 0;
            if (!said.isEmpty() && !FAILED.equals(said)) return inTheWay(said);
        } catch (IOException no) {
            // A helper is there, and cannot do it: it says why, and that is told as it is.
            stands(FAILED, no.getMessage());
            return Math.min(failed(), look);
        }
        long pause = failed();
        synchronized (this) {
            if (fails >= QUIET_FAILURES) stands(PC, null);
        }
        return pause;
    }

    /** Told as it is; how long until the next look, in ms. */
    private long inTheWay(String what) {
        boolean news = stands(what, null);
        if (!ASK.equals(what)) return look;
        if (news) questionSince = phone.now();
        return phone.now() - questionSince < ANSWER_FOR_MS ? Math.min(ANSWER_LOOK_MS, look) : look;
    }

    private synchronized long failed() {
        failedAt = phone.now();
        return waits[Math.min(fails++, waits.length - 1)];
    }

    private synchronized long untilAllowed() {
        return notBefore - phone.now();
    }

    /** So far nobody has been told of a failure. */
    private synchronized boolean quiet() {
        return fails < QUIET_FAILURES;
    }

    /** One connection more for those who wait. */
    private boolean connected() throws IOException {
        Wire w = phone.connect();
        if (w == null) return false;
        synchronized (this) {
            fails = 0;
            if (closed) {
                close(w);
                return true;
            }
            stands(READY, null);
            wires.add(w);
            notifyAll();
        }
        return true;
    }

    /** False when that is no news. */
    private boolean stands(String now, String because) {
        synchronized (this) {
            if (closed || now.equals(state) && String.valueOf(because).equals(String.valueOf(why))) return false;
            state = now;
            why = because;
            number++;
            notifyAll();
        }
        phone.stands(now, because);
        PhoneLinkHost.step("the phone's texts: " + now + (because == null ? "" : " (" + because + ")"));
        return true;
    }

    private static void close(Closeable c) {
        try {
            c.close();
        } catch (IOException ignored) {
            // it is gone all the same
        }
    }
}
