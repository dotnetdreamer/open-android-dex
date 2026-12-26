package com.ccrstech.openandroiddex.wmd;

import android.net.LocalSocket;
import android.os.SystemClock;
import android.view.Display;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.Surface;

import com.ccrstech.openandroiddex.launcher.LinuxStreamEncoder;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.ArrayDeque;
import java.util.Arrays;
import java.util.List;

/**
 * One window on the computer: its connection, its picture's pace and price, the
 * computer's mouse and keyboard, and the drags in and out of it. What it shows
 * is one of two things: an app on a display of its own ({@link AppOwnDisplay}),
 * or the phone's own screen ({@link AppScreen}).
 *
 * <p>The window's socket is this session: what it shows is set up when the
 * window opens and put away when it closes.
 *
 * <p>A connection that goes without the window closing — the cable pulled, a
 * Wi-Fi link that dropped — is not the window's end. It waits {@link #AWAY_MS}
 * for the computer to come back, by another way to the phone or the same one,
 * and ask for it by its key ({@link #attach}): the same window, its picture
 * again from a key frame. Only if the computer does not does it end as it would
 * have.
 *
 * <p>The pace and its numbers are the desktop stream's (doc/apps-on-pc.md, "The
 * pace"; LinuxStream's before it): the newest frame goes into the encoder once
 * the encoder holds fewer than two and the link holds fewer than its round trip
 * in frames, never faster than the window asked for. The bitrate has a rule of
 * its own: a second in which a frame waited on the link for a fifth of it takes
 * 30 % off, if it is the link that is slow ({@link #EVEN}), and the next one in
 * a row drops it to under what the link carries. Late for another reason, it
 * goes down a step at a time too, but only to where a window starts. A second
 * the link kept up raises it by 25 %; after a late one it takes three, and once
 * the link was too slow, three for every step, up to well under what was too
 * much. On a cable it is another ({@link #CABLE_BITS_PER_PIXEL}) and stays where
 * it is.
 */
abstract class AppWindow {

    /** The sizes a window may ask for: what an encoder takes, and what a window can be. */
    static final int MIN_W = 160, MIN_H = 160, MAX_W = 4096, MAX_H = 4096;
    /** The encoder may be this many frames behind before the next goes in… */
    private static final int MAX_IN_FLIGHT = 2;
    /** …but never held longer than this, or a lost count would stall the picture. */
    private static final long PACE_MAX_MS = 100;
    /** Frames the link holds: its round trip in frames and the one on the wire, within these. */
    private static final int MIN_WINDOW = 2;
    private static final int MAX_WINDOW = 12;
    /**
     * A radio is away now and then: a Mac's for 80 to 100 ms about twice a
     * second, while AirDrop listens elsewhere. Frames held back meanwhile are
     * missing after it. Given to the link they come all at once when it is back,
     * and the newest is as young as ever. So a link holds this long of frames…
     */
    private static final long GONE_MS = 150;
    /**
     * …if it takes this many times what it is given: another would come behind
     * with them. The usual answer of many says so. That the link has become slow
     * is seen sooner, in {@link #SLOWED} of the {@link #LATEST}: what it is given
     * too much, the person waits for.
     */
    private static final int ROOMY = 3;
    private static final int LATEST = 4, SLOWED = 3;
    private static final int RTT_SAMPLES = 32;
    /** Only a computer that stopped acknowledging altogether is waited out, and logged. */
    private static final long ACK_GIVE_UP_MS = 3000;
    private static final double BEHIND_SLOW = 0.2;
    private static final double BEHIND_FINE = 0.02;
    /** How many frames later than the quickest answer the usual one comes. */
    private static final double LATE_SLOW = 2;
    private static final double LATE_FINE = 1;
    /**
     * What makes answers late: a slow link, or a busy computer or a jammed
     * radio, which hold them up now and then. Fewer bits cure the first. The
     * others' come a little sooner for half the bits, and no sooner for fewer
     * still: that only blurs the picture. A slow link takes every frame at about
     * one rate: the bytes on the way when the frame went, over the time it took.
     * The others hold some frames and let some fly: the rate a fifth of them
     * beat is this many times the rate a fifth fell short of, or more.
     */
    private static final double EVEN = 2.5;
    /** After late pictures, at least this many good seconds before the bitrate goes up again: a jam comes and goes. */
    private static final int GOOD_AFTER_LATE = 3;
    /** What was too much for the link is not tried again before this long: each try is a second of late pictures. */
    private static final long TOO_MUCH_MS = 30_000;
    /**
     * Of what a slow link carries, the next second gets this much: the frames it
     * still holds have to get through too, and an encoder takes a second or two
     * to come down.
     */
    private static final double BITRATE_DOWN = 0.7;
    private static final double BITRATE_UP = 1.25;
    private static final int MIN_BITRATE = 500_000;
    private static final int MAX_BITRATE = 80_000_000;
    /**
     * What each pixel of each frame may cost on a cable. A page being scrolled
     * is new in nearly every frame, and at the bitrate for a slower link it
     * smeared until it stood still. An encoder spends this only while the
     * picture moves, and takes no longer over it.
     */
    private static final double CABLE_BITS_PER_PIXEL = 0.4;
    /** …within these: the most is half of what the slowest cable tried carries, a Redmi 9A's 10 MB/s. */
    private static final int CABLE_MIN_BITRATE = 8_000_000;
    private static final int CABLE_MAX_BITRATE = 40_000_000;
    /** How often each window has a look at what it shows ({@link #watchTick}). */
    static final long WATCH_MS = 300;
    /**
     * How long after a drag starts the launcher's pixel takes a drop: it is
     * made touchable as the drag starts (PcDrags), and the window manager's
     * relayout lands a frame or two later.
     */
    private static final long CATCH_READY_MS = 150;
    /** A drag handed over that has dropped nothing by now went somewhere else. */
    private static final long HAND_OVER_MS = 3000;
    /**
     * How long after the launcher's corner is armed it takes a press: its
     * overlay drawn (the launcher waits for that), or the pixel made touchable,
     * and the window manager's input caught up. 150 ms missed on a Galaxy A13;
     * 600 ms did not.
     */
    private static final long DROP_IN_READY_MS = 400;
    /** A press on the armed corner that has started no drag by now never reached it. */
    private static final long DROP_IN_START_MS = 1000;
    /** A drag of the computer's files let go of that has not ended by now: as if nothing took it. */
    private static final long DROP_IN_END_MS = 3000;
    /** The moves a drag of the computer's files makes on its way from the pixel to where it is let go. */
    private static final int DROP_IN_STEPS = 8;
    private static final long DROP_IN_STEP_MS = 12;
    /**
     * It rests where it is let go, as a hand does, stirring this many times. A
     * web page is asked with each move whether it takes the files, and Chrome
     * hears its answer a moment later: let go of before that, they were opened
     * by Chrome itself, over the page (a DOOGEE N55, Android 16).
     */
    private static final int DROP_IN_STIRS = 6;
    private static final long DROP_IN_STIR_MS = 50;
    /**
     * How long a window whose connection went is kept for the computer to come
     * back to: a Samsung phone's adbd is back about 3 s after the cable goes,
     * Wi-Fi debugging a few seconds after that. Longer, and the phone may be in
     * its owner's hand: an app in a window is theirs again.
     */
    static final long AWAY_MS = 30_000;
    /** A computer that has said nothing for this long is as good as gone ({@link #silent}). */
    private static final long SILENT_MS = 10_000;
    /** A mouse's message, its header too. */
    private static final int POINTER_BYTES = 14;
    /**
     * With a button held no more than this many moves in a row are left out
     * ({@link #overtaken}): what is drawn with it stays round.
     */
    private static final int MOVES_LEFT_OUT = 3;

    final AppServer server;
    /** The computer's connection now; another replaces it when the computer comes back another way. */
    private volatile LocalSocket sock;
    volatile Wire wire;
    final JSONObject open;
    final int serial;
    /** What the computer calls this window, to come back to it on a new connection; empty, it cannot. */
    final String key;
    volatile boolean closing;
    /** The connection went without the window closing: it waits for the computer to come back. */
    volatile boolean away;
    /** It ended while away: its app opened on the phone, or the computer did not come back in time. */
    volatile boolean endedAway;

    volatile AppVideo video;
    /** The phone's display the window shows, and its input goes to; -1 until there is one. */
    volatile int displayId = -1;
    volatile AppInput input;
    /** The connection its computer was told on that this phone takes no input from it. */
    private volatile Wire toldBarred;
    /** The picture's size before the encoder has its say, and the density of what is in it. */
    volatile int width;
    volatile int height;
    volatile int dpi;
    /** The computer reaches the phone over a cable. */
    volatile boolean cable;
    /** The display draws straight into the encoder (AppVideo#direct): on a cable, if the encoder keeps up. */
    volatile boolean direct;
    /** The encoder's output now, on its way to the computer; the one before it sends nothing more. */
    private Stream stream;

    // the open request
    private volatile int bitrate;
    private volatile int ceiling;
    /** The computer set the ceiling itself; otherwise it follows the window's size. */
    private boolean ceilingAsked;
    volatile int fps = 60;

    // pacing: the GL thread's draws, the drain's sends, the input thread's acknowledgements
    private final Object pace = new Object();
    private long lastDrawAt;
    private long sent;
    private long acked;
    /** Frames that are going out now, and not among the {@link #sent} yet: the answer to one may be quicker than that. */
    private int going;
    /** When each frame the computer has not answered went out, its bytes, and all that were on the way then, its own too: bytes, frames. */
    private final ArrayDeque<long[]> sentAt = new ArrayDeque<>();
    private long onTheWay;
    /** Since the bitrate was last looked at: the bytes answered, how long each answer took, and the link's rate meanwhile. */
    private long ackedBytes;
    private final long[] answers = new long[128];
    private final double[] rates = new double[128];
    private int answered;
    private final long[] rtts = new long[RTT_SAMPLES];
    /** What each frame added to its round trip: over the quickest one, by all that were on the way. */
    private final long[] shares = new long[RTT_SAMPLES];
    private int rttCount;
    private long rttMedianNs = -1;
    private boolean roomy;
    private long minRttNs = Long.MAX_VALUE;
    private boolean ackStallLogged;
    private long linkBlockedSince;
    private long linkWaitMs;
    private int keptUp;
    /** The bitrate the link was too slow for, since the computer came, and when; 0 for none. */
    private int tooMuch;
    private long tooMuchAt;
    /** The last second looked at was one of a slow link's. */
    private boolean slowLink;

    // stats, drain thread
    private long statsSince = SystemClock.elapsedRealtime();
    private int statsFrames;
    private long statsBytes;
    private long statsCaptureUs;
    /** How old each of them was as the encoder was done with it, in µs. */
    private final long[] ages = new long[256];
    private long firstFrameAt;

    final long openedAt = SystemClock.uptimeMillis();
    /** The keyboard was asked to come here; a key waits for no focus that will never come. */
    private volatile boolean wantsKeys;
    /** The phone's refusal of a game controller has been said on this window. */
    private boolean padRefusedSaid;
    /** Between the computer's blur and its next focus: its game controller reports are dropped. */
    private volatile boolean padsResting;
    /** When the computer last sent input. */
    volatile long inputAt = SystemClock.uptimeMillis();

    // a drag on the display, carried out to the computer (AppDrags)
    /** An app has a drag under way that it let go of, and since when. */
    private volatile boolean dragging;
    private volatile long dragStartedAt;
    /** Where the launcher's pixel is for it, which it is dropped on. */
    private volatile int[] dropAt = {0, 0};
    /** The hand-over whose drop is awaited, 0 for none: the drag was dropped on the launcher's pixel for the computer. */
    private volatile int handingOver;
    private int handOvers;
    /** The drag went to the computer: the press it began with is over here until the computer lets go. */
    private volatile boolean handedOver;

    // files dropped on the window, carried to the app as a drag (AppDropIn)
    /** The phone's pointer is carrying them: the computer's own goes nowhere until it is done. */
    private volatile boolean droppingIn;
    /** What the launcher's pixel said of that drag ("ours"), oldest first. */
    private final ArrayDeque<JSONObject> dropInHeard = new ArrayDeque<>();

    AppWindow(AppServer server, LocalSocket sock, Wire wire, JSONObject open, int serial) {
        this.server = server;
        this.sock = sock;
        this.wire = wire;
        this.open = open;
        this.serial = serial;
        this.key = open.optString("key", "");
    }

    // ── what the two kinds of window are ──

    /** Set up what the window shows, tell the computer of it, and start its picture. */
    abstract void begin() throws Exception;

    /** The computer is back, on a new connection that may carry less, or more: all it needs to know, and the picture again. */
    abstract void comeBack(JSONObject req) throws Exception;

    /** The window has closed: what it showed is put away. What became of it, for the log. */
    abstract String putAway();

    /** The picture is drawn into {@code surface} from now on: an encoder's, or the texture before it. */
    abstract void drawInto(Surface surface);

    /** How much of what {@code e} codes is picture, from the top left; the rest is padding. */
    abstract int[] content(AppVideo.Encoder e);

    /** The window on the computer has another size. */
    abstract void resize(JSONObject asked) throws IOException;

    /** The computer uses the window: a press, the wheel, a key, or the mouse going by. False if that goes nowhere. */
    abstract boolean takes(byte type, byte[] d);

    /** A look at what the window shows, every {@link #WATCH_MS}. False once the window should go. */
    abstract boolean watchTick();

    /** The task the keyboard goes to on the window's display; -1 for none known. */
    abstract int topTask();

    /** What is in the window, for the log: an app's package, or the phone's screen. */
    abstract String pkg();

    /** The phone's own controller (AppController) plays in it. */
    abstract boolean playable();

    /** It wants all there is of the encoder, and watches whether that keeps up ({@link #came}). */
    boolean eager() {
        return false;
    }

    /**
     * A second's pictures are out: {@code frames} of them, the middle one
     * {@code ageMs} old as the encoder was done with it. The drain's thread.
     */
    void came(int frames, double ageMs) {
    }

    /** Its display is trusted: another app's intent may put an activity on it. */
    abstract boolean trusted();

    /** Android's own object for the window's display; null for none yet. */
    abstract Display shown();

    /** The computer's ✕, or its app, says the window closes. */
    void closeAsked(JSONObject j) {
        closeAll(null);
    }

    /** One of the computer's words that only one kind of window knows. */
    void more(String t, JSONObject j) throws IOException {
    }

    /** The display it shows is kept from falling asleep while the window is there. */
    boolean keepsAwake() {
        return true;
    }

    // ── the window's life ──

    /**
     * The window, on the thread of the connection that opened it: what it
     * shows, then the computer's input on each connection it has in turn,
     * until it closes — or a connection goes and the computer does not come back.
     */
    void run() {
        try {
            begin();
            while (true) {
                Wire w = wire;
                try {
                    inputLoop(w);
                } catch (IOException e) {
                    // the connection went: as its end, below
                }
                if (closing) break;
                if (wire != w) {
                    // Another connection has it already, maybe before this phone saw the
                    // last one end. Game controls start clean: their fingers and the
                    // window's game controllers are let go here, on the thread that reads
                    // the new one, so nothing the computer sends on it comes before, and
                    // the computer sends what it holds now. A mouse button or a key held
                    // stays: a drag goes on across a move between Wi-Fi and the cable.
                    if (input != null) input.releaseFingers();
                    server.gamepads().rest(this);
                    // A blur or focus may have gone into the old one: the computer
                    // sends reports only to the window in front, so they count again.
                    padsResting = false;
                    continue;
                }
                if (!waitForComputer(w)) break;
            }
        } catch (Exception e) {
            if (!closing) {
                AppServer.log("window " + serial + " (" + pkg() + "): " + e);
                state("failed", message(e));
            }
        } finally {
            end();
        }
    }

    /**
     * The connection {@code gone} went without the window closing. What it
     * shows stays (an app on its display), nothing is encoded for nobody, and
     * the window waits for the computer to come back on a new connection. False
     * if it does not in {@link #AWAY_MS}, or the window ends meanwhile.
     */
    private boolean waitForComputer(Wire gone) {
        // A computer that gave no key cannot ask for the window again.
        if (key.isEmpty()) return false;
        synchronized (pace) {
            sent = acked = 0;
            sentAt.clear();
            onTheWay = 0;
            linkBlockedSince = 0;
        }
        long until;
        LocalSocket given;
        synchronized (this) {
            if (wire != gone || closing) return !closing;
            away = true;
            given = sock;
            until = SystemClock.uptimeMillis() + AWAY_MS;
        }
        // The window waits, the connection does not: should the computer still be at the
        // other end of it, it hears so now and comes back, not only once the wait is over.
        shutdownQuietly(given);
        closeQuietly(given);
        if (input != null) input.releaseAll();
        server.gamepads().rest(this);
        padsResting = false;
        left();
        AppServer.log("window " + serial + " (" + pkg() + "): the computer's connection went; the window is kept for "
                + AWAY_MS / 1000 + " s, for the computer to come back");
        synchronized (this) {
            while (wire == gone && !closing) {
                long left = until - SystemClock.uptimeMillis();
                if (left <= 0) break;
                try {
                    wait(left);
                } catch (InterruptedException e) {
                    break;
                }
            }
            if (wire != gone && !closing) return true;
            if (!closing) {
                endedAway = true;
                AppServer.log("window " + serial + " (" + pkg() + "): the computer did not come back");
            }
        }
        return false;
    }

    /**
     * The computer again, on {@code s} — over another way to the phone, or the
     * same one back: what this window showed, its picture from a key frame on
     * (the one there already goes at once). The connection it replaces, if it
     * is somehow still open, is closed. The link's numbers are found again: a
     * cable and Wi-Fi carry differently. False if the window is ending.
     */
    boolean attach(LocalSocket s, Wire w, JSONObject req) throws Exception {
        LocalSocket old;
        synchronized (this) {
            if (closing || endedAway) return false;
            old = sock;
            sock = s;
            wire = w;
            away = false;
            notifyAll();
        }
        // Said on the new connection before the old one closes: the computer
        // knows the window moved before it sees its last connection end.
        w.json(new JSONObject().put("t", "attached").put("display", displayId));
        if (old != s) {
            // Shut, not only closed: a close does not wake the window's own
            // thread, blocked reading it, and that thread reads the new one next.
            shutdownQuietly(old);
            closeQuietly(old);
        }
        inputAt = SystemClock.uptimeMillis();
        // The next key goes to this window: the computer's keyboard is this window's again.
        wantsKeys = true;
        synchronized (pace) {
            sent = acked = 0;
            sentAt.clear();
            onTheWay = ackedBytes = answered = 0;
            rttCount = 0;
            rttMedianNs = -1;
            roomy = false;
            minRttNs = Long.MAX_VALUE;
            linkBlockedSince = 0;
            linkWaitMs = 0;
            ackStallLogged = false;
            keptUp = 0;
        }
        comeBack(req);
        AppServer.log("window " + serial + " (" + pkg() + "): the computer is back, " + (direct ? "on a cable" : "paced")
                + ", " + width + "x" + height);
        return true;
    }

    private void end() {
        closeAll(null);
        // Its game controllers go before its display: never one left free.
        server.gamepads().ended(this);
        server.forget(this);
        server.drags().unwatch(this);
        if (input != null) input.releaseAll();
        String after = putAway();
        // First, or closing the encoder waits for its thread, which may be waiting for the computer to be told of it.
        endStream();
        AppVideo v = video;
        if (v != null) v.close();
        if (endedAway) server.endedAway(key);
        AppServer.log("window " + serial + " (" + pkg() + ") closed" + after);
    }

    /** The connection went, and nobody looks for now: what the window does about that. */
    void left() {
    }

    // ── the encoder ──

    /**
     * What one encoder makes, on its way to the computer: nothing before the
     * computer has been told what it is ({@code video}), and nothing once
     * another has taken its place. So a picture is never taken for one of
     * another size. And what goes into it: each encoder's frames are counted
     * on their own. The one before is still at work while the next one starts,
     * and what it is given and never sends took the places of the next one's:
     * run on a computer, a turn left 10 pictures a second of 60, for good.
     */
    private final class Stream implements LinuxStreamEncoder.Output, AppVideo.Gate {
        private final byte[] head = new byte[9];
        private boolean told;
        private volatile boolean over;
        /** Frames the encoder was given that have not come out of it yet. Under {@link #pace}. */
        private int inside;
        /** One of them is on its way to the computer: a slow link may keep it there for a while. */
        private volatile boolean sending;

        @Override
        public long mayDraw() {
            return over ? PACE_MAX_MS : AppWindow.this.mayDraw(this);
        }

        /** The computer hears what comes, and what the encoder has made goes. */
        synchronized void tell(JSONObject video) throws IOException {
            wire.json(video);
            told = true;
            notifyAll();
        }

        /** Nothing of this encoder's goes any more. Never waits: one frame may be on its way out now. */
        void end() {
            over = true;
            synchronized (this) {
                notifyAll();
            }
        }

        @Override
        public void packet(byte[] data, int len, long ptsUs, int flags) throws IOException {
            synchronized (this) {
                while (!told && !over) {
                    try {
                        wait();
                    } catch (InterruptedException e) {
                        return;
                    }
                }
            }
            if (over) return;
            sending = true;
            synchronized (pace) {
                going++;
            }
            try {
                sendFrame(this, data, len, ptsUs, flags);
            } finally {
                synchronized (pace) {
                    going--;
                }
                sending = false;
            }
        }

        @Override
        public void stopped(Throwable why) {
            if (!over) encoderStopped(why);
        }
    }

    /** Nothing more of the picture there is now goes to the computer: the next is of another shape. */
    void endStream() {
        Stream s = stream;
        if (s != null) s.end();
    }

    /** An encoder for the picture's size now, in place of the one before, and the computer told of it. */
    void newEncoder() throws IOException {
        endStream();
        Stream out = new Stream();
        stream = out;
        AppVideo.Encoder e;
        try {
            e = video.start(bitrate, fps, link(), out, out);
        } catch (IOException refused) {
            if (!direct) throw refused;
            // No encoder takes the display's own size as it is: through the texture after all.
            AppServer.log("window " + serial + ": " + refused.getMessage() + " — pacing it instead");
            video.close();
            direct = false;
            video = AppVideo.open(String.valueOf(serial), width, height, false, eager());
            drawInto(video.sink());
            e = video.start(bitrate, fps, link(), out, out);
        }
        if (direct) drawInto(video.sink());
        // The most this encoder takes, if that is less.
        ceiling = Math.min(ceiling, e.mostBitrate);
        bitrate = Math.min(bitrate, ceiling);
        int[] picture = content(e);
        JSONObject v = new JSONObject();
        try {
            v.put("t", "video").put("codec", "avc").put("encoder", e.name).put("hw", e.hardware)
                    .put("w", e.width).put("h", e.height)
                    .put("cw", picture[0]).put("ch", picture[1])
                    .put("dw", e.srcWidth).put("dh", e.srcHeight)
                    .put("bitrate", e.bitrate).put("fps", e.fps).put("lowLatency", e.lowLatency)
                    .put("display", displayId).put("dpi", dpi)
                    // Paced frames wait for the computer's acks; a direct stream has no pace to keep.
                    .put("paced", !direct);
        } catch (Exception ignored) {
        }
        out.tell(v);
    }

    /** The picture has another size: what it may cost, and the share of that the link was carrying. */
    void newBudget() {
        if (ceilingAsked) return;
        double carried = bitrate / (double) ceiling;
        ceiling = budget(width, height);
        bitrate = clamp((int) (ceiling * carried), MIN_BITRATE, ceiling);
    }

    int displayId() {
        return displayId;
    }

    /** A connection of the computer's is this window's now: it holds the server. */
    boolean held() {
        return !away && !closing;
    }

    /**
     * The computer has said nothing for a while, though its connection is there
     * still. It says something every other second (its {@code ping}): it sleeps,
     * or is out of the Wi-Fi's reach, and Android may take a quarter of an hour
     * to end the connection. A large file on a thin link holds that word up, so
     * its bytes count as well.
     */
    boolean silent() {
        return SystemClock.uptimeMillis() - Math.max(wire.heardAt, server.fileAt) > SILENT_MS;
    }

    // ── the pace: which frames go into the encoder (GL thread) ──

    /** Whether the encoder of {@code into} gets the next frame now ({@link AppVideo.Gate#mayDraw}). */
    private long mayDraw(Stream into) {
        long now = SystemClock.uptimeMillis();
        synchronized (pace) {
            // Nobody to send a frame to: none is drawn until the computer is back.
            if (closing || away) return PACE_MAX_MS;
            // Not faster than the window asked for: a display that composes at
            // 90 or 120 Hz would otherwise cost the link half as much again.
            long gap = 1000L / fps - 2;
            if (now - lastDrawAt < gap) return lastDrawAt + gap - now;
            if (into.inside >= MAX_IN_FLIGHT) {
                long left = lastDrawAt + PACE_MAX_MS - now;
                if (left > 0) return left;
                // Nothing has come out all that time, and nothing waits for the link: what was
                // counted is lost, and must not hold up every frame after it too.
                if (!into.sending) into.inside = 0;
            }
            if (sent - acked >= window()) {
                if (linkBlockedSince == 0) linkBlockedSince = now;
                long left = linkBlockedSince + ACK_GIVE_UP_MS - now;
                if (left > 0) return left;
                if (!ackStallLogged) {
                    ackStallLogged = true;
                    AppServer.log("window " + serial + ": no acknowledgement for " + ACK_GIVE_UP_MS + " ms; going on without");
                }
            }
            if (linkBlockedSince != 0) {
                linkWaitMs += now - linkBlockedSince;
                linkBlockedSince = 0;
            }
            into.inside++;
            lastDrawAt = now;
            return 0;
        }
    }

    /** Frames the link holds: its round trip in frames, and the one on the wire; more, if it is {@link #ROOMY}. Under {@link #pace}. */
    private int window() {
        if (rttMedianNs < 0) return MIN_WINDOW + 1;
        long frameNs = 1_000_000_000L / fps;
        long frames = (rttMedianNs + frameNs - 1) / frameNs + 1;
        long most = Math.max(MIN_WINDOW, Math.min(MAX_WINDOW, frames));
        return (int) (roomy ? Math.max(most, GONE_MS * fps / 1000) : most);
    }

    // ── the drain: encoder → computer ──

    /** One frame of {@code from}'s, or its codec's own words, to the computer. The encoder's drain thread. */
    private void sendFrame(Stream from, byte[] data, int len, long ptsUs, int flags) throws IOException {
        long outUs = System.nanoTime() / 1000;
        Wire w = wire;
        boolean gone = away;
        if (!gone) {
            ByteBuffer.wrap(from.head).put((byte) flags).putLong(ptsUs);
            try {
                // Not if its time ran out while it waited for the wire: after a word of the next
                // picture's shape, nothing of this one's.
                if (!w.send(Wire.VIDEO, from.head, 9, data, len, () -> !from.over)) return;
            } catch (IOException e) {
                // The connection went: the window's own thread finds it gone and
                // waits for the computer to come back. Not the encoder's end.
                gone = true;
                if (w == wire) shutdownQuietly(sock);
            }
        }
        if (gone) {
            if (!direct) {
                synchronized (pace) {
                    if (from.inside > 0) from.inside--;
                }
            }
            return;
        }
        if ((flags & LinuxStreamEncoder.FLAG_CONFIG) != 0) return;
        if (!direct) {
            synchronized (pace) {
                if (from.inside > 0) from.inside--;
                sent++;
                if (acked < sent) { // or its answer is here already
                    onTheWay += len;
                    sentAt.addLast(new long[]{System.nanoTime(), len, onTheWay, sentAt.size() + 1});
                }
            }
        }
        if (firstFrameAt == 0) {
            firstFrameAt = SystemClock.uptimeMillis();
            AppServer.log("window " + serial + ": first frame " + (firstFrameAt - openedAt) + " ms after the window asked");
        }
        // From the compositor's frame to the encoder's output: what the phone adds.
        long age = Math.max(0, outUs - ptsUs);
        if (statsFrames < ages.length) ages[statsFrames] = age;
        statsFrames++;
        statsBytes += len;
        statsCaptureUs += age;
        long now = SystemClock.elapsedRealtime();
        if (now - statsSince >= 1000) report(now);
    }

    /** Once a second, from the drain: the numbers, and the bitrate held to what the link carries. */
    private void report(long now) {
        long period = now - statsSince;
        adapt(period, statsFrames, statsBytes);
        long[] sorted = Arrays.copyOf(ages, Math.min(statsFrames, ages.length));
        Arrays.sort(sorted);
        came(statsFrames, sorted[sorted.length / 2] / 1000.0);
        JSONObject j = new JSONObject();
        try {
            double secs = period / 1000.0;
            int n = Math.max(1, statsFrames);
            long rtt;
            long best;
            synchronized (pace) {
                rtt = rttMedianNs < 0 ? -1 : rttMedianNs / 1000;
                best = minRttNs == Long.MAX_VALUE ? -1 : minRttNs / 1000;
            }
            j.put("t", "stats").put("fps", Math.round(statsFrames / secs))
                    .put("kbps", Math.round(statsBytes * 8 / 1000.0 / secs))
                    .put("encodeMs", Math.round(statsCaptureUs / 1000.0 / n * 10) / 10.0)
                    .put("rttMs", rtt < 0 ? -1 : Math.round(rtt / 100.0) / 10.0)
                    .put("bestRttMs", best < 0 ? -1 : Math.round(best / 100.0) / 10.0)
                    .put("targetKbps", bitrate / 1000)
                    .put("swapMs", video.swapMs());
        } catch (Exception ignored) {
        }
        statsSince = now;
        statsFrames = 0;
        statsBytes = 0;
        statsCaptureUs = 0;
        try {
            wire.json(j);
        } catch (IOException ignored) {
            // the next frame's send says so
        }
    }

    private void adapt(long periodMs, int frames, long bytes) {
        long waited, carried;
        double late, carries;
        boolean waiting, even;
        synchronized (pace) {
            waiting = linkBlockedSince != 0;
            if (waiting) {
                long now = SystemClock.uptimeMillis();
                linkWaitMs += now - linkBlockedSince;
                linkBlockedSince = now;
            }
            waited = linkWaitMs;
            linkWaitMs = 0;
            carried = ackedBytes * 8000 / Math.max(1, periodMs);
            int n = Math.min(answered, answers.length);
            Arrays.sort(answers, 0, n);
            Arrays.sort(rates, 0, n);
            late = n == 0 ? 0 : (answers[n / 2] - minRttNs) / 1e9 * fps;
            even = n >= 5 && rates[n * 4 / 5] < rates[n / 5] * EVEN;
            carries = n == 0 ? 0 : rates[n / 2] * 8e9;
            ackedBytes = 0;
            answered = 0;
        }
        // A cable carries all the picture may cost. A frame that waits there waits for a busy computer's
        // answer, and fewer bits only blur it: down to 0.5 Mb/s on an N55, while its Mac was building something.
        if (cable) return;
        double behind = (double) waited / Math.max(1, periodMs);
        int now = bitrate;
        // What the picture would cost with no frame left out: less than it may, if there is little in it.
        double spends = bytes * 8.0 * fps / Math.max(1, frames);
        long at = SystemClock.uptimeMillis();
        boolean known = tooMuch != 0 && at - tooMuchAt < TOO_MUCH_MS;
        boolean again = slowLink, tooLate = behind > BEHIND_SLOW && late > LATE_SLOW;
        slowLink = tooLate && even;
        if (slowLink) {
            // One such second takes a step: in a jam its few answers may come at one rate by chance. The next in a
            // row is the link, and goes to under what that carries at once: a step at a time, every second in
            // between is a longer queue. What it carries is the rate, not the bytes answered: a page that began to
            // move halfway through the second had few.
            int next = (int) Math.max(MIN_BITRATE, (again ? Math.min(carries, now) : now) * BITRATE_DOWN);
            if (next < Math.min(now, spends)) {
                if (!known) {
                    tooMuch = now;
                    tooMuchAt = at;
                }
                keptUp = 0;
                setBitrate(next, "the link is behind (" + Math.round(behind * 100) + "% waiting)");
                return;
            }
        } else if (tooLate) {
            // Something else holds the pictures up. Smaller ones still get through a jam sooner, down to about half
            // the most they may cost: that far, and sharp again once they are in time.
            int next = Math.max(start(), (int) (now * BITRATE_DOWN));
            if (next < Math.min(now, spends)) {
                keptUp = 1 - GOOD_AFTER_LATE;
                setBitrate(next, "the pictures are late (" + Math.round(behind * 100) + "% waiting)");
                return;
            }
        }
        // A picture with little in it does not show that the link carries more.
        if (spends < now / 2.0) return;
        int limit = known ? Math.min(ceiling, (int) (tooMuch * BITRATE_DOWN)) : ceiling;
        // Held up by something else, and all it was given got through: back to where a window starts.
        boolean back = !even && carried >= now && now < start();
        if (back) limit = Math.max(limit, start());
        boolean fine = behind < BEHIND_FINE || late < LATE_FINE && !waiting;
        if (frames < fps / 4 || now >= limit || !fine && !back) return;
        if (++keptUp >= (tooMuch == 0 ? 1 : 3)) {
            keptUp = 0;
            setBitrate(Math.min(limit, (int) (now * BITRATE_UP)), "the link keeps up");
        }
    }

    private void setBitrate(int bps, String why) {
        bitrate = bps;
        video.setBitrate(bps);
        AppServer.log("window " + serial + ": " + why + ": " + Math.round(bps / 1e5) / 10.0 + " Mb/s");
    }

    /** The encoder gave up by itself: there is no picture any more, so the window goes. */
    void encoderStopped(Throwable why) {
        if (closing) return;
        AppServer.log("window " + serial + ": the encoder stopped: " + why);
        state("failed", "The phone's video encoder stopped.");
        closeAll(null);
    }

    // ── the window's input ──

    /** The computer's input on {@code from}, until it ends or the window closes. */
    private void inputLoop(Wire from) throws IOException {
        Wire.Msg next = null;
        // The mouse's buttons as the phone last heard of them on this connection; none said yet.
        int buttons = -1;
        while (!closing) {
            Wire.Msg m = next != null ? next : from.read();
            next = null;
            if (m == null) return;
            int most = buttons == 0 ? Integer.MAX_VALUE : MOVES_LEFT_OUT;
            for (int left = 0; left < most && buttons(m) == buttons && from.waiting(POINTER_BYTES); left++) {
                next = from.read();
                if (!overtaken(m, next)) break;
                m = next;
                next = null;
            }
            if (m.type == Wire.POINTER) buttons = buttons(m);
            byte[] d = m.data;
            // Someone using the window, not the window's own bookkeeping: an ack,
            // or the clock's ping every 2 s, which kept the watcher busy for good.
            if (m.type == Wire.POINTER || m.type == Wire.SCROLL || m.type == Wire.KEY || m.type == Wire.TEXT
                    || m.type == Wire.TOUCH || m.type == Wire.GAMEPAD) {
                inputAt = SystemClock.uptimeMillis();
                if (!takes(m.type, d)) continue;
            }
            switch (m.type) {
                case Wire.ACK:
                    acked();
                    break;
                case Wire.POINTER:
                    if (d.length < 9) break;
                    if (handedOver) {
                        // The press that carried a drag out is the computer's: nothing here until it is let go.
                        if ((d[0] & 0xff) == 0) handedOver = false;
                        break;
                    }
                    // The phone's pointer is carrying a drop in: a move of the computer's would let go of it.
                    if (droppingIn) break;
                    input.pointer(Wire.u16(d, 1), Wire.u16(d, 3), d[0] & 0xff, Wire.i32(d, 5));
                    break;
                case Wire.SCROLL:
                    if (d.length >= 16 && !droppingIn) {
                        input.scroll(Wire.u16(d, 0), Wire.u16(d, 2), Float.intBitsToFloat(Wire.i32(d, 4)),
                                Float.intBitsToFloat(Wire.i32(d, 8)), Wire.i32(d, 12));
                    }
                    break;
                case Wire.KEY:
                    if (d.length >= 8) key(d[0] != 0, Wire.u16(d, 2), d[1] & 0xff, Wire.i32(d, 4));
                    break;
                case Wire.TEXT:
                    if (d.length > 0) {
                        keyboardHere();
                        input.text(new String(d, StandardCharsets.UTF_8));
                    }
                    break;
                case Wire.TOUCH:
                    // Game controls' fingers (doc/game-mode.md): the computer's mouse is silent meanwhile.
                    if (!droppingIn) input.touches(d);
                    break;
                case Wire.GAMEPAD:
                    // Not between the window's blur and its next focus: a report that crossed the
                    // blur would hold the pad in a window in the background.
                    if (d.length >= 1 + AppGamepads.REPORT && !padsResting) {
                        gamepad(d[0] & 0xff, Arrays.copyOfRange(d, 1, 1 + AppGamepads.REPORT));
                    }
                    break;
                case Wire.JSON: {
                    JSONObject j;
                    try {
                        j = new JSONObject(m.text());
                    } catch (Exception e) {
                        break;
                    }
                    command(j);
                    break;
                }
                default:
            }
        }
    }

    /** The buttons a mouse's message says are held; -2 for any other message. */
    private static int buttons(Wire.Msg m) {
        return m != null && m.type == Wire.POINTER && m.data.length >= 9 ? m.data[0] & 0xff : -2;
    }

    /**
     * {@code next} is where the mouse is now, and the move {@code m} only where
     * it was: the same buttons and modifiers, so {@code m} can be left out. A
     * fast mouse says so a thousand times a second, and over Wi-Fi many of its
     * moves come at once; each is a call to Android, and the pointer must not
     * lag behind them. Asked only of a move: where the mouse presses and where
     * it lets go, the phone always hears.
     */
    private static boolean overtaken(Wire.Msg m, Wire.Msg next) {
        return buttons(next) == buttons(m) && Wire.i32(next.data, 5) == Wire.i32(m.data, 5);
    }

    private void key(boolean down, int code, int repeat, int meta) {
        if (code == KeyEvent.KEYCODE_BACK || code == KeyEvent.KEYCODE_FORWARD) {
            input.key(down, code, repeat, meta);
            return;
        }
        if (down) keyboardHere();
        input.key(down, code, repeat, meta);
    }

    /**
     * Make sure the display the keys are aimed at is the one with the focused
     * window. Below Android 14 only one display has one, the one last touched —
     * and a click on this window's title bar touches nothing on the phone.
     */
    private void keyboardHere() {
        if (!wantsKeys) return;
        wantsKeys = false;
        focusHere();
    }

    /**
     * This window's display made the focused one, if it is not: where the
     * keyboard goes, and a game controller the phone will not tie to a display
     * (AppGamepads). Whether it is the focused one now; true where the phone
     * will not say. Android 12 and older never move a display that is not
     * trusted to the top for its task ({@code TaskDisplayArea.positionChildTaskAt}):
     * only a touch on it does. There this stays false until the window is clicked.
     */
    boolean focusHere() {
        int now = AppTasks.focusedDisplay();
        if (now == displayId) return true;
        boolean unknown = now < 0;
        int t = topTask();
        if (t < 0) return unknown;
        try {
            AppTasks.focus(t);
        } catch (Throwable e) {
            AppServer.log("window " + serial + ": cannot give it the keyboard (" + e + ")");
            return unknown;
        }
        now = AppTasks.focusedDisplay();
        return now == displayId || now < 0;
    }

    /** The display's unique id, spaces and all, as the input system ties a device to it; null if it will not say. */
    String displayUniqueId() {
        Display d = shown();
        if (d == null) return null;
        try {
            Object id = Refl.call(d, "getUniqueId");
            return id instanceof String ? (String) id : null;
        } catch (Throwable e) {
            return null;
        }
    }

    /** A game controller's state from the computer (AppGamepads); the phone's refusal said once. */
    private void gamepad(int slot, byte[] report) {
        String refused = server.gamepads().report(this, slot, report);
        if (refused != null) padRefused(slot, refused);
    }

    /** The phone makes no game controller (AppGamepads): said to the computer, once for this window. */
    void padRefused(int slot, String refused) {
        if (padRefusedSaid) return;
        padRefusedSaid = true;
        try {
            wire.json(new JSONObject().put("t", "gamepad").put("slot", slot).put("ok", false).put("message", refused));
        } catch (Exception ignored) {
            // the computer's end went
        }
    }

    /** Someone is using the window, though not through its connection: the phone's own controller (AppController). */
    void used() {
        inputAt = SystemClock.uptimeMillis();
    }

    /**
     * The game controller in {@code slot} is held on this window (AppGamepads):
     * its display does not have the phone's focus, and only a click in the
     * window gives it. Said to the computer, which says so under the title bar.
     */
    void padWaitsForClick(int slot) {
        try {
            wire.json(new JSONObject().put("t", "gamepad").put("slot", slot).put("focus", false));
        } catch (Exception ignored) {
            // the computer's end went
        }
    }

    private void command(JSONObject j) throws IOException {
        String t = j.optString("t");
        if (!"ping".equals(t)) inputAt = SystemClock.uptimeMillis();
        switch (t) {
            case "resize":
                resize(j);
                break;
            case "focus":
                // The window came to the front on the computer: the next key is for it.
                wantsKeys = true;
                padsResting = false;
                // And the phone's own controller plays in it (AppController).
                server.focused(this);
                break;
            case "blur":
                padsResting = true;
                input.releaseAll();
                input.left();
                server.gamepads().rest(this);
                server.blurred(this);
                break;
            case "leave":
                // The pointer left the window: nothing under it is hovered any more.
                input.left();
                break;
            case "clip":
                // The computer's clipboard, on this window's own socket so it lands
                // before the paste that follows it.
                server.setClipboard(j);
                break;
            case "keyframe":
                video.requestKeyFrame();
                break;
            case "dragOut":
                // The computer's pointer left the window with the drag held.
                handOver();
                break;
            case "close":
                closeAsked(j);
                break;
            case "bitrate": {
                int asked = clamp(j.optInt("bitrate", ceiling), MIN_BITRATE, MAX_BITRATE);
                ceiling = asked;
                ceilingAsked = true;
                keptUp = 0;
                setBitrate(asked, "the computer's route changed");
                break;
            }
            case "ping": {
                JSONObject p = new JSONObject();
                try {
                    p.put("t", "pong").put("n", j.opt("n")).put("at", System.nanoTime() / 1000);
                } catch (Exception ignored) {
                }
                wire.json(p);
                break;
            }
            default:
                more(t, j);
        }
    }

    // ── a drag, out of the window and onto the computer (AppDrags) ──

    /**
     * Where on its display the launcher's pixel is, on which drags out of the
     * window are dropped and where files into it start from: the corner, out of
     * everyone's way.
     */
    int[] pixel() {
        return new int[]{0, 0};
    }

    /** How long a press on the armed pixel is held for the drag it starts: one that has started none by then never reached it. */
    long dropInStartMs() {
        return DROP_IN_START_MS;
    }

    /** Where the launcher says its pixel is, now that it is needed; one from before it said so has it in the corner. */
    private int[] pixel(JSONObject said) {
        JSONArray at = said.optJSONArray("at");
        return at == null || at.length() < 2 ? pixel() : new int[]{at.optInt(0), at.optInt(1)};
    }

    /** What a drag on the display did, as the launcher's pixel heard it. The drags' thread. */
    void dragEvent(JSONObject e) {
        if (e.optBoolean("ours")) {
            // The computer's own files on their way into the app: the window's
            // to follow (dropIn), not a drag the computer may take out.
            synchronized (dropInHeard) {
                dropInHeard.addLast(e);
                dropInHeard.notifyAll();
            }
            return;
        }
        try {
            switch (e.optString("k")) {
                case "started":
                    dropAt = pixel(e);
                    dragging = true;
                    dragStartedAt = SystemClock.uptimeMillis();
                    JSONObject on = new JSONObject().put("t", "drag").put("on", true);
                    if (e.has("mimes")) on.put("mimes", e.optJSONArray("mimes"));
                    wire.json(on);
                    break;
                case "dropped": {
                    int which = handingOver;
                    if (which == 0) break; // a drop on the corner that was nobody's hand-over
                    handingOver = 0;
                    dragged(which, AppOffers.items(e.optJSONArray("items")));
                    break;
                }
                case "ended":
                    dragging = false;
                    wire.json(new JSONObject().put("t", "drag").put("on", false));
                    if (handingOver != 0) {
                        // Ended without a drop on the pixel: the release landed on something else.
                        handingOver = 0;
                        nothingDragged("the drop missed the launcher's window");
                    }
                    break;
                default:
            }
        } catch (Exception ignored) {
            // the computer's connection went: it hears nothing of this drag
        }
    }

    /**
     * What the launcher does for the drags here, as that changes: one of
     * {@link AppDrags}' words, or null while it does not answer. The phone's own
     * screen tells its computer (AppScreen).
     */
    void catcher(String state) {
    }

    /** The launcher's window here went with its process: a drag it heard start ended unheard. */
    void dragLost() {
        if (!dragging) return;
        try {
            dragEvent(new JSONObject().put("k", "ended").put("display", displayId));
        } catch (org.json.JSONException ignored) {
        }
    }

    // ── files dropped on the window, carried into the app (AppDropIn) ──

    /**
     * Files the computer dropped on this window at ({@code x}, {@code y}), in
     * the display's pixels, staged in the launcher as {@code batch}: carried
     * there as a drag of them, as one out of another app comes — the
     * launcher's corner armed with them and pressed, the press moved there and
     * let go — so the app under that point takes them as it takes any drop.
     * Whether it took them; null when no drag could be made here at all. The
     * drop's own connection's thread.
     *
     * <p>The press lands on an overlay of the launcher's where it may draw over
     * others — let it, while windows are open, as for Android 17's pixel —
     * since an app being revealed rides above the presentation pixel (PcDrags).
     * An app that hides overlays hides that one too: the pixel is tried next.
     * A press neither took went to the app at the display's corner instead,
     * where its Back arrow often is: it is cancelled, never let go, so nothing
     * there is clicked. The press is the drop's alone until it is let go
     * ({@link AppInput#carry}): the window losing the keyboard on the
     * computer meanwhile, or its connection going, lets go of everything else.
     */
    Boolean dropIn(String batch, JSONArray files, int x, int y) {
        AppInput in = input;
        if (in == null || closing || displayId < 0) return null;
        server.awakeForUse();
        droppingIn = true;
        in.carry();
        try {
            LauncherOverlay.need(AppDrags.OVERLAY_NEED);
            JSONObject armed = armDropIn(batch, files, false);
            if (armed == null) return null;
            boolean started = pressStartsDrag(in, pixel(armed));
            if (!started && "overlay".equals(armed.optString("on"))) {
                AppServer.log("window " + serial + ": the launcher's overlay took no press (" + pkg() + " hides overlays?): its pixel, then");
                armed = armDropIn(batch, files, true);
                started = armed != null && pressStartsDrag(in, pixel(armed));
            }
            if (!started) {
                try {
                    Providers.call(AppServer.LINUX_PROVIDER, "drop.disarm", new JSONObject().put("display", displayId));
                } catch (Exception ignored) {
                    // the launcher went: its corner with it
                }
                AppServer.log("window " + serial + ": the launcher's corner started no drag (the press did not reach it)");
                return null;
            }
            int[] from = pixel(armed);
            for (int i = 1; i <= DROP_IN_STEPS; i++) {
                in.pointer(from[0] + (x - from[0]) * i / DROP_IN_STEPS, from[1] + (y - from[1]) * i / DROP_IN_STEPS,
                        MotionEvent.BUTTON_PRIMARY, 0);
                SystemClock.sleep(DROP_IN_STEP_MS);
            }
            int beside = x > 0 ? x - 1 : x + 1;
            for (int i = 1; i <= DROP_IN_STIRS; i++) {
                SystemClock.sleep(DROP_IN_STIR_MS);
                in.pointer(i % 2 == 0 ? x : beside, y, MotionEvent.BUTTON_PRIMARY, 0);
            }
            in.pointer(x, y, 0, 0);
            JSONObject ended = heardOfDropIn(DROP_IN_END_MS);
            boolean taken = ended != null && ended.optBoolean("result");
            AppServer.log("window " + serial + ": " + files.length() + " file(s) dropped on " + pkg() + " at " + x + "," + y
                    + (taken ? ": taken" : ended == null ? ": no end heard" : ": not taken"));
            return taken;
        } finally {
            in.carried();
            droppingIn = false;
        }
    }

    /** The launcher's corner armed with {@code batch}: its answer, with what the press is to land on; null if not. */
    private JSONObject armDropIn(String batch, JSONArray files, boolean pixel) {
        try {
            JSONObject r = Providers.call(AppServer.LINUX_PROVIDER, "drop.arm", new JSONObject().put("display", displayId)
                    .put("batch", batch).put("files", files).put("pixel", pixel));
            if (r.optBoolean("ok")) return r;
            AppServer.log("window " + serial + ": no drop on " + pkg() + " (" + r.optString("message") + ")");
        } catch (Exception e) {
            AppServer.log("window " + serial + ": no drop on " + pkg() + " (" + e + ")");
        }
        return null;
    }

    /**
     * A press on the armed corner, once its relayout has landed: whether it
     * started the drag. One that did not is cancelled where it went.
     */
    private boolean pressStartsDrag(AppInput in, int[] at) {
        synchronized (dropInHeard) {
            dropInHeard.clear();
        }
        SystemClock.sleep(DROP_IN_READY_MS);
        in.pointer(at[0], at[1], 0, 0);
        in.pointer(at[0], at[1], MotionEvent.BUTTON_PRIMARY, 0);
        JSONObject started = heardOfDropIn(dropInStartMs());
        if (started != null && "started".equals(started.optString("k"))) return true;
        in.cancel();
        return false;
    }

    /** The next thing the pixel says of a drop in, waiting up to {@code ms}; null for nothing. */
    private JSONObject heardOfDropIn(long ms) {
        long until = SystemClock.uptimeMillis() + ms;
        synchronized (dropInHeard) {
            while (dropInHeard.isEmpty()) {
                long left = until - SystemClock.uptimeMillis();
                if (left <= 0) return null;
                try {
                    dropInHeard.wait(left);
                } catch (InterruptedException e) {
                    Thread.currentThread().interrupt();
                    return null;
                }
            }
            return dropInHeard.pollFirst();
        }
    }

    /**
     * The computer's pointer left the window with a drag held: the phone's
     * pointer goes to the launcher's pixel and lets go there, so the drag is
     * dropped on it, and what it carried goes to the computer — whose own
     * drag takes over. The window's input thread.
     */
    private void handOver() {
        if (!dragging || input == null || handingOver != 0) {
            if (handingOver == 0) nothingDragged(null);
            return;
        }
        long early = dragStartedAt + CATCH_READY_MS - SystemClock.uptimeMillis();
        if (early > 0) SystemClock.sleep(early);
        int which;
        synchronized (this) {
            which = ++handOvers;
        }
        handingOver = which;
        handedOver = true;
        input.pointer(dropAt[0], dropAt[1], 0, 0);
        new android.os.Handler(android.os.Looper.getMainLooper()).postDelayed(() -> {
            if (handingOver != which) return;
            handingOver = 0;
            nothingDragged("nothing was dropped on the launcher's window");
        }, HAND_OVER_MS);
    }

    /** The drag carried {@code items}: on offer to the computer, which hears what they are. */
    private void dragged(int which, List<AppOffers.Item> items) throws Exception {
        if (items.isEmpty()) {
            nothingDragged("the drag carried nothing to take");
            return;
        }
        for (AppOffers.Item it : items) AppOffers.complete(it);
        int id = server.offers().put(items);
        wire.json(new JSONObject().put("t", "dragged").put("id", id).put("items", AppOffers.describe(items)));
        AppServer.log("window " + serial + ": a drag out of " + pkg() + " handed to the computer (" + items.size()
                + (items.size() == 1 ? " item" : " items") + ", hand-over " + which + ")");
    }

    /** The computer's drag has nothing to carry: it stands down. */
    private void nothingDragged(String why) {
        if (why != null) AppServer.log("window " + serial + ": a drag out of " + pkg() + ": " + why);
        try {
            wire.json(new JSONObject().put("t", "dragged").put("none", true));
        } catch (Exception ignored) {
        }
    }

    private void acked() {
        synchronized (pace) {
            // A slow computer may still say so of frames the last connection brought it.
            if (acked >= sent + going) return;
            acked++;
            long[] frame = sentAt.pollFirst();
            if (frame != null) {
                ackedBytes += frame[1];
                onTheWay -= frame[1];
                long rtt = System.nanoTime() - frame[0];
                minRttNs = Math.min(minRttNs, rtt);
                rates[answered % rates.length] = frame[2] / Math.max(1e6, rtt - minRttNs);
                answers[answered++ % answers.length] = rtt;
                rtts[rttCount % RTT_SAMPLES] = rtt;
                shares[rttCount++ % RTT_SAMPLES] = (rtt - minRttNs) / frame[3];
                if (rttCount % 4 == 0 || rttCount < RTT_SAMPLES) {
                    rttMedianNs = usual(rtts);
                    roomy = rttCount >= 8 && !late(usual(shares));
                }
                int late = 0;
                for (int i = 1; i <= Math.min(LATEST, rttCount); i++) {
                    if (late(shares[(rttCount - i) % RTT_SAMPLES])) late++;
                }
                if (late >= SLOWED) roomy = false;
            }
        }
        if (!direct) video.poke();
    }

    /** Whether an answer that took {@code share} is one of a link that is not {@link #ROOMY}. */
    private boolean late(long share) {
        return share * ROOMY >= 1_000_000_000L / fps;
    }

    /** The middle one of the last {@link #RTT_SAMPLES}, or of as many as there are. */
    private long usual(long[] samples) {
        long[] sorted = Arrays.copyOf(samples, Math.min(rttCount, RTT_SAMPLES));
        Arrays.sort(sorted);
        return sorted[sorted.length / 2];
    }

    /** What has become of the window, said to the computer: false if that has gone. */
    boolean state(String state, String message) {
        JSONObject j = new JSONObject();
        try {
            j.put("t", "state").put("state", state);
            if (message != null) j.put("message", message);
            wire.json(j);
            return true;
        } catch (Exception e) {
            return false;
        }
    }

    /**
     * Android takes no input from here, because the shell may not make any
     * ({@link AppInput#whenBarred}): said once on each connection, for the
     * computer to tell the person which switch on the phone that is.
     */
    void barred() {
        Wire w = wire;
        if (toldBarred == w) return;
        toldBarred = w;
        try {
            w.json(new JSONObject().put("t", "noInput"));
        } catch (Exception ignored) {
            // the computer has gone: it hears it when it is back
        }
    }

    /** End it, from any thread, any number of times: every blocked read and write wakes. */
    void closeAll(String why) {
        if (closing) return;
        closing = true;
        if (why != null) AppServer.log("window " + serial + ": " + why);
        LocalSocket s = sock;
        shutdownQuietly(s);
        closeQuietly(s);
        synchronized (this) {
            notifyAll();
        }
    }

    /** Both ways: a thread reading it wakes, and the other end sees it end. */
    private static void shutdownQuietly(LocalSocket s) {
        try {
            s.shutdownInput();
        } catch (IOException ignored) {
        }
        try {
            s.shutdownOutput();
        } catch (IOException ignored) {
        }
    }

    private static void closeQuietly(LocalSocket s) {
        try {
            s.close();
        } catch (IOException ignored) {
        }
    }

    private static String message(Exception e) {
        String m = e.getMessage();
        return m == null || m.isEmpty() ? e.toString() : m;
    }

    /** The most the picture may cost, and what it may at first: over Wi-Fi half of that, until the link has carried it. */
    void startBudget(JSONObject asked) {
        ceilingAsked = asked.has("bitrate");
        ceiling = clamp(asked.optInt("bitrate", budget(width, height)), MIN_BITRATE, MAX_BITRATE);
        bitrate = start();
        tooMuch = 0;
        slowLink = false;
    }

    /** What the pictures go over, as far as it has shown what it carries. */
    private AppVideo.Link link() {
        if (cable) return AppVideo.Link.CABLE;
        return bitrate < start() ? AppVideo.Link.NARROW : AppVideo.Link.WIFI;
    }

    /** Where a window starts, with that ceiling. */
    private int start() {
        return cable || ceilingAsked ? ceiling : Math.max(MIN_BITRATE, ceiling / 2);
    }

    /** The most the picture may cost at this size: 16 Mb/s at 1080p, scaled with the pixels, within reason; more on a cable. */
    private int budget(int w, int h) {
        double pixels = w * (double) h;
        if (cable) {
            return (int) Math.max(CABLE_MIN_BITRATE, Math.min(CABLE_MAX_BITRATE, CABLE_BITS_PER_PIXEL * pixels * fps));
        }
        return (int) Math.min(24_000_000, 16_000_000 * Math.max(0.35, pixels / (1920 * 1080)));
    }

    static int clamp(int v, int lo, int hi) {
        return Math.max(lo, Math.min(hi, v));
    }

    /** Sizes are even: every encoder takes those. */
    static int even(int v) {
        return v & ~1;
    }
}
