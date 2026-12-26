package com.ccrstech.openandroiddex.wmd;

import org.json.JSONArray;
import org.json.JSONObject;

import java.util.HashSet;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/**
 * Drags carried out of the computer's windows onto the computer
 * (doc/apps-on-pc.md, "Dragging out"): the server's half.
 *
 * <p>The window that hears a drag on an app window's display is the
 * launcher's (PcDrags): one pixel at its top left, which this process — no
 * app — could not have. It is asked for as a window opens and let go of as it
 * closes, and what the drags there do — started, dropped on it, ended — comes
 * here on one call to the launcher that waits until something happens, as
 * Linux's windows do (AppServer.pumpLinux). Each goes to its window
 * ({@link AppWindow#dragEvent}), which tells the computer, and which drops a
 * drag on the pixel when the computer's pointer leaves the window with one.
 *
 * <p>A launcher from before this, or a phone before Android 12, has no such
 * window: dragging out simply does not happen — the windows work as they did.
 * It is asked again as the next window opens: the desktop, or the phone's
 * touchpad, may have brought the launcher up to date meanwhile. A window that
 * wants to know sooner asks for that ({@link #lookAgain}).
 *
 * <p>Android 17 hides every other app's activities on a display that shows a
 * presentation, which the launcher's pixel was: the window's own app was never
 * shown while the launcher had no activity on screen. There the pixel is an
 * overlay, so the launcher is let draw over others while windows are open
 * ({@link LauncherOverlay}) — and a launcher from before that, which would put
 * a presentation there, is asked for no pixel at all ({@code drag.caps}).
 *
 * <p>The phone's own screen ({@link AppScreen}) wants the pixel somewhere else
 * than in the corner, which is the status bar's ({@link AppWindow#pixel}), and
 * as an overlay on every Android. A launcher that cannot do that is asked for
 * none there. And another server may show that screen too, for another computer:
 * the launcher tells the two apart by the name each gives itself, and each says
 * how far it has heard.
 */
final class AppDrags {

    /** How long a call to the launcher waits for a drag to do something. */
    private static final long WAIT_MS = 10_000;
    /** Android 17, by number: the first that hides the apps under a presentation. */
    private static final int OVERLAY_FROM = 37;
    /** What the pixels are, to the launcher's overlay app-op they need from Android 17 — and a drop in's press, on any (AppWindow.dropIn). */
    static final String OVERLAY_NEED = "the drag catchers";
    /** What the launcher does for drags in a window ({@link AppWindow#catcher}), in the words "Send" has for it (AppSend.launcher). */
    static final String READY = "ready";
    static final String OLD = "old";
    static final String MISSING = "missing";
    /** Another launcher would change nothing: this phone is what cannot. */
    static final String CANNOT = "cannot";
    /** This server, to the launcher. */
    private static final String BY = String.valueOf(android.os.Process.myPid());

    private final Map<Integer, AppWindow> byDisplay = new ConcurrentHashMap<>();
    /** Displays the launcher would put no window on: not asked again. */
    private final Set<Integer> refusedOn = java.util.Collections.newSetFromMap(new ConcurrentHashMap<>());
    /** One thing at a time asked of the launcher, off the windows' threads: its first call may start its process. */
    private final ExecutorService asking = Executors.newSingleThreadExecutor(r -> {
        Thread t = new Thread(r, "apps-drags-ask");
        t.setDaemon(true);
        return t;
    });
    /** Why the launcher could not catch a drag at all when last asked: too old for it, or the phone too. */
    private volatile String unsupported;
    private boolean polling;
    /** When the launcher that was asked last was put on the phone; 0: there was none, below 0: it did not answer. On {@link #asking}. */
    private volatile long askedOf;

    /** {@code w} has its display, or its pixel's place there has changed: drags there are heard from now on. */
    void watch(AppWindow w) {
        int display = w.displayId;
        if (display < 0) return;
        byDisplay.put(display, w);
        later(() -> ask(display, true));
    }

    /** {@code w}'s display is going: its window there goes with it. */
    void unwatch(AppWindow w) {
        int display = w.displayId;
        if (!byDisplay.remove(display, w)) return;
        refusedOn.remove(display);
        boolean asked = unsupported == null;
        later(() -> {
            // Not known: as if a desktop were up, whose taskbar keeps the app-op.
            boolean desktop = true;
            if (asked) {
                try {
                    JSONObject r = Providers.call(AppServer.LINUX_PROVIDER, "drag.unwatch", new JSONObject().put("display", display)
                            .put("by", BY));
                    desktop = r.optBoolean("desktop", true);
                } catch (Exception ignored) {
                    // the display, and the window with it, are going anyway
                }
            }
            if (byDisplay.isEmpty()) LauncherOverlay.release(OVERLAY_NEED, desktop);
        });
    }

    /** As the server starts: the launcher's leave to draw over other apps is taken back, if one that was killed left it given. */
    void recover() {
        later(() -> LauncherOverlay.recover(() -> {
            try {
                return Providers.call(AppServer.LINUX_PROVIDER, "drag.unwatch", new JSONObject().put("display", -1).put("by", BY))
                        .optBoolean("desktop", true);
            } catch (Exception e) {
                return true; // not known: as if one were up, and the next server asks again
            }
        }));
    }

    /** The launcher could do nothing for {@code w}: asks it, if the phone has another one by now, or if it did not answer. */
    void lookAgain(AppWindow w) {
        later(() -> {
            long there = installed();
            if (there == 0 || there == askedOf) return;
            refusedOn.remove(w.displayId);
            ask(w.displayId, true);
        });
    }

    /** When the launcher on the phone was put there, or updated last; 0 without one. */
    private static long installed() {
        try {
            return PhoneContext.get().getPackageManager().getPackageInfo(WmDaemon.LAUNCHER, 0).lastUpdateTime;
        } catch (android.content.pm.PackageManager.NameNotFoundException e) {
            return 0;
        }
    }

    /**
     * The server is stopping: what its windows' ends asked of the launcher —
     * their pixels down, the overlay app-op back — is done before it goes.
     */
    void stopping() {
        asking.shutdown();
        try {
            asking.awaitTermination(3, java.util.concurrent.TimeUnit.SECONDS);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
    }

    /** {@code r} on the asking thread, unless the server has stopped asking. */
    private void later(Runnable r) {
        try {
            asking.execute(r);
        } catch (java.util.concurrent.RejectedExecutionException ignored) {
            // stopping: its windows are going with it
        }
    }

    /** Asks for the launcher's window on {@code display}; a window just opened asks even where the last one could not. */
    private void ask(int display, boolean opened) {
        AppWindow w = byDisplay.get(display);
        if ((unsupported != null && !opened) || w == null || refusedOn.contains(display)) return;
        int[] at = w.pixel();
        boolean corner = at[0] == 0 && at[1] == 0;
        try {
            askedOf = installed();
            if (!corner && android.os.Build.VERSION.SDK_INT < 31) {
                refused(w, "it needs Android 12", CANNOT);
                return;
            }
            if (!corner || android.os.Build.VERSION.SDK_INT >= OVERLAY_FROM) {
                // A launcher from before Android 17's rule puts a presentation
                // there, and the window's own app is never shown: none asked of
                // it. Asked each time, as an update may have come meanwhile.
                JSONObject caps = Providers.call(AppServer.LINUX_PROVIDER, "drag.caps", null);
                if (corner && (!caps.optBoolean("ok") || !caps.has("overlayFrom"))) {
                    cannot("the launcher is from before Android 17, whose rule its window would break",
                            "nothing can be dragged out of the windows here until the launcher is updated");
                    w.catcher(OLD);
                    return;
                }
                if (!corner && !caps.optBoolean("anywhere")) {
                    refused(w, "the launcher puts it in the corner only, until it is updated", OLD);
                    return;
                }
                if (!LauncherOverlay.need(OVERLAY_NEED)) {
                    refused(w, "the launcher may not draw over other apps", CANNOT);
                    return;
                }
            }
            JSONObject r = Providers.call(AppServer.LINUX_PROVIDER, "drag.watch", new JSONObject().put("display", display)
                    .put("x", at[0]).put("y", at[1]).put("by", BY));
            if (r.optBoolean("ok")) {
                unsupported = null;
                w.catcher(READY);
                poll(r.optLong("n", -1));
                return;
            }
            String why = r.optString("message");
            if (why.startsWith("no method") || why.contains("needs Android")) {
                cannot(why, "nothing can be dragged out of the windows here");
                w.catcher(why.startsWith("no method") ? OLD : CANNOT);
            } else {
                refused(w, why, CANNOT);
            }
        } catch (Exception e) {
            cannot(String.valueOf(e), "no launcher to catch them");
            unanswered(w);
        }
    }

    /** The launcher did not answer: because there is none, or one from before all this, or one that has no time now. */
    private void unanswered(AppWindow w) {
        askedOf = installed();
        if (askedOf == 0) {
            w.catcher(MISSING);
        } else if (PhoneContext.get().getPackageManager().resolveContentProvider(AppServer.LINUX_PROVIDER, 0) == null) {
            w.catcher(OLD);
        } else {
            askedOf = -1;
            w.catcher(null);
        }
    }

    /** No pixel on {@code w}'s display, for {@code why}. */
    private void refused(AppWindow w, String why, String state) {
        refusedOn.add(w.displayId);
        AppServer.log("drags: no window to catch them on display " + w.displayId + " (" + why + ")");
        w.catcher(state);
    }

    /**
     * Whether the launcher's pixel on {@code display} shows, by the window
     * manager's word, which knows it by the name PcDrags gives it: an app that
     * hides overlays hides it, and says so to nobody.
     */
    static boolean shows(int display) {
        for (String window : AppTasks.exec(5, "dumpsys", "window", "Open Android DeX drop").split("Window #")) {
            if (!window.contains("mDisplayId=" + display + " ")) continue;
            // An Android that words it another way says at least that a window without a surface has none.
            if (window.contains(window.contains("isVisible=") ? "isVisible=true" : "mHasSurface=true")) return true;
        }
        return false;
    }

    /** The launcher cannot catch a drag: said once, not again for each window that opens. */
    private void cannot(String why, String saying) {
        if (!why.equals(unsupported)) AppServer.log("drags: " + saying + " (" + why + ")");
        unsupported = why;
    }

    /**
     * What the drags on every watched display do, until none is watched.
     *
     * @param from the number of the launcher's event before the first one to
     *             hear; below 0 with a launcher that does not number them.
     */
    private synchronized void poll(long from) {
        if (polling) return;
        polling = true;
        Thread t = new Thread(() -> {
            long heard = from;
            int failures = 0;
            while (!byDisplay.isEmpty()) {
                JSONObject r;
                try {
                    JSONObject ask = new JSONObject().put("wait", WAIT_MS).put("displays", new JSONArray(byDisplay.keySet())).put("by", BY);
                    if (heard >= 0) ask.put("after", heard);
                    r = Providers.call(AppServer.LINUX_PROVIDER, "drag.events", ask);
                    heard = r.optLong("n", -1);
                    failures = 0;
                } catch (Exception e) {
                    if (++failures >= 5) {
                        AppServer.log("drags: the launcher stopped answering (" + e + ")");
                        for (AppWindow w : byDisplay.values()) unanswered(w);
                        break;
                    }
                    android.os.SystemClock.sleep(1000);
                    continue;
                }
                JSONArray events = r.optJSONArray("events");
                for (int i = 0; events != null && i < events.length(); i++) {
                    JSONObject e = events.optJSONObject(i);
                    AppWindow w = e == null ? null : byDisplay.get(e.optInt("display", -1));
                    if (w != null) w.dragEvent(e);
                }
                // A launcher whose process was ended has no windows any more: each
                // asked for again — and a drag it was hearing will never be said to end.
                JSONArray watching = r.optJSONArray("watching");
                if (watching != null) {
                    Set<Integer> has = new HashSet<>();
                    for (int i = 0; i < watching.length(); i++) has.add(watching.optInt(i));
                    for (Map.Entry<Integer, AppWindow> e : byDisplay.entrySet()) {
                        int d = e.getKey();
                        if (has.contains(d) || refusedOn.contains(d)) continue;
                        e.getValue().dragLost();
                        later(() -> ask(d, false));
                    }
                }
            }
            synchronized (AppDrags.this) {
                polling = false;
            }
            // A window that opened as this ended.
            if (!byDisplay.isEmpty() && failures == 0) poll(heard);
        }, "apps-drags");
        t.setDaemon(true);
        t.start();
    }
}
