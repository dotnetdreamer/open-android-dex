package com.ccrstech.openandroiddex.wmd;

import android.net.LocalSocket;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.Process;
import android.os.SystemClock;
import android.view.Display;
import android.view.KeyEvent;
import android.view.Surface;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.IOException;

/**
 * The phone's own screen in a window on the computer (doc/phone-screen.md):
 * mirrored by Android into the encoder ({@link ScreenMirror}), and the
 * computer's mouse on it as a finger ({@link ScreenInput}).
 *
 * <p>Nothing of the phone's is changed for it. Its screen keeps its size, its
 * density and the way it is held; the picture is made to fit the room the
 * computer has for it ({@link ScreenSize}). When the phone is turned, or its
 * screen gets another size, the computer is told the new one first
 * ({@code screen}), and the picture is made anew: nothing of the old shape
 * follows that word.
 *
 * <p>The phone is kept from falling asleep while a computer looks, and woken by
 * the first press if it sleeps, which presses nothing else: nobody could see
 * what it would land on.
 */
final class AppScreen extends AppWindow {

    /** How often the screen is looked at without a hint, for a change the phone did not speak of. */
    private static final long LOOK_EVERY_MS = 1000;
    /** How often the phone is looked at for another launcher, while the one there can do nothing for this window's drags. */
    private static final long LAUNCHER_EVERY_MS = 3000;
    /** With the wheel, how often the phone is asked whether it sleeps. A press or a key always asks. */
    private static final long ASK_AWAKE_MS = 1000;
    /** How long after a window has opened the rest is asked for ({@link #settled}). */
    private static final long SETTLES_MS = 800;
    /** What a phone takes to light its panel once it is woken. */
    private static final long WAKES_MS = 800;
    /**
     * How often a phone with a dark panel is looked at. Its owner may press the
     * power button twice in half a second to have it lit, and the sleep in
     * between is all there is to see of that.
     */
    private static final long DARK_LOOK_MS = 100;
    /** For so long after a press of it has lit the phone, the next one is the same wish, and does not put it to sleep. */
    private static final long LIT_MS = 1500;
    /** A phone that sleeps so soon after the computer sent it its power key does so for that. */
    private static final long POWER_KEY_MS = 3000;
    /**
     * An encoder that keeps up is done with a picture 10 to 20 ms after the
     * phone made it. One that does not has them wait in a row, a DOOGEE N55's
     * for 100 to 390 ms. Older than this is the middle picture of a second then,
     * and for this many seconds in a row: a single one comes when an app opens.
     */
    private static final int BEHIND_MS = 50;
    private static final int BEHIND_S = 2;
    /** Of fewer pictures a second nothing is concluded: the screen stands still but for a clock, or a cursor. */
    private static final int ENOUGH_TO_TELL = 20;
    /** The fewest pixels a second this phone's encoder did not keep up with: not tried again while this process runs. */
    private static volatile long tooMuch = Long.MAX_VALUE;
    /** This phone's encoder gave up when all it has was asked of it: it is asked for what it promises, as for an app's window. */
    private static volatile boolean modest;

    /** The room there is for the picture on the computer, in its pixels, and what there will be once the phone is turned. */
    private static final class Room {
        /** While the screen is held as it was, {@code rot}, or upside down from that. */
        final int w;
        final int h;
        /** A quarter turn from it: a window that is maximised does not turn with the phone. */
        final int turnedW;
        final int turnedH;
        final int rot;

        Room(JSONObject j, int rot) {
            w = clamp(j.optInt("w", 412), MIN_W, MAX_W);
            h = clamp(j.optInt("h", 892), MIN_H, MAX_H);
            turnedW = clamp(j.optInt("tw", h), MIN_W, MAX_W);
            turnedH = clamp(j.optInt("th", w), MIN_H, MAX_H);
            this.rot = j.optInt("rot", rot);
        }

        /**
         * The room a window opens with. The computer cannot know then how the
         * phone is held, and says no "rot": of the two the screen gets the one
         * that suits it better.
         */
        static Room first(JSONObject j, PhoneScreen s) {
            Room upright = new Room(j, s.rot);
            Room turned = new Room(j, s.rot + 1);
            return turned.picture(s).width > upright.picture(s).width ? turned : upright;
        }

        private boolean turned(PhoneScreen s) {
            return ((s.rot - rot) & 1) != 0;
        }

        /** The best picture of {@code s} for it. */
        ScreenSize picture(PhoneScreen s) {
            return ScreenSize.of(s.width, s.height, turned(s) ? turnedW : w, turned(s) ? turnedH : h);
        }
    }

    private final ScreenMirror mirror = new ScreenMirror();
    /** Where a turn of the phone is answered: neither its binder's thread nor the window's own waits for an encoder. */
    private final HandlerThread turning;
    private final Handler turns;
    private PhoneScreen.Watch watch;
    /** Which app is in front there, for the computer's game controls. */
    private final ScreenFront front;
    /** One at a time: the phone turned, the window resized, the computer back. */
    private final Object making = new Object();

    // under `making`
    /** The screen as the computer was last told of it. */
    private volatile PhoneScreen screen;
    private Room room;
    /** What the computer's screen can show a second. */
    private int asked = 60;
    private ScreenSize size;
    /** For how many seconds the encoder has not kept up ({@link #came}). */
    private volatile int behindFor;

    /** When the computer sent the phone its power key ({@link #watchDark}). */
    private volatile long powerKeyAt;
    // on `turns`
    /** The panel is dark for this window now: not while its computer is away, though the wish stays ({@link #dark}). */
    private boolean holding;
    /** Until then whoever pressed the phone's power button in the dark is waiting for its screen. */
    private long litUntil;
    /** Woken for that button, and not lit by us yet. */
    private boolean relight;
    private final Runnable darkness = this::watchDark;

    private long lookedAt;
    private long launcherLookedAt;
    /** What the launcher does for drags here, in {@link AppDrags}' words; null: not known. */
    private volatile String launcher;
    private volatile boolean launcherAsked;
    // the window's input thread's
    private int buttons;
    /** The press that woke the phone goes nowhere, until it is let go. */
    private boolean woke;
    private int wokeKey = -1;
    /** The same of a game controller's buttons, and of the fingers on a touch screen of the computer's. */
    private int padButtons;
    private boolean padWoke;
    private boolean fingers;
    private boolean fingersWoke;
    private long awakeAt;
    /** The computer wants the phone's own panel dark ({@link ScreenDark}). Changed only on {@link #turns}. */
    private volatile boolean dark;
    /** The computer has gone silent ({@link #silent}), and what that means here is done. */
    private volatile boolean quiet;

    AppScreen(AppServer server, LocalSocket sock, Wire wire, JSONObject open, int serial) {
        super(server, sock, wire, open, serial);
        turning = new HandlerThread("app-screen-" + serial, Process.THREAD_PRIORITY_DISPLAY);
        turning.start();
        turns = new Handler(turning.getLooper());
        front = new ScreenFront(server, this::sayFront);
    }

    @Override
    String pkg() {
        return "the phone's screen";
    }

    /** Not by the phone's own controller, which is this very screen. */
    @Override
    boolean playable() {
        return false;
    }

    @Override
    boolean trusted() {
        return true;
    }

    @Override
    Display shown() {
        return server.display(displayId);
    }

    /** The topmost task that shows: the keyboard follows it when the computer's window has it. A small picture over it never takes one. */
    @Override
    int topTask() {
        try {
            for (AppTasks.Task t : AppTasks.onDisplay(displayId)) {
                if (t.visible && t.mode != AppTasks.PINNED) return t.id;
            }
        } catch (Throwable t) {
            // the platform will not say: the keyboard stays where it is
        }
        return -1;
    }

    /** While a computer looks: with nobody there, the phone falls asleep as it always does. */
    @Override
    boolean keepsAwake() {
        return held() && !silent();
    }

    // ── opening, and coming back ──

    @Override
    void begin() throws Exception {
        long t0 = SystemClock.uptimeMillis();
        displayId = Display.DEFAULT_DISPLAY;
        input = new ScreenInput(server::clipboard);
        input.whenBarred(this::barred);
        if (!AppServer.phoneAwake()) wake("its window opens");
        ScreenDark.recover();
        watch = new PhoneScreen.Watch(() -> turns.post(this::look));
        synchronized (making) {
            cable = open.optBoolean("direct", false);
            asked = clamp(open.optInt("fps", 60), 10, 120);
            held(PhoneScreen.now());
            room = Room.first(open, screen);
            wire.json(screen.json());
            long t1 = SystemClock.uptimeMillis();
            try {
                picture(open);
            } catch (IOException | Refl.WmError e) {
                // The reason is for the log, the sentence for the person.
                AppServer.log("window " + serial + ": no picture of the phone's screen: " + e.getMessage());
                throw new IOException("This phone does not let its screen be shown.");
            }
            AppServer.log("window " + serial + ": the phone's screen, " + screen.width + "x" + screen.height + "/" + dpi
                    + ", turned " + screen.rot * 90 + " degrees, " + screen.rate + " Hz: " + said() + "; told in " + (t1 - t0)
                    + " ms, picture made in " + (SystemClock.uptimeMillis() - t1) + " ms");
        }
        server.watch(this);
        turns.postDelayed(this::settled, SETTLES_MS);
    }

    /**
     * What a drag and the computer's menu need of the phone, asked once the
     * first pictures are on their way: it wakes the launcher and takes the
     * phone's processor, which a slow phone's pictures then lack.
     */
    private void settled() {
        launcherAsked = true;
        accompanied();
    }

    /** The screen is held like this now: what the mouse's points are counted in, from here on. */
    private void held(PhoneScreen now) {
        screen = now;
        dpi = now.dpi;
        ((ScreenInput) input).screen(now.width, now.height);
    }

    /** The picture there is, for the log. */
    private String said() {
        return "a picture of " + width + "x" + height + (direct ? ", straight into the encoder" : ", paced")
                + ", up to " + fps + " a second";
    }

    @Override
    void comeBack(JSONObject req) throws Exception {
        synchronized (making) {
            cable = req.optBoolean("direct", cable);
            asked = clamp(req.optInt("fps", asked), 10, 120);
            held(PhoneScreen.now());
            room = new Room(req, screen.rot);
            wire.json(screen.json());
            try {
                picture(req);
            } catch (Refl.WmError e) {
                lost(e);
            }
        }
        turns.post(this::accompanied);
    }

    /** Nobody looks: nothing is drawn for them either. */
    @Override
    void left() {
        quiet = false;
        turns.post(() -> {
            if (away) alone();
        });
        synchronized (making) {
            if (!away) return;
            endStream();
            mirror.hide();
        }
    }

    /**
     * The computer has gone, or gone silent: the phone is its owner's again,
     * its panel lit, and the launcher's leave to draw over other apps given
     * back now, not once the window ends. The cable pulled, a Samsung ends this
     * whole process about 3 s later. On {@link #turns}.
     */
    private void alone() {
        holding = false;
        ScreenDark.leave(this);
        server.drags().unwatch(this);
    }

    /** The computer is there, or there again: what {@link #alone} undoes. On {@link #turns}. */
    private void accompanied() {
        if (closing || away) return;
        if (dark) darken();
        sayDark();
        if (!launcherAsked) return; // soon: settled
        server.drags().watch(this);
        // It may have closed meanwhile, or lost its computer, and asked for nothing more of the launcher's: then nor does this.
        if (closing || away) server.drags().unwatch(this);
        sayLauncher();
        front.again();
    }

    @Override
    String putAway() {
        if (watch != null) watch.stop();
        front.stop();
        turning.quit();
        ScreenDark.leave(this);
        if (AppServer.phoneAwake()) ScreenDark.recover();
        synchronized (making) {
            mirror.hide();
        }
        return "";
    }

    // ── the picture ──

    /**
     * The picture, for the screen's shape, the room and the way to the computer
     * as they are now, and its encoder. The one before goes only once the new
     * one is there, on a thread of its own: an encoder takes its time to stop,
     * and nobody should wait for that with nothing to look at. Under
     * {@link #making}.
     *
     * <p>On a cable the screen draws straight into the encoder, all of it and
     * as often as it is drawn, whatever the encoder promises: that is no guide.
     * A DOOGEE N55's says 54 pictures a second of its whole screen and makes
     * the 90 its panel shows. Whether it keeps up is seen from what comes out
     * ({@link #came}); one that does not gets the pictures it has time for,
     * paced, as over Wi-Fi.
     *
     * @param fresh what the computer asked as it opened the window or came
     *              back: the bitrate starts over. Null for a new size only.
     */
    private void picture(JSONObject fresh) throws IOException {
        ScreenSize at = room.picture(screen);
        boolean straight = cable && drawn(at) < tooMuch;
        // Straight into the encoder goes all that the panel shows, though the computer's may
        // show less often: what that shows is then the newest, and not one from before it.
        int rate = straight ? screen.rate : Math.min(asked, screen.rate);
        if (fresh == null && at.same(size) && straight == direct && rate == fps) {
            return; // nothing anyone would see
        }
        AppVideo before = video;
        endStream();
        size = at;
        width = at.width;
        height = at.height;
        fps = rate;
        direct = straight;
        behindFor = 0;
        if (fresh != null) startBudget(fresh);
        else newBudget();
        try {
            make();
        } catch (IOException | Refl.WmError e) {
            if (before == null) throw e;
            // A phone that has only one encoder at a time, or one mirror: the old one first, then.
            AppServer.log("window " + serial + ": " + e.getMessage() + " beside the one before; that one goes first");
            endStream();
            mirror.hide();
            video.close();
            before.close();
            before = null;
            make();
        }
        if (before != null) {
            Thread t = new Thread(before::close, "app-screen-" + serial + "-old");
            t.setDaemon(true);
            t.start();
        }
    }

    /** The pixels a second an encoder gets that the screen draws straight into. */
    private long drawn(ScreenSize s) {
        return (long) s.width * s.height * screen.rate;
    }

    @Override
    boolean eager() {
        return !modest;
    }

    @Override
    void came(int frames, double ageMs) {
        if (!direct || frames < ENOUGH_TO_TELL || ageMs <= BEHIND_MS) {
            behindFor = 0;
            return;
        }
        if (++behindFor != BEHIND_S) return;
        turns.post(() -> {
            synchronized (making) {
                if (closing || away || !direct || behindFor < BEHIND_S) return;
                tooMuch = Math.min(tooMuch, drawn(size));
                AppServer.log("window " + serial + ": the encoder does not keep up with " + width + "x" + height + ", " + screen.rate
                        + " a second (its pictures come out " + Math.round(ageMs) + " ms old): paced from here on");
                try {
                    picture(null);
                } catch (IOException | Refl.WmError e) {
                    lost(e);
                }
            }
        });
    }

    private void make() throws IOException {
        boolean straight = direct;
        video = AppVideo.open(String.valueOf(serial), width, height, direct, eager());
        newEncoder();
        if (!straight) drawInto(video.sink());
        else if (!direct) {
            // No encoder here takes the screen like that: the next size does not ask again.
            tooMuch = Math.min(tooMuch, drawn(size));
            fps = Math.min(asked, screen.rate);
        }
    }

    /**
     * An encoder may find out only with the first pictures that it was asked
     * for too much, and give up. The picture is made once more then, as an
     * app's window has it.
     */
    @Override
    void encoderStopped(Throwable why) {
        if (modest) {
            super.encoderStopped(why);
            return;
        }
        turns.post(() -> {
            synchronized (making) {
                if (closing || away) return;
                AppServer.log("window " + serial + ": the encoder stopped (" + why + "): asked for less from here on");
                modest = true;
                try {
                    size = null;
                    picture(null);
                } catch (IOException | Refl.WmError e) {
                    lost(e);
                }
            }
        });
    }

    @Override
    void drawInto(Surface surface) {
        mirror.show(screen, surface, width, height);
    }

    /** What the screen fills of the picture, and of a picture the encoder took only smaller. */
    @Override
    int[] content(AppVideo.Encoder e) {
        ScreenSize s = size;
        if (!e.scaled) return new int[]{s.shownWidth, s.shownHeight};
        return new int[]{s.shownWidth * e.width / e.srcWidth, s.shownHeight * e.height / e.srcHeight};
    }

    /** The window's size, or only how it wants its pictures: "direct" as {@code open} says it, for a computer that finds it cannot keep up. */
    @Override
    void resize(JSONObject j) throws IOException {
        synchronized (making) {
            cable = j.optBoolean("direct", cable);
            asked = clamp(j.optInt("fps", asked), 10, 120);
            room = new Room(j, screen.rot);
            try {
                picture(null);
            } catch (Refl.WmError e) {
                lost(e);
            }
        }
    }

    // ── the phone turned ──

    /** The screen may have changed: if it has, the computer hears of it, and the picture is made for the new shape. */
    private void look() {
        synchronized (making) {
            if (closing) return;
            PhoneScreen now;
            try {
                now = PhoneScreen.now();
            } catch (Refl.WmError e) {
                return; // asked again soon
            }
            if (now.same(screen)) return;
            long t0 = SystemClock.uptimeMillis();
            // At once: what the encoder still has is of the old shape, or of the new one squeezed into it.
            endStream();
            boolean resized = Math.min(now.width, now.height) != Math.min(screen.width, screen.height);
            held(now);
            // A phone that is folded shows another panel, by another name: a game
            // controller tied to the one before is made anew with its next report.
            if (resized) server.gamepads().ended(this);
            // A computer that is away hears of it when it is back.
            if (away) return;
            if (resized && launcherAsked && !quiet) server.drags().watch(this);
            try {
                wire.json(now.json());
                size = null;
                picture(null);
                AppServer.log("window " + serial + ": the phone's screen is " + now.width + "x" + now.height + " now, turned "
                        + now.rot * 90 + " degrees: " + said() + ", made in " + (SystemClock.uptimeMillis() - t0) + " ms");
            } catch (IOException | Refl.WmError e) {
                lost(e);
            }
        }
    }

    /** No picture where there was one: the window goes, and says why, unless it is the computer that went. */
    private void lost(Exception why) {
        if (closing || away) return;
        AppServer.log("window " + serial + ": no picture of the phone's screen any more: " + why.getMessage());
        // Not even that can be said: the connection has gone, which the window's own thread
        // finds out as well, and waits for the computer. It has its picture made when it is back.
        if (!state("failed", "The phone's screen could not be shown any longer.")) return;
        closeAll(null);
    }

    @Override
    boolean watchTick() {
        if (closing) return false;
        long now = SystemClock.uptimeMillis();
        if (now - lookedAt >= LOOK_EVERY_MS) {
            lookedAt = now;
            turns.post(this::look);
            if (launcherAsked && !away) front.hint();
        }
        if (!away && silent() != quiet) {
            quiet = !quiet;
            AppServer.log("window " + serial + ": the computer "
                    + (quiet ? "says nothing any more: the phone is left alone until it does" : "is there again"));
            if (quiet) {
                // What it held it cannot let go of: a finger left down would press for as long as this lasts.
                input.releaseAll();
                server.gamepads().rest(this);
            }
            turns.post(quiet ? this::alone : this::accompanied);
        }
        boolean without = launcher == null || AppDrags.OLD.equals(launcher) || AppDrags.MISSING.equals(launcher);
        if (launcherAsked && without && !away && now - launcherLookedAt >= LAUNCHER_EVERY_MS) {
            launcherLookedAt = now;
            server.drags().lookAgain(this);
        }
        return true;
    }

    // ── a phone that sleeps ──

    /**
     * What the computer's mouse and keyboard do on a sleeping phone is wake it,
     * and nothing else. A key for its sound or its power is a key still: those
     * work on a sleeping phone too.
     */
    @Override
    boolean takes(byte type, byte[] d) {
        switch (type) {
            case Wire.POINTER: {
                int now = d.length > 0 ? d[0] & 0xff : 0;
                boolean press = (now & ~buttons) != 0;
                buttons = now;
                if (press && !woke) woke = wokeByThis("a press");
                if (now == 0 && woke) {
                    woke = false;
                    return false;
                }
                return !woke;
            }
            case Wire.KEY: {
                if (d.length < 8) return false;
                boolean press = d[0] != 0;
                int code = Wire.u16(d, 2);
                if (code == wokeKey) {
                    if (!press) wokeKey = -1;
                    return false;
                }
                if (press && code == KeyEvent.KEYCODE_POWER) powerKeyAt = SystemClock.uptimeMillis();
                if (!press || worksAsleep(code) || !wokeByThis("a key")) return true;
                wokeKey = code;
                return false;
            }
            case Wire.GAMEPAD: {
                // Its buttons only: a stick that lies there is never quite still.
                int now = d.length < 3 ? 0 : (d[1] & 0xff) | (d[2] & 0xff) << 8;
                boolean press = (now & ~padButtons) != 0;
                padButtons = now;
                if (press && !padWoke) padWoke = wokeByThis("a game controller");
                if (!padWoke) return true;
                if (now == 0) padWoke = false;
                return false;
            }
            case Wire.TOUCH: {
                boolean now = d.length > 0 && d[0] != 0;
                if (now && !fingers) fingersWoke = wokeByThis("a press");
                fingers = now;
                if (!fingersWoke) return true;
                if (!now) fingersWoke = false;
                return false;
            }
            case Wire.TEXT:
                return !wokeByThis("a key");
            case Wire.SCROLL:
                return SystemClock.uptimeMillis() - awakeAt < ASK_AWAKE_MS || !wokeByThis("the wheel");
            default:
                return true;
        }
    }

    private static boolean worksAsleep(int code) {
        switch (code) {
            case KeyEvent.KEYCODE_POWER:
            case KeyEvent.KEYCODE_SLEEP:
            case KeyEvent.KEYCODE_WAKEUP:
            case KeyEvent.KEYCODE_VOLUME_UP:
            case KeyEvent.KEYCODE_VOLUME_DOWN:
            case KeyEvent.KEYCODE_VOLUME_MUTE:
                return true;
            default:
                return KeyEvent.isMediaSessionKey(code);
        }
    }

    /** The phone sleeps, and is being woken for {@code why}. */
    private boolean wokeByThis(String why) {
        if (AppServer.phoneAwake()) {
            awakeAt = SystemClock.uptimeMillis();
            return false;
        }
        wake(why);
        return true;
    }

    private void wake(String why) {
        // Its lock screen, if it has one, stays and shows.
        input.tap(KeyEvent.KEYCODE_WAKEUP);
        AppServer.log("window " + serial + ": the phone sleeps; woken for " + why);
    }

    // ── the computer's words for it ──

    @Override
    void more(String t, JSONObject j) throws IOException {
        switch (t) {
            case "wake":
                wokeByThis("its menu");
                break;
            case "panel":
                // A phone that sleeps is woken, and shows what it shows then.
                if (wokeByThis("its menu")) break;
                try {
                    PhoneScreen.panel(j.optString("what"));
                } catch (Refl.WmError e) {
                    AppServer.log("window " + serial + ": the phone keeps its notifications as they are (" + e.getMessage() + ")");
                }
                break;
            case "dark": {
                boolean want = j.optBoolean("on");
                turns.post(() -> {
                    if (want) {
                        // Android lights the panel as it wakes: only then is it ours to turn off.
                        if (wokeByThis("its menu")) SystemClock.sleep(WAKES_MS);
                        darken();
                    } else {
                        dark = false;
                        holding = false;
                        ScreenDark.leave(this);
                    }
                    sayDark();
                });
                break;
            }
            case "still":
                // A screen that stands still makes no picture an encoder could be asked for. A new
                // encoder gets all of the screen at once, and starts with a picture that needs no other.
                turns.post(() -> {
                    synchronized (making) {
                        if (closing || away) return;
                        try {
                            size = null;
                            picture(null);
                        } catch (IOException | Refl.WmError e) {
                            lost(e);
                        }
                    }
                });
                break;
            default:
        }
    }

    /** The app in front, for the computer's game controls: they are one app's. False: no computer heard it. On {@link ScreenFront}'s thread. */
    private boolean sayFront(String pkg, String label) {
        if (closing || away) return false;
        try {
            wire.json(new JSONObject().put("t", "front").put("pkg", pkg).put("label", label));
            return true;
        } catch (Exception ignored) {
            return false; // the computer has gone: it hears it when it is back
        }
    }

    /** The phone's own panel turned off, if the phone does that. On {@link #turns}. */
    private void darken() {
        dark = ScreenDark.want(this);
        holding = dark;
        // The window may have closed, or lost its computer, just before.
        if (closing || away) {
            holding = false;
            ScreenDark.leave(this);
        }
        if (dark) watchDark();
    }

    /**
     * Android takes the dark panel for lit, so a press of the phone's power
     * button puts the phone to sleep. Whoever pressed it wanted the screen back:
     * the phone is woken again at once, and one press is enough, as in
     * LinuxOnDroid's Screen off (PhoneHelper). Any other sleep is left alone, a
     * closed cover's or the computer's own key's, and so is every one while no
     * computer looks. On {@link #turns}.
     */
    private void watchDark() {
        turns.removeCallbacks(darkness);
        if (closing) return;
        long now = SystemClock.uptimeMillis();
        boolean awake = AppServer.phoneAwake();
        if (dark && !awake) {
            boolean button = keepsAwake() && now - powerKeyAt > POWER_KEY_MS && AppServer.sleptByButton();
            dark = false;
            holding = false;
            ScreenDark.sleeps(); // the panel is Android's again, which lights it as the phone wakes
            sayDark();
            if (button) litUntil = now + LIT_MS;
        } else if (holding && ScreenDark.over()) {
            dark = false;
            holding = false;
            ScreenDark.slept();
            sayDark();
        }
        if (now < litUntil) {
            if (!awake) {
                wake("its power button, pressed in the dark");
                relight = true;
            } else if (relight) {
                relight = false;
                ScreenDark.light();
            }
        }
        if (dark || now < litUntil) turns.postDelayed(darkness, DARK_LOOK_MS);
    }

    /** The phone's own panel, dark or not, and whether it can be: for the computer's menu. */
    private void sayDark() {
        if (closing || away) return;
        try {
            wire.json(new JSONObject().put("t", "dark").put("on", ScreenDark.on()).put("can", ScreenDark.can()));
        } catch (Exception ignored) {
            // the computer has gone: it hears it when it is back
        }
    }

    // ── drags, out of the phone's apps and into them (AppWindow, AppDrags) ──

    @Override
    void catcher(String state) {
        if (java.util.Objects.equals(state, launcher)) return;
        launcher = state;
        sayLauncher();
    }

    /**
     * What the launcher does for the drags here: a computer can bring one that
     * is too old up to date, and offer one to a phone that has none. Not said
     * while it is not known.
     */
    private void sayLauncher() {
        String state = launcher;
        if (state == null || closing || away) return;
        try {
            wire.json(new JSONObject().put("t", "launcher").put("state", state));
        } catch (Exception ignored) {
            // the computer has gone: it hears it when it is back
        }
    }

    /**
     * Not in the corner, which is the status bar's: below it, and below what a
     * notification that pops up covers, and above a keyboard. Counted from the
     * screen's shorter side, so it is the same point however the phone is held.
     */
    @Override
    int[] pixel() {
        int across = Math.min(screen.width, screen.height);
        return new int[]{across / 2, across * 45 / 100};
    }

    /**
     * Less than a long press. Where something else lies over the pixel (the
     * notifications, another app's own window), the press is held on that: one
     * taken back so soon does nothing there.
     */
    @Override
    long dropInStartMs() {
        return 350;
    }

    /**
     * On the app under that point. Not while the phone sleeps or shows its lock
     * screen, nor while the launcher's pixel, which the drag starts from, is
     * hidden: Android hides every app's overlays as long as one is on screen
     * that wants none, like Settings and Android's own file picker.
     */
    @Override
    Boolean dropIn(String batch, JSONArray files, int x, int y) {
        String why = wokeByThis("a drop") ? "it sleeps" : PhoneScreen.locked() ? "its lock screen is up"
                : AppDrags.shows(displayId) ? null : "the launcher's window for it does not show";
        if (why == null) return super.dropIn(batch, files, x, y);
        AppServer.log("window " + serial + ": no drop on the phone's screen: " + why);
        return null;
    }
}
