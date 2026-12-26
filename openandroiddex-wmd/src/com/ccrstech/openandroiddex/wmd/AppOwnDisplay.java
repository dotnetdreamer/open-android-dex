package com.ccrstech.openandroiddex.wmd;

import android.content.ComponentName;
import android.hardware.display.VirtualDisplay;
import android.net.LocalSocket;
import android.os.Build;
import android.os.SystemClock;
import android.view.Display;
import android.view.Surface;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.IOException;
import java.util.List;

/**
 * One app in one window on the computer: a display of its own, sized to the
 * window in the computer screen's pixels, the app started on it, its picture
 * encoded on the phone's hardware encoder — straight from the display on a
 * cable, paced to the link over Wi-Fi — and the window's mouse and keyboard put
 * into it (doc/apps-on-pc.md).
 *
 * <p>The display is made when the window opens and goes when it closes. Closing
 * it hands the app back to the phone — the display is let go without destroying
 * what is on it, and Android moves its tasks to the phone's own screen, behind
 * what is there, as Recents keeps them — unless the window asked for the app to
 * be closed with it. When the app itself goes (its last activity finished), the
 * window is told, and closes.
 *
 * <p>While the computer's connection is away the app stays on its display. It is
 * handed back if the computer does not come back in time, or the window ends if
 * the app is opened on the phone meanwhile.
 */
final class AppOwnDisplay extends AppWindow {

    /**
     * How often the display's tasks are looked at — what closes a window whose
     * app has gone: often ({@link #WATCH_MS}) for a moment after the window
     * opened or was used (an app goes when someone presses Back, or its own
     * close), seldom otherwise. Each look is a binder call that unpacks every
     * task's configuration; at 400 ms all the time it was the largest part of an
     * idle window's cost on a Galaxy A13 (4.9 % of a core against scrcpy's 2.3 %).
     */
    private static final long WATCH_IDLE_MS = 2000;
    private static final long WATCH_BUSY_FOR_MS = 4000;
    /** A display empty for this long, after it had the app, means the app has gone. */
    private static final long GONE_AFTER_MS = 900;
    /** A launch that has put nothing on the display after this long went somewhere else. */
    private static final long NEVER_CAME_MS = 12_000;
    /** A notification's own intent that has not put its app on the window's display by now went elsewhere, or nowhere. */
    private static final long NOTIFICATION_ARRIVES_MS = 1500;
    /**
     * How long the app of a closed window is given to stop before it goes back
     * to the phone as it is. An app at rest takes a quarter of a second; one
     * that is starting answers when it has started, Chrome after 3.9 s on a
     * Galaxy A13.
     */
    static final long STOP_MS = 5000;

    private VirtualDisplay display;
    private String pkg;
    private ComponentName component;
    /** The X window this window shows, for one of the phone's Linux apps; 0 for an Android app. */
    private int xid;
    /** Whether the phone made the display trusted: said again to a computer that comes back. */
    private volatile boolean trusted;
    /** What the window wants done with the app when it closes: "phone" hands it back, "close" ends it. */
    private volatile String onClose = "phone";

    // the task watcher's
    private boolean hadTask;
    private long emptySince;
    private int topTask = -1;
    private int lastOrientation = Integer.MIN_VALUE;
    private int lastColor;
    private String lastTop = "";
    private long watchedAt;

    AppOwnDisplay(AppServer server, LocalSocket sock, Wire wire, JSONObject open, int serial) {
        super(server, sock, wire, open, serial);
    }

    /** The app in the window. */
    @Override
    String pkg() {
        return pkg;
    }

    /** A Linux app's window is not: the phone's Linux, which no game controller plays. */
    @Override
    boolean playable() {
        return xid == 0;
    }

    @Override
    boolean trusted() {
        return trusted;
    }

    @Override
    Display shown() {
        VirtualDisplay d = display;
        return d == null ? null : d.getDisplay();
    }

    @Override
    int topTask() {
        return topTask;
    }

    @Override
    void drawInto(Surface surface) {
        if (display != null) display.setSurface(surface);
    }

    /** The display's own size, whatever the encoder padded it to; all of it, where the encoder took it only smaller. */
    @Override
    int[] content(AppVideo.Encoder e) {
        return new int[]{e.scaled ? e.width : e.srcWidth, e.scaled ? e.height : e.srcHeight};
    }

    @Override
    boolean takes(byte type, byte[] d) {
        // Not for a mouse that only passes over: it would light the phone's screen.
        if (type != Wire.POINTER || d.length > 0 && d[0] != 0) server.awakeForUse();
        return true;
    }

    // ── opening ──

    @Override
    void begin() throws Exception {
        xid = open.optInt("linux", 0);
        if (xid != 0) {
            pkg = "linux:0x" + Integer.toHexString(xid);
        } else {
            pkg = open.optString("pkg");
            if (pkg.isEmpty()) throw new IOException("no app named");
            component = server.catalog().component(pkg, open.optString("activity"));
            if (component == null) throw new IOException(pkg + " has nothing to open");
        }
        width = even(clamp(open.optInt("w", 412), MIN_W, MAX_W));
        height = even(clamp(open.optInt("h", 892), MIN_H, MAX_H));
        dpi = clamp(open.optInt("dpi", 160), 72, 960);
        fps = clamp(open.optInt("fps", 60), 10, 120);
        cable = direct = open.optBoolean("direct", false);
        startBudget(open);
        if ("close".equals(open.optString("onClose"))) onClose = "close";

        long t0 = SystemClock.uptimeMillis();
        // Before the encoder too: nothing of a window is made on a phone about to wake.
        server.awakeToOpen();
        video = AppVideo.open(String.valueOf(serial), width, height, direct, false);
        boolean[] madeTrusted = new boolean[1];
        display = server.createDisplay(width, height, dpi, video.sink(), madeTrusted);
        trusted = madeTrusted[0];
        displayId = display.getDisplay().getDisplayId();
        input = new AppInput(displayId, server::clipboard);
        input.whenBarred(this::barred);
        server.hideIme(displayId);
        server.keepShape(displayId);
        long t1 = SystemClock.uptimeMillis();
        // The app first: it takes far longer to draw than the encoder takes to make.
        // Opened from one of its notifications, by that notification's own
        // intent: the conversation it is about, not the app's front screen.
        String notif = open.optString("notif", "");
        AppNotifications notifications = xid == 0 && !notif.isEmpty() ? server.notifications() : null;
        String how;
        // Straight onto the window's display only where Android takes the app's
        // own intent there from the shell: a trusted display — an untrusted one
        // (Android 12's shell can make no other) takes no activity another app
        // asks onto it — on Android 16, whose "allow always" lends the intent the
        // shell's leave to start an activity from the background. Before it,
        // with the app nowhere on screen, the start is blocked (13, and 15 with
        // "allowed") — and 15 still moves a task the app has to the display,
        // empty of the conversation, which would pass for it having arrived.
        boolean straight = trusted && Build.VERSION.SDK_INT >= 36;
        if (notifications != null && straight && notifications.launch(notif, pkg, displayId)
                && arrives(displayId, pkg, NOTIFICATION_ARRIVES_MS)) {
            how = "its notification";
        } else {
            // Else the app is started in the window as any app is, and then its
            // notification's intent fired with no display: on screen now, the app
            // may start an activity, and that one joins its task — in the window.
            // (An app that kept the conversation in its task on the phone's own
            // screen is brought over with it, the notification gone with the tap.)
            how = xid != 0 ? AppTasks.startLinuxWindow(xid, displayId) : AppTasks.start(component, displayId);
            if (notifications != null && notifications.after(notif)) how += ", then its notification";
        }
        long t2 = SystemClock.uptimeMillis();
        sayDisplay();
        newEncoder();
        long t3 = SystemClock.uptimeMillis();
        AppServer.log("window " + serial + ": " + (xid != 0 ? pkg : component.flattenToShortString()) + " on display " + displayId
                + " (" + width + "x" + height + "/" + dpi + (trusted ? ", trusted" : ", untrusted")
                + (direct ? ", straight into the encoder" : ", paced")
                + "): display " + (t1 - t0) + " ms, launch " + (t2 - t1) + " ms by " + how
                + ", encoder " + (t3 - t2) + " ms");
        server.watch(this);
        // Drags its app lets go of, heard by the launcher's pixel there: an Android app's only.
        if (xid == 0) server.drags().watch(this);
    }

    /**
     * {@code pkg}'s own task on the window's display within {@code ms} — not
     * just anything: Android 13 puts a launcher's secondary home on a new
     * display, which an intent that never started would be taken for.
     */
    private static boolean arrives(int displayId, String pkg, long ms) {
        long until = SystemClock.uptimeMillis() + ms;
        do {
            try {
                for (AppTasks.Task t : AppTasks.onDisplay(displayId)) {
                    if (pkg.equals(t.pkg)) return true;
                }
            } catch (Throwable t) {
                return true; // the platform will not say: the watcher decides, as for any window
            }
            SystemClock.sleep(50);
        } while (SystemClock.uptimeMillis() < until);
        return false;
    }

    /** The window's display, and the app's name, to the computer. */
    private void sayDisplay() throws IOException {
        JSONObject d = new JSONObject();
        try {
            d.put("t", "display").put("id", displayId).put("w", width).put("h", height).put("dpi", dpi)
                    .put("trusted", trusted);
            if (xid == 0) d.put("label", server.catalog().label(pkg));
        } catch (org.json.JSONException e) {
            throw new IOException(e);
        }
        wire.json(d);
    }

    /** The same display and app, at the size the window has now, and the way the computer reaches the phone now. */
    @Override
    void comeBack(JSONObject req) throws Exception {
        sayDisplay();
        int nw = even(clamp(req.optInt("w", width), MIN_W, MAX_W));
        int nh = even(clamp(req.optInt("h", height), MIN_H, MAX_H));
        int nd = clamp(req.optInt("dpi", dpi), 72, 960);
        boolean wantDirect = req.optBoolean("direct", direct);
        cable = wantDirect;
        synchronized (this) {
            // On a cable the display draws straight into the encoder; over Wi-Fi through the texture, paced.
            AppVideo old2 = null;
            if (wantDirect != direct) {
                old2 = video;
                video = AppVideo.open(String.valueOf(serial), nw, nh, wantDirect, false);
                direct = wantDirect;
                if (!direct) display.setSurface(video.sink());
            } else if (nw != width || nh != height) {
                video.resize(nw, nh);
            }
            if (nw != width || nh != height || nd != dpi) display.resize(nw, nh, nd);
            width = nw;
            height = nh;
            dpi = nd;
            startBudget(req);
            newEncoder();
            if (old2 != null) old2.close();
        }
    }

    // ── closing ──

    @Override
    void closeAsked(JSONObject j) {
        if (xid != 0 && "ask".equals(j.optString("app"))) {
            // A Linux window's ✕: its app is asked, and may ask about unsaved
            // work first; the window goes when the X window does.
            server.linuxClose(xid);
            return;
        }
        // The window is closing: what becomes of the app. The socket's end follows.
        onClose = "close".equals(j.optString("app")) ? "close" : "phone";
        closeAll(null);
    }

    @Override
    String putAway() {
        if (display != null && xid != 0) {
            // A Linux window's task belongs on no phone screen: it goes, and its
            // app is asked to close the window — which it may keep, for unsaved
            // work, and then the computer is told it is back.
            try {
                for (AppTasks.Task t : AppTasks.onDisplay(displayId)) AppTasks.remove(t.id);
            } catch (Throwable t) {
                AppServer.log("window " + serial + ": could not end the Linux window's task (" + t + ")");
            }
            release();
        } else if (display != null) {
            if ("close".equals(onClose)) {
                try {
                    for (AppTasks.Task t : AppTasks.onDisplay(displayId)) AppTasks.remove(t.id);
                } catch (Throwable t) {
                    AppServer.log("window " + serial + ": could not close the app (" + t + ")");
                }
                release();
            } else {
                handBack();
            }
        }
        return xid != 0 ? ", its app asked to close it" : "close".equals(onClose) ? ", the app with it" : ", the app back on the phone";
    }

    private void release() {
        try {
            display.release();
        } catch (Throwable ignored) {
        }
    }

    /**
     * Let the display go with the app still on it, and put the app back on the
     * phone — behind what the phone shows. A display let go without
     * DESTROY_CONTENT_ON_REMOVAL moves its tasks to the phone's own screen ON
     * TOP (seen on a Galaxy A13, Android 12: the Clock opened over Chrome), so
     * each one is sent to the back as soon as it lands, and if that is refused
     * what the phone showed before is brought back over it.
     *
     * <p>Stopped first, and hidden as it moves. Landing on top in the open, the
     * app is started there for an instant, and an app that restarts itself for a
     * new size begins that restart and is stopped in the middle of it: Chrome,
     * between a tablet's width and a phone's, on the same A13. The next window
     * restarted it again, and it never drew: black, till Chrome was ended. One
     * still busy starting has not heard that it is hidden, and restarts itself
     * the same way. A stopped and hidden task moves asleep, as the window left
     * it, and its next window has nothing to restart.
     */
    private void handBack() {
        letItStop();
        List<Object> ours = new java.util.ArrayList<>();
        java.util.Set<Integer> ourIds = new java.util.HashSet<>();
        int phoneTop = -1;
        try {
            for (Wm.TaskRec t : Wm.tasksOnDisplay(displayId)) {
                ours.add(t.token);
                ourIds.add(t.taskId);
            }
            for (Wm.TaskRec t : Wm.tasksOnDisplay(0)) {
                if (t.visible) {
                    phoneTop = t.taskId;
                    break;
                }
            }
        } catch (Throwable ignored) {
            // Android 11 and older: no root tasks to ask about
            handBackByFocus();
            return;
        }
        boolean hidden = !ours.isEmpty() && hide(ours, true, false);
        release();
        if (ours.isEmpty()) return;
        // The tasks move when WindowManager gets to the display's removal, after
        // release() has returned: sent back before they land, they land on top
        // anyway (one close in twelve on the Android 16 emulator).
        waitUntilOnPhone(ourIds, 2000);
        // Behind and out of hiding in one transaction, so nothing is seen of it. If
        // that is refused, at least out of hiding: a task left hidden would not
        // show when the person opens the app on the phone.
        if (!hide(ours, false, true) && hidden) hide(ours, false, false);
        if (phoneTop < 0) return;
        try {
            List<Wm.TaskRec> now = Wm.tasksOnDisplay(0);
            if (!now.isEmpty() && now.get(0).taskId != phoneTop && ourIds.contains(now.get(0).taskId)) {
                AppTasks.focus(phoneTop);
            }
        } catch (Throwable t) {
            AppServer.log("window " + serial + ": could not put the phone's screen back (" + t + ")");
        }
    }

    /**
     * The app on the window's display brought to a stop, as when a phone's own
     * screen goes off: with nothing to draw into, a display is off to Android.
     * Returns once the app says it has stopped, or has left for another window
     * or the phone, or has been given {@link #STOP_MS}.
     */
    private void letItStop() {
        long until = SystemClock.uptimeMillis() + STOP_MS;
        try {
            display.setSurface(null);
            while (SystemClock.uptimeMillis() < until) {
                java.util.Set<Integer> here = new java.util.HashSet<>();
                for (AppTasks.Task t : AppTasks.onDisplay(displayId)) here.add(t.id);
                if (here.isEmpty() || !AppTasks.yetToStop(here)) return;
                SystemClock.sleep(50);
            }
            AppServer.log("window " + serial + ": " + pkg + " has not stopped after " + STOP_MS + " ms, handed back as it is");
        } catch (Throwable t) {
            AppServer.log("window " + serial + ": could not stop the app first (" + t + ")");
        }
    }

    /**
     * Hide {@code tasks}, or show them again, and with {@code behind} send them
     * under everything else on their display: one transaction.
     *
     * @return whether the phone took it
     */
    private boolean hide(List<Object> tasks, boolean hidden, boolean behind) {
        try {
            Object wct = Wm.newTransaction();
            for (Object token : tasks) {
                if (behind) Wm.reorder(wct, token, false);
                Wm.setHidden(wct, token, hidden);
            }
            Wm.applyTransaction(wct);
            return true;
        } catch (Throwable t) {
            AppServer.log("window " + serial + ": could not " + (hidden ? "hide the app" : behind ? "send the app behind" : "show the app again")
                    + " (" + t + ")");
            return false;
        }
    }

    /**
     * {@link #handBack} on Android 11 and older, where a task cannot be sent
     * behind: what the phone showed before is brought back over the app once it
     * has landed. Left where Android put it, the app of a closed window stayed
     * in front on the phone (a Redmi 9A, Android 11).
     */
    private void handBackByFocus() {
        int phoneTop = -1;
        java.util.Set<Integer> ourIds = new java.util.HashSet<>();
        try {
            for (AppTasks.Task t : AppTasks.onDisplay(displayId)) ourIds.add(t.id);
            for (AppTasks.Task t : AppTasks.onDisplay(0)) {
                if (t.visible) {
                    phoneTop = t.id;
                    break;
                }
            }
        } catch (Throwable t) {
            AppServer.log("window " + serial + ": cannot tell what the phone shows (" + t + ")");
        }
        release();
        if (phoneTop < 0 || ourIds.isEmpty()) return;
        long until = SystemClock.uptimeMillis() + 2000;
        try {
            while (SystemClock.uptimeMillis() < until) {
                List<AppTasks.Task> now = AppTasks.onDisplay(0);
                if (!now.isEmpty() && ourIds.contains(now.get(0).id)) {
                    AppTasks.focus(phoneTop);
                    return;
                }
                SystemClock.sleep(15);
            }
        } catch (Throwable t) {
            AppServer.log("window " + serial + ": could not put the phone's screen back (" + t + ")");
        }
    }

    /** Until one of {@code ids} is on the phone's own screen, or {@code ms} have passed. */
    private static void waitUntilOnPhone(java.util.Set<Integer> ids, long ms) {
        long until = SystemClock.uptimeMillis() + ms;
        while (SystemClock.uptimeMillis() < until) {
            try {
                for (Wm.TaskRec t : Wm.tasksOnDisplay(0)) {
                    if (ids.contains(t.taskId)) return;
                }
            } catch (Throwable t) {
                return;
            }
            SystemClock.sleep(15);
        }
    }

    // ── its size ──

    @Override
    void resize(JSONObject asked) throws IOException {
        resize(even(clamp(asked.optInt("w", width), MIN_W, MAX_W)), even(clamp(asked.optInt("h", height), MIN_H, MAX_H)),
                clamp(asked.optInt("dpi", dpi), 72, 960));
    }

    /** The window is {@code w}x{@code h} pixels at {@code newDpi} now, and so is the display. */
    private synchronized void resize(int w, int h, int newDpi) throws IOException {
        if (w == width && h == height && newDpi == dpi) return;
        boolean sized = w != width || h != height;
        if (sized) video.resize(w, h);
        display.resize(w, h, newDpi);
        width = w;
        height = h;
        dpi = newDpi;
        if (!sized) return;
        // More pixels, more bits.
        newBudget();
        newEncoder();
    }

    // ── the task watcher (the server's timer thread) ──

    /** Look at what is on the display now. False once the window should go. */
    @Override
    boolean watchTick() {
        if (closing || displayId < 0) return false;
        long since = SystemClock.uptimeMillis();
        long every = !hadTask || since - inputAt < WATCH_BUSY_FOR_MS || emptySince != 0 ? WATCH_MS : WATCH_IDLE_MS;
        if (since - watchedAt < every) return true;
        watchedAt = since;
        List<AppTasks.Task> tasks;
        try {
            tasks = AppTasks.onDisplay(displayId);
        } catch (Throwable t) {
            return true; // asked again next tick
        }
        long now = SystemClock.uptimeMillis();
        if (!tasks.isEmpty()) {
            hadTask = true;
            emptySince = 0;
            AppTasks.Task top = tasks.get(0);
            topTask = top.id;
            if (top.orientation != lastOrientation || top.color != lastColor || !top.pkg.equals(lastTop)) {
                lastOrientation = top.orientation;
                lastColor = top.color;
                lastTop = top.pkg;
                JSONObject j = new JSONObject();
                try {
                    j.put("t", "task").put("task", top.id).put("pkg", top.pkg)
                            .put("orientation", top.orientation).put("color", top.color);
                    if (top.label != null) j.put("label", top.label);
                    wire.json(j);
                } catch (Exception ignored) {
                }
            }
            return true;
        }
        if (hadTask) {
            if (emptySince == 0) {
                emptySince = now;
            } else if (now - emptySince >= GONE_AFTER_MS) {
                // While away, the app leaving is its owner opening it on the phone:
                // a computer that comes back must not take it from their hand.
                if (away) endedAway = true;
                AppServer.log("window " + serial + ": " + pkg + (away ? " was opened on the phone while the computer was away" : " closed itself"));
                state("closed", null);
                closeAll(null);
                return false;
            }
        } else if (now - openedAt >= NEVER_CAME_MS) {
            AppServer.log("window " + serial + ": " + pkg + " never came onto its display");
            state("failed", "This app wouldn't open in a window — it may only run on the phone's own screen.");
            closeAll(null);
            return false;
        }
        return true;
    }

    // ── a drop in ──

    /** Not into a Linux app: its window is one picture to Android, with nothing in it that takes a drop. */
    @Override
    Boolean dropIn(String batch, JSONArray files, int x, int y) {
        return xid != 0 ? null : super.dropIn(batch, files, x, y);
    }
}
