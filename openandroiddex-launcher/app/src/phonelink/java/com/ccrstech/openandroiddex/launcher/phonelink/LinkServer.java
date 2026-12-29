package com.ccrstech.openandroiddex.launcher.phonelink;

import com.ccrstech.openandroiddex.launcher.PhoneLinkHost;

import org.json.JSONException;
import org.json.JSONObject;

import java.io.Closeable;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.Locale;
import java.util.concurrent.CopyOnWriteArrayList;

/**
 * Where our program in Linux finds the phone: a socket in Linux's reach, and
 * behind it, for each program that calls, a connection of its own to the helper
 * ({@link LinkKeeper}).
 *
 * <p>Lines pass both ways as they are; nothing of them is read here but whether a
 * line is for this side ("retry"), and the number of a request that cannot go on.
 * What this side says itself is how things stand, as the first line and whenever
 * it changes. The program's connection stays through all of it, while the helper
 * behind it goes and comes.
 *
 * <p>Each program has two threads here, one for each way. One that reads slowly,
 * or no longer reads at all, holds up itself and nobody else.
 */
final class LinkServer implements Closeable {

    /** No line is longer than this; a longer one is nothing we know. */
    private static final int LINE_MAX = 4 << 20;
    /** As many as the helper has room for. */
    private static final int CALLERS_MAX = 4;

    /** Where programs call; the tests have one without Android's sockets. */
    interface Door extends Closeable {
        Caller accept() throws IOException;
    }

    /** One program's connection. */
    interface Caller extends Closeable {
        InputStream in() throws IOException;

        OutputStream out() throws IOException;

        /** The program is on the Linux desktop, not in the session for single windows. */
        boolean onDesktop();
    }

    private final Door door;
    private final LinkKeeper keeper;
    /** Somebody called, or hung up. */
    private final Runnable changed;
    private final CopyOnWriteArrayList<Visit> visits = new CopyOnWriteArrayList<>();
    /** The screen on which a person sees the desktop, "phone" or "computer"; "" when no window of this app shows it. */
    private volatile String screen = "";
    private volatile boolean closed;

    LinkServer(Door door, LinkKeeper keeper, Runnable changed) {
        this.door = door;
        this.keeper = keeper;
        this.changed = changed;
    }

    void open() {
        thread(this::accept, "phone-link-door");
    }

    private void accept() {
        boolean said = false;
        while (!closed) {
            Caller c;
            try {
                c = door.accept();
            } catch (IOException e) {
                if (closed) return;
                // Too many files open, or a caller that left in the doorway: the door itself stands.
                if (!said) PhoneLinkHost.warn("a call from Linux was lost: " + e.getMessage());
                said = true;
                try {
                    Thread.sleep(1000);
                } catch (InterruptedException never) {
                    return;
                }
                continue;
            }
            if (c == null) continue;
            if (closed || visits.size() >= CALLERS_MAX) {
                close(c);
                continue;
            }
            Visit v = new Visit(c);
            visits.add(v);
            // A program that has just started does not wait out what an earlier one was told.
            keeper.wake();
            thread(v::down, "phone-link-down");
            thread(v::up, "phone-link-up");
            changed.run();
        }
    }

    /** One of the programs that are connected is the desktop's. */
    boolean hasDesktop() {
        for (Visit v : visits) if (v.caller.onDesktop()) return true;
        return false;
    }

    /**
     * The desktop is seen on this screen now. Said in a line of its own and not in the
     * link's: "ready" once more would be a new greeting for the program.
     */
    void screen(String on) {
        if (on.equals(screen)) return;
        screen = on;
        // On threads of their own: a program that hangs must not hang whoever says so.
        for (Visit v : visits) thread(v::tellScreen, "phone-link-screen");
    }

    /** Asks the desktop's program to bring its window to the front. False when none is connected. */
    boolean show() {
        boolean told = false;
        for (Visit v : visits) {
            if (!v.caller.onDesktop()) continue;
            told = true;
            // On a thread of its own: a program that hangs must not hang whoever asks.
            thread(() -> v.say(line("show", "what", "messages")), "phone-link-show");
        }
        return told;
    }

    @Override
    public void close() {
        closed = true;
        close(door);
        keeper.close();
        for (Visit v : visits) v.end();
    }

    /** One program in Linux that is connected. */
    private final class Visit {
        final Caller caller;
        private final Object writing = new Object();
        /** Its connection to the helper, while there is one. */
        private volatile LinkKeeper.Wire wire;
        /** What the program knows of the screen; null until it has had its first line, which is the link's. */
        private String toldScreen;
        volatile boolean over;

        Visit(Caller caller) {
            this.caller = caller;
        }

        /** From the phone to Linux. */
        void down() {
            LinkKeeper.News last = null;
            while (!over) {
                LinkKeeper.News n = keeper.news(last, () -> over);
                if (n == null) break;
                last = n;
                if (n.wire == null) {
                    say(link(n.state, n.why));
                    firstLineSaid();
                    continue;
                }
                // The way up first: the program asks as soon as it hears "ready".
                wire = n.wire;
                long since = System.nanoTime();
                if (say(link(LinkKeeper.READY, null))) {
                    firstLineSaid();
                    pass(n.wire);
                }
                wire = null;
                close(n.wire);
                if (!over) keeper.lost((System.nanoTime() - since) / 1_000_000);
            }
            end();
        }

        private void firstLineSaid() {
            synchronized (writing) {
                if (toldScreen == null) toldScreen = "";
            }
            tellScreen();
        }

        /**
         * Looked at only when it is this line's turn: so two changes in a row come in
         * their order, and nothing is said twice. A program in a window of its own on
         * Android has that screen's measure from its X server.
         */
        private void tellScreen() {
            if (!caller.onDesktop()) return;
            synchronized (writing) {
                String now = screen;
                if (toldScreen == null || toldScreen.equals(now)) return;
                toldScreen = now;
                say(line("screen", "on", now.isEmpty() ? JSONObject.NULL : now));
            }
        }

        /** The helper's lines, whole ones only, for as long as it is there: so a line of ours never lands inside one of its. */
        private void pass(LinkKeeper.Wire from) {
            byte[] buf = new byte[1 << 14];
            int n = 0;
            while (!over) {
                int got;
                try {
                    got = from.in().read(buf, n, buf.length - n);
                } catch (IOException gone) {
                    return;
                }
                if (got < 0) return;
                int end = n + got;
                while (end > n && buf[end - 1] != '\n') end--;
                n += got;
                if (end > n - got) {
                    if (!write(buf, end)) return;
                    n -= end;
                    System.arraycopy(buf, end, buf, 0, n);
                    // A picture's room is not kept for the short lines that follow it.
                    if (buf.length > 1 << 16 && n < 1 << 14) buf = Arrays.copyOf(buf, 1 << 14);
                } else if (n == buf.length) {
                    if (n >= LINE_MAX) return;
                    buf = Arrays.copyOf(buf, n * 2);
                }
            }
        }

        /** From Linux to the phone. */
        void up() {
            byte[] buf = new byte[1 << 13];
            int n = 0;
            try {
                InputStream in = caller.in();
                for (int got; (got = in.read(buf, n, buf.length - n)) >= 0; ) {
                    int from = 0;
                    n += got;
                    for (int i = n - got; i < n; i++) {
                        if (buf[i] != '\n') continue;
                        send(buf, from, i + 1);
                        from = i + 1;
                    }
                    n -= from;
                    System.arraycopy(buf, from, buf, 0, n);
                    if (n == buf.length) {
                        if (n >= LINE_MAX) break;
                        buf = Arrays.copyOf(buf, n * 2);
                    }
                }
            } catch (IOException hungUp) {
                // the same as an end
            }
            end();
        }

        /** One line on to the helper, or an answer in its place when none is there. */
        private void send(byte[] buf, int from, int to) {
            JSONObject o = null;
            // Only what may be for this side is read here, and that is short.
            if (to - from < 200) {
                o = read(buf, from, to);
                if (o != null && "retry".equals(o.optString("t"))) {
                    keeper.retry();
                    return;
                }
            }
            LinkKeeper.Wire w = wire;
            if (w != null) {
                try {
                    w.out().write(buf, from, to - from);
                    w.out().flush();
                    return;
                } catch (IOException gone) {
                    // down() sees the same and waits for the next one.
                    close(w);
                }
            }
            if (o == null) o = read(buf, from, to);
            if (o == null || !o.has("id")) return;
            try {
                say(new JSONObject().put("t", "re").put("id", o.get("id")).put("ok", false).put("error", "nolink").toString());
            } catch (JSONException never) {
                // three words and a number that was read a moment ago
            }
        }

        private JSONObject read(byte[] buf, int from, int to) {
            try {
                return new JSONObject(new String(buf, from, to - from, StandardCharsets.UTF_8));
            } catch (JSONException notOurs) {
                return null;
            }
        }

        boolean say(String line) {
            byte[] b = (line + "\n").getBytes(StandardCharsets.UTF_8);
            return write(b, b.length);
        }

        private boolean write(byte[] b, int n) {
            synchronized (writing) {
                if (over) return false;
                try {
                    caller.out().write(b, 0, n);
                    caller.out().flush();
                    return true;
                } catch (IOException hungUp) {
                    end();
                    return false;
                }
            }
        }

        /** Hung up, by either side. */
        void end() {
            if (!visits.remove(this)) return;
            over = true;
            LinkServer.close(caller);
            LinkKeeper.Wire w = wire;
            if (w != null) LinkServer.close(w);
            keeper.nudge();
            changed.run();
        }

        private void close(Closeable c) {
            LinkServer.close(c);
        }
    }

    // ── small things ──

    /** How things stand, and the phone's language: while no helper answers, nobody else can tell it. */
    private static String link(String state, String why) {
        try {
            JSONObject o = new JSONObject().put("t", "link").put("state", state).put("lang", Locale.getDefault().getLanguage());
            if (why != null) o.put("why", why);
            return o.toString();
        } catch (JSONException never) {
            return "{}";
        }
    }

    private static String line(String t, String name, Object value) {
        try {
            return new JSONObject().put("t", t).put(name, value).toString();
        } catch (JSONException never) {
            return "{}";
        }
    }

    private static void thread(Runnable job, String name) {
        Thread t = new Thread(job, name);
        t.setDaemon(true);
        t.start();
    }

    private static void close(Closeable c) {
        try {
            c.close();
        } catch (IOException ignored) {
            // it is gone all the same
        }
    }
}
