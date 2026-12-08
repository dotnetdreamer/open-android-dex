package com.ccrstech.openandroiddex.launcher;

import android.accessibilityservice.AccessibilityService;
import android.accessibilityservice.AccessibilityServiceInfo;

import android.content.ComponentName;
import android.content.pm.PackageManager;
import android.content.res.ColorStateList;
import android.graphics.PixelFormat;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.StateListDrawable;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.util.Log;
import android.util.SparseArray;
import android.util.TypedValue;
import android.view.Display;
import android.view.Gravity;
import android.view.SurfaceControl;
import android.view.SurfaceControlViewHost;
import android.view.View;
import android.view.WindowManager;
import android.view.accessibility.AccessibilityEvent;
import android.view.accessibility.AccessibilityWindowInfo;
import android.widget.LinearLayout;
import android.widget.TextView;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

/**
 * Per-window title bars that cannot separate from their window.
 *
 * The mechanism is {@link AccessibilityService#attachAccessibilityOverlayToWindow}. Its
 * server side does not put the surface on a display overlay layer — it forwards the
 * SurfaceControl to the target app's own process, where
 * AccessibilityInteractionController runs
 * {@code t.reparent(sc, mViewRootImpl.getSurfaceControl())}. Our caption therefore
 * becomes a CHILD LAYER of the app's own window surface, which is the same structural
 * guarantee AOSP's desktop caption gets from {@code .setParent(mTaskSurface)}:
 *
 *   - z-order among other freeform windows is correct with no invariant to maintain
 *   - the caption translates, raises and animates with its window for free
 *   - TYPE_APPLICATION_OVERLAY's policy-layer-11 problem never arises
 *   - Window#setHideOverlayWindows cannot suppress it
 *   - the system marks it a trusted overlay, so it does not trip untrusted-touch blocking
 *
 * The space it draws into is reserved by the shell-uid daemon via setAppBounds +
 * addInsetsSource(captionBar()) — see WmClient#strip. That half is measured working on
 * SM-S938B and on an AOSP Pixel alike; see doc/custom-titlebar-v2.md §0.
 *
 * The caption is clipped to the task bounds by Task#updateSurfaceSize's setWindowCrop,
 * so all chrome must live strictly inside the task rect. Hence "reserve a strip at the
 * top" rather than "float a bar above the window".
 *
 * WHAT WE ATTACH TO is the shell's own caption window when there is one — inside it our
 * bar covers the platform's exactly — and the task's app window when there is not. The
 * second case is not hypothetical: measured on an AOSP Pixel (API 36), Chrome's caption
 * window took 12 SECONDS to appear in the accessibility window list after its window was
 * already on screen, and a shell that does not decorate this display produces none at
 * all. Waiting for it unconditionally is what left windows wearing no bar; the wait is
 * therefore bounded per task by HOST_GRACE_MS — see {@link #hostOnAppWindow}.
 *
 * The app window is a good host where nothing occludes it: it is sized to the FULL task
 * rect (measured on that Pixel: task 184,36-1240,814, app window 1056x778 — the whole
 * task, strip included, with only the app's LAYOUT inset by our captionBar source), so a
 * bar at its top lands exactly in the reserved strip. What it cannot do is beat a caption
 * the shell actually draws: that one is a sibling in the task's decor container at
 * z=30000, above the app window, so a bar hosted underneath it is invisible. Hence the
 * grace before falling back, and hence pickHost still running on every pass afterwards.
 */
public final class CaptionService extends AccessibilityService {

    private static final String TAG = "DexCaption";

    /**
     * The connected service, or null when accessibility is off.
     *
     * Held for {@link WebInput}, which needs a real AccessibilityService to
     * dispatch a gesture — that is the only way an app on this phone can put a
     * touch into another app's window, and this is the only accessibility
     * service we have. A strong static reference to a Service is safe in a way
     * one to an Activity is not: the system owns its lifetime, and onDestroy
     * below clears it.
     */
    private static volatile CaptionService live;

    static CaptionService live() {
        return live;
    }

    /**
     * The display the desktop shell is hosted on, or &lt;0 when there is no live
     * desktop session (or the window daemon has not answered yet).
     *
     * Read by the Web viewer, which always captures the DEFAULT display: when
     * this is a SECONDARY display (id &gt; 0) the desktop is elsewhere and the
     * viewer is necessarily showing the phone, which the page says out loud.
     */
    static int desktopDisplay() {
        CaptionService s = live;
        return s == null ? -1 : s.desktopDisplayId;
    }

    // ── what a Linux app asks of its window (LinuxWindows), main thread ──

    /** Minimise one task, as its caption's minimise does. */
    static void minimiseTask(int taskId) {
        CaptionService s = live;
        if (s == null) return;
        WmClient.Task t = s.tasks.get(taskId);
        if (t != null && !s.minimised.containsKey(taskId)) s.onMinimise(t);
    }

    /** Is this task minimised — hidden by us, still open? */
    static boolean minimisedTask(int taskId) {
        CaptionService s = live;
        return s != null && s.minimised.containsKey(taskId);
    }

    /** Bring a minimised task back. The reconcile drops it from the set once it is visible. */
    static void restoreTask(int taskId) {
        CaptionService s = live;
        if (s == null || s.wm == null) return;
        // Where it was minimised: another screen of the desktop un-hides its own windows.
        Min m = s.minimised.get(taskId);
        WmClient.Task t = s.tasks.get(taskId);
        final int display = m != null ? m.on(s.desktopDisplayId)
                : t != null && t.displayId > 0 ? t.displayId : s.desktopDisplayId;
        s.wm.post(() -> s.wm.show(display, taskId));
    }

    /** Is this task on the maximised rect now? */
    static boolean maximisedTask(int taskId) {
        CaptionService s = live;
        if (s == null) return false;
        WmClient.Task t = s.tasks.get(taskId);
        return t != null && near(t, s.maxRect(t.displayId));
    }

    /** Maximise ({@code on}) or restore, as the caption's ⤢ does; nothing if it is already so. */
    static void maximiseTask(int taskId, boolean on) {
        CaptionService s = live;
        // Below API 34 no bar is drawn, and RESIZE would reserve a strip for one.
        if (s == null || s.captionsOff) return;
        WmClient.Task t = s.tasks.get(taskId);
        if (t == null) return;
        if (on != near(t, s.maxRect(t.displayId))) s.onMaximise(t);
    }

    /**
     * Make a task's content {@code w} × {@code h}, from where its top-left is,
     * inside the maximised rect: an app sizing its own window (a dialog that
     * grows to fit what it shows).
     */
    static void resizeTask(int taskId, int w, int h) {
        CaptionService s = live;
        if (s == null || s.wm == null || s.captionsOff) return;
        WmClient.Task t = s.tasks.get(taskId);
        if (t == null || w <= 0 || h <= 0) return;
        final int display = t.displayId;
        final int px = s.captionHeight(taskId);
        final int[] max = s.maxRect(display);
        final int left = t.left;
        final int top = t.top;
        final int right = Math.min(left + w, max[2]);
        final int bottom = Math.min(top + px + h, max[3]);
        if (right - left < 64 || bottom - top < px + 32) return;
        s.wm.post(() -> s.wm.resize(display, taskId, left, top, right, bottom, px));
    }

    /** A task's rect on the display — {left, top, right, bottom} — or null when it is not one we track. */
    static int[] taskRect(int taskId) {
        CaptionService s = live;
        if (s == null) return null;
        WmClient.Task t = s.tasks.get(taskId);
        return t == null ? null : new int[]{t.left, t.top, t.right, t.bottom};
    }

    /**
     * Put a task back at its size after the display's density moved under it:
     * {@code w} x {@code h} px about its centre, inside the maximised rect — or,
     * {@code maximised}, on the maximised rect itself, whose bottom moved with
     * the taskbar's height in dp. That is the Settings window keeping its size
     * in dp when the Display size it was just used for changes, as a
     * computer's own windows do when its scaling changes: left alone, a window
     * keeps its pixels, and at twice the density the card it was changed from
     * no longer fits in it.
     *
     * Straight to the rect rather than through {@link #onMaximise}, which would
     * file the stale maximised rect as the window's restore rect.
     *
     * @return the rect asked for, or null when there was nothing to do
     */
    static int[] placeTask(int taskId, int w, int h, boolean maximised) {
        CaptionService s = live;
        if (s == null || s.wm == null || s.captionsOff) return null;
        WmClient.Task t = s.tasks.get(taskId);
        if (t == null) return null;
        final int display = t.displayId;
        final int[] max = s.maxRect(display);
        final int[] r;
        if (maximised) {
            r = max.clone();
        } else {
            int ww = Math.min(w, max[2] - max[0]);
            int hh = Math.min(h, max[3] - max[1]);
            if (ww < 64 || hh < 64) return null;
            int cx = (t.left + t.right) / 2;
            int cy = (t.top + t.bottom) / 2;
            int left = Math.max(max[0], Math.min(cx - ww / 2, max[2] - ww));
            int top = Math.max(max[1], Math.min(cy - hh / 2, max[3] - hh));
            r = new int[]{left, top, left + ww, top + hh};
        }
        final int px = s.captionHeight(taskId);
        s.wm.post(() -> s.wm.resize(display, taskId, r[0], r[1], r[2], r[3], px));
        return r;
    }

    /**
     * A context for {@code TYPE_ACCESSIBILITY_OVERLAY} windows on a display:
     * above every app window and application overlay, needing no permission, and not hidden
     * when a window hides overlays — where a Linux app's menus are shown, and the desktop's
     * taskbar. Null while the service is not running.
     */
    static android.content.Context overlayContext(int displayId) {
        CaptionService s = live;
        if (s == null) return null;
        try {
            Display d = s.getSystemService(android.hardware.display.DisplayManager.class).getDisplay(displayId);
            if (d == null) return null;
            android.content.Context ctx = s.createDisplayContext(d);
            if (android.os.Build.VERSION.SDK_INT >= 30) {
                ctx = ctx.createWindowContext(WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY, null);
            }
            return ctx;
        } catch (RuntimeException e) {
            return null;
        }
    }

    /**
     * Fallback caption height in dp on the desktop display.
     *
     * Used only when One UI's own decoration cannot be measured. Our bar must be at least
     * as tall as the platform's caption, otherwise the difference shows as a sliver of the
     * old title bar peeking out underneath ours — One UI's is 40 dp on this device.
     */
    private static final int CAPTION_DP = 40;

    /** A candidate taller than this is the app window, not a caption. */
    private static final int CAPTION_MAX_DP = 72;

    /** taskId -> caption height actually in use, measured from the platform decor. */
    private final Map<Integer, Integer> captionHeights = new HashMap<>();

    private int captionHeight(int taskId) {
        Integer h = captionHeights.get(taskId);
        return h == null ? px(CAPTION_DP) : h;
    }

    /** Poll cadence for reconciling captions against the live task list, when idle. */
    private static final long RECONCILE_MS = 400L;

    /** Cadence while windows are moving. One LIST round trip measures ~2.5 ms. */
    private static final long RECONCILE_BUSY_MS = 60L;


    private final Handler main = new Handler(Looper.getMainLooper());
    private WmClient wm;
    /** Undoes the session when the cable is pulled and the window daemon went with it. */
    private UnplugWatch unplug;
    /**
     * The windows' resize edges: ours, wider than One UI's, with the pointer's shape over
     * them (issue #5). Fed by every reconcile pass, see {@link #updateEdges}.
     */
    private ResizeEdges edges;

    /** a11y window id -> live caption host. */
    /**
     * taskId -> its one caption.
     *
     * Keyed by TASK, not by accessibility window id: a task's host window id changes
     * whenever the app's window is recreated, and a window-keyed map orphans the old
     * entry under the old key. The surface stays in the layer tree, so the task ends up
     * wearing two identical bars with two live touch handlers, and every rebuild leaks
     * another SurfaceControlViewHost.
     */
    private final SparseArray<Caption> captions = new SparseArray<>();
    /** taskId -> last known task, refreshed by the daemon poll. */
    private final Map<Integer, WmClient.Task> tasks = new HashMap<>();

    /** The same tasks in the daemon's z-order, topmost first. See applyTasks. */
    private List<WmClient.Task> lastStack = new ArrayList<>();

    /**
     * Every app on screen, topmost first: the windows above, and an app full screen too,
     * which has no caption and so is in neither of them. What Show desktop clears.
     */
    private List<WmClient.Task> lastShown = new ArrayList<>();

    /** WindowConfiguration.WINDOWING_MODE_FULLSCREEN, as the daemon's LIST reports it. */
    private static final int MODE_FULLSCREEN = 1;

    /**
     * taskId -> opaque strip that hides One UI's own caption until ours attaches.
     *
     * A freshly launched window shows the platform's bare title bar for the handful of
     * passes it takes the caption host to appear in the accessibility window list and our
     * real caption to attach on top of it — that gap is the launch "flash". A curtain the
     * same colour as our bar, drawn at the task's caption strip the instant the window is
     * seen, covers it so the swap to the real caption is seamless.
     */
    private final SparseArray<View> curtains = new SparseArray<>();
    /** taskId -> uptime the curtain went up, so one that never yields a host can give up. */
    private final Map<Integer, Long> curtainSince = new HashMap<>();
    /** Task ids that must NOT be curtained: already dressed, or gave up waiting for a host. */
    private final Set<Integer> noCurtain = new HashSet<>();

    /**
     * Tasks we maximised. A hint only — onMaximise branches on the window's LIVE rect, not
     * on this, because nothing reconciles a remembered flag against a window that anything
     * else on the desktop can resize. Kept because it is still the cheapest way to say "our
     * ▢ put it there" for the drag and snap paths, which unset it.
     */
    private final Set<Integer> maximized = new HashSet<>();
    /** taskId -> {l,t,r,b} to restore to, captured the first time it is maximised/snapped. */
    private final Map<Integer, int[]> restoreBounds = new HashMap<>();
    /**
     * Longest a curtain stays up without a real caption landing. After this we remove it and
     * accept the platform caption, so an app that never exposes a host (e.g. activity
     * embedding) falls back to a visible One UI bar rather than wearing a dead strip forever.
     */
    private static final long CURTAIN_MAX_MS = 1500L;

    /** Volatile: written on the service's main thread, read by the Web server's. */
    private volatile int desktopDisplayId = -1;
    private boolean running;
    /**
     * Below API 34: no bars, strips, curtains or edges — only the windows as the daemon
     * lists them, minimising, putting back and Show desktop. See onServiceConnected.
     */
    private boolean captionsOff;
    private int ticks;

    /**
     * taskId -> uptime we started waiting for a shell caption window to host on.
     *
     * The shell's caption window is the host we WANT — inside it our bar covers the
     * platform's exactly. But waiting for it unconditionally is what left windows bare:
     * measured on an AOSP Pixel, Chrome's caption window took 12 SECONDS to reach the
     * accessibility window list after its window was already on screen, and a shell that
     * does not decorate this display at all never produces one. Either way the curtain
     * gives up at CURTAIN_MAX_MS and the user is left looking at an undressed window.
     *
     * So the wait is bounded per task: after HOST_GRACE_MS we host on the app window
     * instead, and keep looking. This is a wait, not a verdict — {@link #pickHost} still
     * runs every pass, and if the shell's caption turns up later the bar rebuilds onto it.
     */
    private final Map<Integer, Long> hostWaitSince = new HashMap<>();

    /**
     * How long a task may go without a shell caption window before we host on its app
     * window instead.
     *
     * Not shorter, because One UI's caption window is missing from the list for roughly
     * one pass in two even when it exists, and hosting on the app window there is
     * INVISIBLE — below One UI's own caption in the task's decor container at z=30000. A
     * blink must never be enough to trigger this; only a real absence. Longer than
     * CURTAIN_MAX_MS would mean the curtain gives up first and the bare window shows
     * through, which is the whole thing we are fixing.
     */
    private static final long HOST_GRACE_MS = 1200L;

    /**
     * Displays on which a shell caption window has been seen — the grace is worth waiting
     * out there, because the caption that is missing this pass will be back.
     */
    private final Set<Integer> hostDisplays = new HashSet<>();

    /**
     * Displays whose shell has shown it draws no caption windows: a task there waited out
     * the whole grace for one and no task there has ever had one. Every later window on
     * such a display is hosted on its app window at once instead of after the grace again
     * — the wait is for a caption that might be about to appear, and here none ever does.
     * Measured on an Android 15 emulator, whose shell draws none on this display: 1.2 s
     * added to the bar of every new window. The first shell caption seen on the display
     * takes it off this list, and the grace applies again.
     */
    private final Set<Integer> captionlessDisplays = new HashSet<>();

    private boolean captionless(int displayId) {
        return captionlessDisplays.contains(displayId) && !hostDisplays.contains(displayId);
    }

    /**
     * Accessibility title stamped on our own bars, so a host picker can tell OUR caption
     * from the platform's. Geometry cannot: ours sits at the same origin, spans the same
     * width and is the same height as the thing it covers.
     */
    private static final String CAPTION_WINDOW_TITLE = "openandroiddex-caption";

    private static final class Caption {
        SurfaceControlViewHost host;
        TextView title;
        /**
         * The bar's controls that make way as the window narrows, the first to go first (see
         * {@link #fitBar}); null entries for those this bar has not got. Back and ✕ are not
         * among them: they always stay.
         */
        View[] yielding;
        /** Every control's width on the bar, title aside, with all of them shown. */
        int fixedWidth;
        boolean detour;
        int taskId;
        int width;
        int height;
        /** Accessibility window this is attached to; changes when the host is recreated. */
        int windowId;
        /** Hosted on the app's own window, not on a shell caption window: see followAppWindow. */
        boolean onApp;
        /**
         * How far the bar reaches down over the top of the window hosting it, px: the whole
         * bar on an app window that starts at the task's top (One UI on Android 17, for our
         * own tasks), nothing on a shell caption window. Our own windows keep clear of it
         * (OwnWindows.keepClearOfBar).
         */
        int over;
        /** Passes in a row that window has been missing from the accessibility list. */
        int awayPasses;
    }

    /** Breadcrumb file: logcat from this uid is unreliable on One UI, a file is not. */
    void trace(String what) {
        Log.i(TAG, what);
        try (java.io.FileWriter w =
                     new java.io.FileWriter(new java.io.File(getFilesDir(), "caption.log"), true)) {
            w.write(System.currentTimeMillis() + " " + what + "\n");
        } catch (Throwable ignored) {
        }
    }

    /**
     * A theme or shell change repaints the captions. There is no way to
     * re-colour or re-measure a surface that is already attached inside
     * another app's window, so the bars are dropped and the reconcile pass —
     * which rebuilds any task without one — puts them back in the new look on
     * its next tick.
     *
     * The allowlist below is the whole contract: a setting that is NOT in it
     * leaves every open window wearing the old chrome until it is closed and
     * opened again. Anything that reaches {@link #build} has to be here.
     */
    private final android.content.BroadcastReceiver themeReceiver =
            new android.content.BroadcastReceiver() {
                @Override
                public void onReceive(android.content.Context ctx, android.content.Intent intent) {
                    String key = intent.getStringExtra(DexPrefs.EXTRA_KEY);
                    if (!DexPrefs.KEY_THEME.equals(key) && !DexPrefs.KEY_DARK.equals(key)
                            // The shell decides the bar's palette AND its
                            // geometry — Windows 11 captions carry wider
                            // buttons and a red close. Neither can be changed
                            // on a bar that is already attached.
                            && !DexPrefs.KEY_SHELL.equals(key)
                            && !DexPrefs.KEY_PAPER_TEXTURE.equals(key)
                            && !DexPrefs.KEY_GRAIN.equals(key)
                            // suppresses the grain, so the captions carry the
                            // old finish until they are rebuilt too
                            && !DexPrefs.KEY_PERF.equals(key) && !"*".equals(key)
                            // a PointerIcon is stored on the view, not asked
                            // for per event, so a new cursor needs a new bar
                            && !DexCursors.isCursorKey(key)) {
                        return;
                    }
                    closeMenu();               // drawn in the old look too
                    for (int i = 0; i < captions.size(); i++) release(captions.valueAt(i));
                    captions.clear();
                    trace("theme, shell or cursor changed — captions dropped for rebuild");
                }
            };

    @Override
    public void onCreate() {
        super.onCreate();
        trace("onCreate");
    }

    @Override
    protected void onServiceConnected() {
        trace("onServiceConnected sdk=" + android.os.Build.VERSION.SDK_INT);
        // Published even on the API < 34 path below, where captions are inert:
        // gesture dispatch has no such floor, so the Web viewer's control
        // still works on a phone this service can draw nothing on.
        live = this;
        // The desktop's taskbar is an accessibility overlay of this service where it can be,
        // and the one it was on went with the last instance (LauncherActivity#attachTaskbarOverlay).
        LauncherActivity.captionServiceChanged();
        // Ahead of the API floor below, which the cable-pulled undo does not share.
        if (unplug == null) {
            unplug = new UnplugWatch(this, () -> main.post(this::disableSelf));
            unplug.start();
        }
        if (android.os.Build.VERSION.SDK_INT < 34) {
            // attachAccessibilityOverlayToWindow is API 34. Below that there is no way to
            // get a surface into another app's window, so there are no bars, no strips
            // for them, no curtains and no edges. What still runs is the half that needs
            // none of that: the windows as the daemon lists them, minimising and putting
            // back, and Show desktop — the taskbar's Home there (Galaxy A13, Android 12),
            // where the desktop cannot be raised over a window (LauncherActivity#goHome).
            Log.w(TAG, "needs API 34+, captions disabled — windows only");
            captionsOff = true;
        }
        AccessibilityServiceInfo info = getServiceInfo();
        if (info != null) {
            info.flags |= AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
            info.eventTypes = AccessibilityEvent.TYPE_WINDOWS_CHANGED;
            setServiceInfo(info);
        }
        wm = new WmClient();
        if (!captionsOff) edges = new ResizeEdges(this);
        running = true;
        android.content.IntentFilter f =
                new android.content.IntentFilter(LauncherActivity.ACTION_RESTORE);
        if (android.os.Build.VERSION.SDK_INT >= 33) {
            registerReceiver(restoreReceiver, f, RECEIVER_NOT_EXPORTED);
        } else {
            registerReceiver(restoreReceiver, f);
        }
        // "Show desktop" lives here rather than in the launcher because both
        // halves of the toggle do — the live task list AND the record of what
        // we hid. Splitting them would mean two owners for one piece of state.
        android.content.IntentFilter desktop =
                new android.content.IntentFilter(LauncherActivity.ACTION_SHOW_DESKTOP);
        if (android.os.Build.VERSION.SDK_INT >= 33) {
            registerReceiver(showDesktopReceiver, desktop, RECEIVER_NOT_EXPORTED);
        } else {
            registerReceiver(showDesktopReceiver, desktop);
        }
        android.content.IntentFilter settings =
                new android.content.IntentFilter(DexPrefs.ACTION_CHANGED);
        if (android.os.Build.VERSION.SDK_INT >= 33) {
            registerReceiver(themeReceiver, settings, RECEIVER_NOT_EXPORTED);
        } else {
            registerReceiver(themeReceiver, settings);
        }
        // This service is restarted on every reconnect (see restart_caption_service), and
        // the minimised map does not survive that. Say so, or the launcher keeps pinning
        // packages nothing here can un-hide any more — a taskbar icon that does nothing.
        publishMinimised();
        main.post(reconcile);
        trace("connected");
    }

    @Override
    public void onDestroy() {
        running = false;
        live = null;
        // Our overlays go with us, the desktop's taskbar among them: it moves to one that stays.
        LauncherActivity.captionServiceChanged();
        if (unplug != null) unplug.stop();
        try {
            unregisterReceiver(restoreReceiver);
        } catch (Exception ignored) {
        }
        try {
            unregisterReceiver(showDesktopReceiver);
        } catch (Exception ignored) {
        }
        try {
            unregisterReceiver(themeReceiver);
        } catch (Exception ignored) {
        }
        main.removeCallbacks(reconcile);
        closeMenu();
        if (barWm != null) {
            final WmClient client = barWm;
            barWm = null;
            client.post(client::shutdown);
        }
        for (int i = 0; i < captions.size(); i++) release(captions.valueAt(i));
        captions.clear();
        OwnWindows.barsOver(null);                 // no bar over any window of ours now
        for (int i = 0; i < curtains.size(); i++) {
            try {
                View v = curtains.valueAt(i);
                v.getContext().getSystemService(WindowManager.class).removeViewImmediate(v);
            } catch (Throwable ignored) {
            }
        }
        curtains.clear();
        curtainSince.clear();
        noCurtain.clear();
        maximized.clear();
        restoreBounds.clear();
        // Before the client goes: the edges' last word is "the pointer is an arrow again".
        if (edges != null) edges.clear();
        clearOtherEdges();
        dropAnchor();
        if (wm != null) {
            // Leave no window permanently inset if we go away. (Below API 34 none was.)
            final WmClient client = wm;
            final Map<Integer, WmClient.Task> snapshot = captionsOff
                    ? new HashMap<>() : new HashMap<>(tasks);
            final int display = desktopDisplayId;
            // And no window left minimised. Hidden is a flag on the task, not on anything of
            // ours: a task left hidden as this service goes — the session ending, the restart
            // every reconnect makes — stays invisible wherever it goes next, the phone's own
            // screen after Exit DeX included, with nothing left that knows to show it.
            // Each on the screen it was hidden on: the desktop may have more than one.
            final Map<Integer, Integer> hidden = new HashMap<>();
            for (Map.Entry<Integer, Min> e : minimised.entrySet()) {
                hidden.put(e.getKey(), e.getValue().on(display));
            }
            client.post(() -> {
                for (Map.Entry<Integer, Integer> e : hidden.entrySet()) {
                    client.show(e.getValue(), e.getKey());
                }
                for (WmClient.Task t : snapshot.values()) client.unstrip(t.displayId, t.taskId);
                client.shutdown();
            });
        }
        super.onDestroy();
    }

    @Override
    public void onAccessibilityEvent(AccessibilityEvent event) {
        // Surface recreation silently orphans an attached overlay, and window changes are
        // when that happens, so re-run the whole reconcile rather than patching one entry.
        main.removeCallbacks(reconcile);
        main.post(reconcile);
    }

    @Override
    public void onInterrupt() {
    }

    // ── reconcile ──────────────────────────────────────────────────────────

    private final Runnable reconcile = new Runnable() {
        @Override
        public void run() {
            if (!running) return;
            // getWindows() and every AccessibilityWindowInfo touch must stay on the
            // service's main thread; only the socket round trip goes to the io thread.
            wm.post(() -> {
                final int display = wm.desktopDisplay();
                final List<WmClient.Task> live = display < 0 ? null : wm.list(display);
                // The desktop's other screens, one per further monitor of the computer
                // (ScreenActivity). Their windows are dressed as the first screen's are.
                // One that did not answer makes the whole pass "no information", like a
                // first screen that did not: see the null rule below.
                final SparseArray<List<WmClient.Task>> others = new SparseArray<>();
                boolean othersRead = true;
                if (live != null) {
                    for (int d : ScreenActivity.displays()) {
                        if (d == display || d <= 0) continue;
                        List<WmClient.Task> l = wm.list(d);
                        if (l == null) {
                            othersRead = false;
                            break;
                        }
                        others.put(d, l);
                    }
                }
                final boolean complete = othersRead;
                main.post(() -> {
                    if (!running) return;
                    if (display != desktopDisplayId) {
                        trace("desktop display = " + display);
                        closeMenu();                // it is on the old display
                        desktopDisplayId = display;
                        dropAnchor();               // the anchor belongs to the old display
                        hostWaitSince.clear();      // those task ids are on the old display
                        hostDisplays.clear();
                        captionlessDisplays.clear();
                        // The new one now, not at the first caption: a window added this
                        // pass has no surface until it is laid out, so the first bar built
                        // on a fresh anchor finds no token and waits a pass for it (seen
                        // on an Android 15 emulator: ~0.45 s on the first window).
                        Display d = display < 0 || captionsOff ? null
                                : getSystemService(android.hardware.display.DisplayManager.class)
                                        .getDisplay(display);
                        if (d != null) anchorToken(d);
                    }
                    if (ticks++ % 25 == 0) {
                        trace("tick display=" + display + " tasks="
                                + (live == null ? "?" : live.size())
                                + (others.size() > 0 ? " screens=" + (others.size() + 1) : "")
                                + " captions=" + captions.size());
                    }
                    // A null list is "the daemon did not answer", not "nothing is open" —
                    // see WmClient#list. Skipping the pass costs one tick; acting on it
                    // would release every caption and un-pin every minimised window.
                    boolean busy = live != null && complete && applyTasks(display, live, others);
                    main.removeCallbacks(reconcile);
                    // Poll fast while geometry is actually changing, idle slowly otherwise.
                    // A fixed 400ms tick means a window moved by anything other than our own
                    // title bar — a platform edge-resize, an app moving itself — drags its
                    // caption behind it for up to a full tick. Chasing that with a
                    // permanently fast tick would spend a round trip to the daemon 16x a
                    // second forever, for windows that are usually still.
                    main.postDelayed(reconcile, busy ? RECONCILE_BUSY_MS : RECONCILE_MS);
                });
            });
        }
    };

    /**
     * The desktop is the non-default display the scrcpy session created. Its id changes
     * every session, so it must never be hard-coded — and it is re-resolved whenever the
     * display goes away, because a reconnect produces a new id.
     *
     * Note getWindows() is DEFAULT-DISPLAY ONLY; windows on a secondary display are only
     * visible through getWindowsOnAllDisplays().
     */
    private List<AccessibilityWindowInfo> windowsOnDisplay(int display) {
        SparseArray<List<AccessibilityWindowInfo>> all = getWindowsOnAllDisplays();
        return all == null ? null : all.get(display);
    }

    private List<AccessibilityWindowInfo> windowsOn(int display) {
        SparseArray<List<AccessibilityWindowInfo>> all = getWindowsOnAllDisplays();
        if (all == null) return null;
        return all.get(display);
    }

    /** Set by ensureCaption when a bar had to be moved or rebuilt this pass. */
    private boolean moved;

    /**
     * The desktop itself — the launcher's own home task, which must never wear
     * a caption because it IS the background.
     *
     * This used to exclude our whole package, which also excluded our Settings
     * window: it is a normal freeform window and was the one window on the
     * desktop still wearing One UI's own title bar. Settings runs in its own
     * task (see its taskAffinity in the manifest), so the activity name tells
     * the two apart — and the Linux window is exempted the same way, for the
     * same reason. Every window of ours that the taskbar lists (OwnWindows)
     * has to be here too, or it opens with no bar, and so no Back and no ✕:
     * Linux settings did, until it was added. So did the Web viewer, which
     * was on neither list: on One UI 17, which gives our windows no caption
     * of its own, it had no title bar at all.
     */
    private boolean isDesktopTask(WmClient.Task t) {
        return getPackageName().equals(t.pkg)
                && !SettingsActivity.class.getName().equals(t.activity)
                && !LinuxActivity.class.getName().equals(t.activity)
                && !DockerActivity.class.getName().equals(t.activity)
                && !TaskManagerActivity.class.getName().equals(t.activity)
                && !FileTransferActivity.class.getName().equals(t.activity)
                && !LinuxRemoteActivity.class.getName().equals(t.activity)
                && !LinuxSettingsActivity.class.getName().equals(t.activity)
                && !LinuxWindowActivity.class.getName().equals(t.activity)
                && !WebActivity.class.getName().equals(t.activity);
    }

    /**
     * The windows of one display, in the daemon's order — TOPMOST FIRST, because stacking
     * depends on it: the freeform ones into {@code stack} (and {@link #tasks}), every shown
     * one into {@code shown} when it is asked for.
     */
    private void collect(List<WmClient.Task> live, List<WmClient.Task> stack,
                         List<WmClient.Task> shown) {
        for (WmClient.Task t : live) {
            if (!t.visible || isDesktopTask(t)) continue;
            if (t.isFreeform()) {
                tasks.put(t.taskId, t);
                stack.add(t);
                if (shown != null) shown.add(t);
            } else if (t.windowingMode == MODE_FULLSCREEN) {
                if (shown != null) shown.add(t);
            }
        }
    }

    /**
     * The other screens' windows as the last pass found them, by display, topmost first:
     * what a window on one of them is measured against, as {@link #lastStack} is for the
     * first screen's.
     */
    private SparseArray<List<WmClient.Task>> otherStacks = new SparseArray<>();

    /**
     * @param others the windows of the desktop's other screens, by display (ScreenActivity):
     *               dressed like the first screen's, each on its own display
     * @return true if any caption geometry changed, i.e. windows are on the move.
     */
    private boolean applyTasks(int display, List<WmClient.Task> live,
                               SparseArray<List<WmClient.Task>> others) {
        trackDensity(display);
        moved = false;
        tasks.clear();
        // Kept in the daemon's order — TOPMOST FIRST — because stacking depends on it.
        // The map alone cannot carry this; HashMap order is not the z-order.
        List<WmClient.Task> stack = new ArrayList<>();
        List<WmClient.Task> shown = new ArrayList<>();
        collect(live, stack, shown);
        // Every list read this pass, for the questions that do not care which screen a
        // window is on (is a minimised one still there?).
        List<WmClient.Task> everything = new ArrayList<>(live);
        SparseArray<List<WmClient.Task>> stacks = new SparseArray<>();
        for (int i = 0; i < others.size(); i++) {
            List<WmClient.Task> s = new ArrayList<>();
            collect(others.valueAt(i), s, null);
            stacks.put(others.keyAt(i), s);
            everything.addAll(others.valueAt(i));
        }
        otherStacks = stacks;
        // Kept because `tasks` cannot carry it — see onShowDesktop, which is
        // the one caller that has to put windows back in the order it found
        // them.
        lastStack = stack;
        lastShown = shown;
        closeMenuIfMoved();

        // A minimised task stops being minimised when it comes back, and stops existing
        // when it is really closed. Either way the taskbar should stop pinning it.
        //
        // "Came back" cannot just mean `visible`. setHidden is applied inside a TRANSITION,
        // and TaskInfo#isVisible only flips when that transition COMMITS — a couple of
        // hundred ms later, while this poll runs every 60ms and is kicked immediately by
        // the window-change event the minimise itself produces. Reading that pre-transition
        // `true` as "it is back" un-pinned every window on the very next pass after it was
        // minimised, so the app vanished from the taskbar and the open-apps popup the
        // instant it was minimised — the PC's list is built from visibility and cannot tell
        // a minimised task from a closed one, and this map was the only thing that could.
        //
        // So a visible reading counts only once the hide has actually been SEEN to land,
        // with a grace window to unpin a hide that never lands at all.
        if (!minimised.isEmpty()) {
            boolean changed = false;
            long now = SystemClock.uptimeMillis();
            for (java.util.Iterator<Map.Entry<Integer, Min>> it =
                    minimised.entrySet().iterator(); it.hasNext(); ) {
                Map.Entry<Integer, Min> e = it.next();
                Min m = e.getValue();
                WmClient.Task t = byId(everything, e.getKey());
                if (t == null) {
                    it.remove();                       // closed while it was minimised
                    changed = true;
                } else if (!t.visible) {
                    m.hidden = true;                   // the hide landed; now it can be undone
                } else if (m.hidden || now - m.since > HIDE_GRACE_MS) {
                    it.remove();                       // restored — or the hide never took
                    changed = true;
                }
            }
            if (changed) publishMinimised();
        }

        // Below API 34 the windows are tracked for minimising and Show desktop, and that is
        // all: everything after this dresses them.
        if (captionsOff) return false;

        List<AccessibilityWindowInfo> windows = windowsOnDisplay(display);
        if (windows == null) {
            if (ticks % 25 == 0) trace("no a11y windows for display " + display);
            return false;
        }

        int missing = dress(display, stack, windows);
        int total = stack.size();
        // The other screens, each against its own display's windows. One whose windows are
        // not listed this pass keeps the bars it has: its tasks are in `tasks`, so the
        // sweep below leaves them be.
        SparseArray<List<AccessibilityWindowInfo>> otherWindows = new SparseArray<>();
        for (int i = 0; i < stacks.size(); i++) {
            int d = stacks.keyAt(i);
            List<AccessibilityWindowInfo> w = windowsOnDisplay(d);
            if (w == null) continue;
            otherWindows.put(d, w);
            missing += dress(d, stacks.valueAt(i), w);
            total += stacks.valueAt(i).size();
        }
        if (missing > 0) {
            moved = true;          // poll fast until every task has a bar
            if (ticks % 25 == 0) {
                trace("waiting for a caption host on " + missing + "/" + total
                        + " tasks");
            }
        }

        // Drop captions whose task is gone (closed, or no longer freeform/visible).
        // Nothing else releases them: the loop above only ever visits LIVE tasks, so a
        // closed window's SurfaceControlViewHost would be held for the life of the
        // service. Descending, because removal shifts later indices.
        for (int i = captions.size() - 1; i >= 0; i--) {
            int taskId = captions.keyAt(i);
            if (tasks.containsKey(taskId)) continue;
            release(captions.valueAt(i));
            captions.removeAt(i);
            captionHeights.remove(taskId);
            hostWaitSince.remove(taskId);
            noCurtain.remove(taskId);
            maximized.remove(taskId);
            restoreBounds.remove(taskId);
        }

        // Curtains outlive their caption's absence, so sweep them on the same rule: a task
        // that is no longer live (closed, or no longer freeform/visible) must not keep an
        // opaque strip floating where its window used to be.
        for (int i = curtains.size() - 1; i >= 0; i--) {
            int taskId = curtains.keyAt(i);
            if (tasks.containsKey(taskId)) continue;
            hideCurtain(taskId);
            noCurtain.remove(taskId);
        }
        // A task that closed while still waiting for a host never reaches the sweep above,
        // because it never had a caption to release.
        hostWaitSince.keySet().retainAll(tasks.keySet());
        updateEdges(edges, display, stack, windows);
        updateOtherEdges(stacks, otherWindows);
        List<WmClient.Task> all = new ArrayList<>(stack);
        for (int i = 0; i < stacks.size(); i++) all.addAll(stacks.valueAt(i));
        rememberGeometry(all);
        reportOwnBars();
        return moved;
    }

    /**
     * Dress one display's windows: a bar on each, the strip it needs reserved, a curtain
     * over the platform's caption while the host is not there yet.
     *
     * @return how many of them are still waiting for a bar
     */
    private int dress(int display, List<WmClient.Task> stack,
                      List<AccessibilityWindowInfo> windows) {
        // One caption per TASK. For each task pick the single best host window — see
        // pickHost — rather than decorating every a11y window that overlaps the rect.
        // Height is measured from the platform's own decoration first, because the strip
        // we reserve and the bar we draw both have to cover it exactly.
        int missing = 0;
        for (WmClient.Task t : stack) {
            // The shell's caption window first — it is the better host, and it is still
            // checked on every pass even for a task already wearing an app-window bar, so
            // a caption that turns up late is adopted rather than left drawing over us.
            AccessibilityWindowInfo host = pickHost(windows, t);
            boolean onApp = false;
            if (host == null) {
                Caption has = captions.get(t.taskId);
                host = has != null && has.onApp
                        ? followAppWindow(windows, t, has)    // null: keep the bar it has
                        : hostOnAppWindow(windows, t);        // null until the grace runs out
                onApp = host != null;
            } else {
                hostWaitSince.remove(t.taskId);
                hostDisplays.add(display);
            }
            if (host != null) captionHeights.put(t.taskId, measureCaption(host));
            final int px = captionHeight(t.taskId);
            // Reserve — or RE-reserve — the strip. The app-bounds override does not follow
            // a task that moves, so this also repairs a stale one after a drag or resize.
            if (!t.hasStrip(px)) {
                final int taskId = t.taskId;
                wm.post(() -> wm.strip(display, taskId, px));
            }
            // Title and size first, and without needing the host — a window resized on a
            // pass where the host is missing must still get a correctly sized bar.
            boolean ok = syncCaption(t);
            if (host == null) {
                // The host window is not in the accessibility list this pass. On One UI
                // that is the platform's caption blinking out; do NOT fall back to the app
                // window there, because a caption hosted below One UI's own never appears,
                // which reads as "it works sometimes" rather than as a failure. Where the
                // shell draws no caption at all the app window IS the host and was already
                // tried above. Either way: keep whatever bar this task has, try next pass.
                //
                // Only a task with NO bar yet is worth hurrying for. Counting the others
                // would hold the fast tick on forever, since the host is absent for a good
                // fraction of passes even when everything on screen is already correct.
                //
                // While the host is missing the platform's own caption is on screen with
                // nothing of ours over it — the launch flash. Cover it with an opaque strip,
                // but only for a task we have never dressed (never throw a curtain over a
                // working caption whose host just blinked out), and give up after
                // CURTAIN_MAX_MS so a window that never yields a host is not left with a dead
                // bar.
                if (captions.get(t.taskId) == null && !noCurtain.contains(t.taskId)) {
                    Long since = curtainSince.get(t.taskId);
                    if (since != null
                            && SystemClock.uptimeMillis() - since > CURTAIN_MAX_MS) {
                        hideCurtain(t.taskId);
                        noCurtain.add(t.taskId);
                    } else {
                        showCurtain(t);
                    }
                }
                if (!ok) missing++;
                continue;
            }
            ensureCaption(host, t, onApp);
        }
        return missing;
    }

    /**
     * Tell our own windows where the bar lies over them (OwnWindows.barsOver), once a pass
     * has settled: a theme or density rebuild drops every bar between passes and puts it
     * back in the next, and a window told in between would jump down and up again.
     */
    private void reportOwnBars() {
        android.util.SparseIntArray over = new android.util.SparseIntArray();
        for (int i = 0; i < captions.size(); i++) {
            Caption c = captions.valueAt(i);
            WmClient.Task t = tasks.get(captions.keyAt(i));
            if (c.over > 0 && t != null && getPackageName().equals(t.pkg)) {
                over.put(captions.keyAt(i), c.over);
            }
        }
        OwnWindows.barsOver(over);
    }

    // ── resize edges (ResizeEdges) ─────────────────────────────────────────

    /**
     * Put every window's resize edges where the window is now, cut away wherever something
     * lies in front of it.
     *
     * A maximised window has none — its edges are the display's, and a drag there would
     * only un-maximise it by a sliver — and neither has the widget detour's alert box,
     * which cannot grow. Where our windows are drawn under the apps (Samsung, untrusted
     * display) the edges could never be reached, so there are none and One UI's own stay.
     */
    private void updateEdges(ResizeEdges edges, int display, List<WmClient.Task> stack,
                             List<AccessibilityWindowInfo> windows) {
        if (edges == null) return;
        Display d = getSystemService(android.hardware.display.DisplayManager.class)
                .getDisplay(display);
        if (d == null || LauncherActivity.overlaysBuried(d)) {
            edges.clear();
            return;
        }
        // Off the Display itself, once: this runs on every pass, and displaySize() and
        // taskbarPx() each make a window context — a round trip to the window manager and a
        // token held until it is collected — which is fine for a button press, not for a
        // poll. getRealMetrics is the display's own cached info (trackDensity reads it too).
        android.util.DisplayMetrics dm = new android.util.DisplayMetrics();
        d.getRealMetrics(dm);
        if (dm.widthPixels <= 0 || dm.heightPixels <= 0) return;
        int taskbar = Math.round(LauncherActivity.TASKBAR_DP * dm.densityDpi / 160f);
        int[] whole = {0, 0, dm.widthPixels, dm.heightPixels};
        int[] limits = {0, 0, dm.widthPixels, dm.heightPixels - taskbar};
        // maxRect's arithmetic, on the same numbers.
        int[] max = {0, 0, dm.widthPixels - 4, dm.heightPixels - taskbar};
        android.graphics.Point size = new android.graphics.Point(dm.widthPixels, dm.heightPixels);
        boolean[] resizable = new boolean[stack.size()];
        for (int n = 0; n < stack.size(); n++) {
            WmClient.Task t = stack.get(n);
            resizable[n] = !near(t, max) && !WidgetDetourActivity.isDetourTask(t.taskId);
        }
        List<int[]> covers = covers(windows, stack, whole);
        covers.add(new int[]{0, size.y - taskbar, size.x, size.y});
        edges.update(display, density, stack, resizable, covers, whole, limits,
                !captionless(display));
    }

    /**
     * The resize edges of the desktop's other screens: a set of strips per display, as
     * {@link ResizeEdges} keeps one display's. A screen that has gone takes its strips with
     * it; one whose windows were not listed this pass keeps them as they were.
     */
    private final SparseArray<ResizeEdges> otherEdges = new SparseArray<>();

    private void updateOtherEdges(SparseArray<List<WmClient.Task>> stacks,
                                  SparseArray<List<AccessibilityWindowInfo>> windows) {
        for (int i = otherEdges.size() - 1; i >= 0; i--) {
            if (stacks.indexOfKey(otherEdges.keyAt(i)) >= 0) continue;
            otherEdges.valueAt(i).clear();
            otherEdges.removeAt(i);
        }
        if (edges == null) return;          // none on the first screen: none anywhere
        for (int i = 0; i < windows.size(); i++) {
            int d = windows.keyAt(i);
            ResizeEdges e = otherEdges.get(d);
            if (e == null) {
                e = new ResizeEdges(this);
                otherEdges.put(d, e);
            }
            updateEdges(e, d, stacks.get(d), windows.valueAt(i));
        }
    }

    private void clearOtherEdges() {
        for (int i = 0; i < otherEdges.size(); i++) otherEdges.valueAt(i).clear();
        otherEdges.clear();
    }

    /**
     * What lies above every desktop window: the taskbar and the shell's other overlays, a
     * keyboard, and whatever is opened from them — the taskbar's menus and flyouts.
     *
     * By z-order rather than by type. Those menus are PopupMenus and PopupWindows of the
     * taskbar's window, and accessibility reports them as APPLICATION windows with no
     * parent at all: matched by type, the right-click menu of a taskbar icon was not a
     * cover, and the bottom edge of the window behind it lay over "Close app" — the
     * pointer turned into a resize arrow there, and a click would have started a resize
     * (seen on the S25). Anything stacked above the topmost desktop window is above
     * every window; that window's own popups count too, so an app's menu that opens at
     * its own edge keeps that edge's inner sliver.
     *
     * And when the topmost window is not in the list at all, everything that is listed is
     * above it. A modal window — that same menu, a dialog — makes accessibility leave out
     * every window below it (measured on the S25 with the taskbar menu open: display 10
     * listed the menu and our edges, and nothing else), so the layer to compare with is
     * simply not there. Window-shaped entries — a task's own rect, the whole display — are
     * left out of that rule, for the pass where a window only blinked out of the list.
     *
     * Never ours: the accessibility overlays (the edges themselves, the touchpad's arrow,
     * a Linux app's menus — opened after the edges, so above them anyway) and our title
     * bars, which are part of their window's top edge.
     */
    private List<int[]> covers(List<AccessibilityWindowInfo> windows,
                               List<WmClient.Task> stack, int[] whole) {
        AccessibilityWindowInfo top = stack.isEmpty() ? null : appHost(windows, stack.get(0));
        int above = top != null ? top.getLayer() : Integer.MIN_VALUE;
        List<int[]> out = new ArrayList<>();
        android.graphics.Rect r = new android.graphics.Rect();
        for (AccessibilityWindowInfo w : windows) {
            int type = w.getType();
            if (type == AccessibilityWindowInfo.TYPE_ACCESSIBILITY_OVERLAY || isOurs(w)) continue;
            w.getBoundsInScreen(r);
            if (r.isEmpty()) continue;
            boolean system = type == AccessibilityWindowInfo.TYPE_SYSTEM
                    || type == AccessibilityWindowInfo.TYPE_INPUT_METHOD
                    || type == AccessibilityWindowInfo.TYPE_SPLIT_SCREEN_DIVIDER
                    || type == AccessibilityWindowInfo.TYPE_MAGNIFICATION_OVERLAY;
            boolean cover = system || w.getLayer() > above;
            if (cover && !system && top == null && windowShaped(r, stack, whole)) cover = false;
            if (cover) out.add(new int[]{r.left, r.top, r.right, r.bottom});
        }
        return out;
    }

    /** A rect that is a desktop window's own, or the whole display (the desktop itself). */
    private static boolean windowShaped(android.graphics.Rect r, List<WmClient.Task> stack,
                                        int[] whole) {
        if (Math.abs(r.left - whole[0]) <= 2 && Math.abs(r.top - whole[1]) <= 2
                && Math.abs(r.right - whole[2]) <= 2 && Math.abs(r.bottom - whole[3]) <= 2) {
            return true;
        }
        for (WmClient.Task t : stack) {
            if (Math.abs(r.left - t.left) <= 2 && Math.abs(r.top - t.top) <= 2
                    && Math.abs(r.right - t.right) <= 2 && Math.abs(r.bottom - t.bottom) <= 2) {
                return true;
            }
        }
        return false;
    }

    /** Run {@code work} on the daemon's client thread, if there is a client: whether there was. */
    boolean daemon(java.util.function.Consumer<WmClient> work) {
        final WmClient client = wm;
        if (client == null) return false;
        client.post(() -> work.accept(client));
        return true;
    }

    /** Reconcile now rather than at the next tick: a drag has just put a window somewhere. */
    void kick() {
        if (!running) return;
        main.removeCallbacks(reconcile);
        main.post(reconcile);
    }

    int captionPx(int taskId) {
        return captionHeight(taskId);
    }

    /**
     * An edge has been grabbed: the window comes to the front, as a click on it would, and
     * stops being maximised or snapped — the rect a later ▢ restores to is the one this
     * drag leaves.
     */
    void grabbed(int taskId) {
        maximized.remove(taskId);
        restoreBounds.remove(taskId);
        // The screen the window is on: another screen of the desktop has a stack of its own.
        WmClient.Task t = tasks.get(taskId);
        final int display = t != null && t.displayId > 0 ? t.displayId : desktopDisplayId;
        List<WmClient.Task> stack = display == desktopDisplayId ? lastStack : otherStacks.get(display);
        boolean top = stack != null && !stack.isEmpty() && stack.get(0).taskId == taskId;
        if (!top && wm != null) wm.post(() -> wm.front(display, taskId));
    }

    /**
     * A drag has just taken the window here. The bar follows at once rather than at the
     * next poll, so its buttons are never cut off by a window getting narrower under them.
     */
    void resizing(int taskId, int[] r) {
        WmClient.Task t = tasks.get(taskId);
        if (t == null) return;
        int px = captionHeight(taskId);
        t.left = r[0];
        t.top = r[1];
        t.right = r[2];
        t.bottom = r[3];
        t.appLeft = r[0];
        t.appTop = r[1] + px;
        t.appRight = r[2];
        t.appBottom = r[3];
        syncCaption(t);
    }

    /** The drag is over and the window stays at {@code r}. */
    void resized(int taskId, int[] r) {
        resizing(taskId, r);
        trace("resized task " + taskId + " -> " + r[0] + "," + r[1] + "," + r[2] + "," + r[3]);
    }

    /**
     * The smallest a drag may make this window, {@code {width, height}} in the desktop's
     * pixels: what the window manager will hold it to (see {@link ResizeGeometry#minSize}),
     * as the daemon read it off the task — its own minimum, and the display's default.
     *
     * Where the daemon did not send the default (an older one), it comes from the
     * framework's resource: in the PHONE's pixels, so through dp, as the window manager
     * takes it. The task's own minimum is never rescaled — the window manager applies the
     * parsed pixels as they are — and is unknown without the daemon: no outline then
     * promises less than the platform's default, and the window manager has the last word.
     */
    int[] minSize(int taskId) {
        WmClient.Task t = tasks.get(taskId);
        int base;
        if (t != null && t.defaultMinDp > 0) {
            base = (int) (t.defaultMinDp * density);    // as the window manager rounds it
        } else {
            float phone = android.content.res.Resources.getSystem().getDisplayMetrics().density;
            float scale = phone > 0f ? density / phone : density;
            base = Math.round(ResizeGeometry.MIN_SIZE_DP * density);
            try {
                int id = android.content.res.Resources.getSystem()
                        .getIdentifier("default_minimal_size_resizable_task", "dimen", "android");
                if (id != 0) {
                    base = Math.round(android.content.res.Resources.getSystem().getDimension(id)
                            * scale);
                }
            } catch (RuntimeException ignored) {
                // no such resource on this build: the AOSP value stands
            }
        }
        return ResizeGeometry.minSize(t != null ? t.minWidth : -1, t != null ? t.minHeight : -1,
                base, captionHeight(taskId) + px(48));
    }

    /**
     * How many times the daemon's client has connected ({@link WmClient#connections}), -1
     * with no client. Does not wait on a request in flight: safe from the main thread.
     */
    int daemonConnections() {
        final WmClient client = wm;
        return client != null ? client.connections() : -1;
    }

    // ── remembering where each window was left ─────────────────────────────

    /** Last rect seen for a live task, so a change can be told from a repeat. */
    private final Map<Integer, int[]> geometrySeen = new HashMap<>();
    /** When that rect was first seen — the settle clock. */
    private final Map<Integer, Long> geometrySince = new HashMap<>();
    /** Task ids whose current rect has already been written down. */
    private final Set<Integer> geometrySaved = new HashSet<>();

    /**
     * How long a window has to hold still before its position is worth keeping.
     *
     * A drag arrives here as a stream of distinct rects at the busy poll rate,
     * and a resize the same; writing each one would be a SharedPreferences
     * commit every 60ms for the length of the gesture, and the intermediate
     * positions are not what the user chose anyway. Comfortably longer than the
     * busy poll and shorter than "did it save?" — the user lets go, and by the
     * time they have moved the pointer it is recorded.
     */
    private static final long GEOMETRY_SETTLE_MS = 700L;

    /**
     * Write down where each window has come to rest, for
     * {@link LauncherActivity#windowBoundsFor} to open it at next time.
     *
     * This is done from the reconcile poll rather than from the drag handler
     * because the poll is the only place that sees ALL of it. Our own title bar
     * is one of several things that move a window: One UI's edge-resize, the
     * PC-side enforcer, the caption's own maximise and snap, and an app moving
     * itself all bypass {@link #dragHandler} entirely, and a memory that only
     * learned from our own drags would forget every one of them.
     *
     * Only tasks in {@code stack} are considered, which is already the right
     * set: freeform, visible, and not the desktop itself. A minimised window is
     * not in it, so a minimise cannot be mistaken for a move. Every screen's
     * windows at once, each remembered against its own display's size.
     */
    private void rememberGeometry(List<WmClient.Task> stack) {
        if (stack.isEmpty()) {
            geometrySeen.clear();
            geometrySince.clear();
            geometrySaved.clear();
            return;
        }
        if (!WindowMemory.enabled(this)) return;
        long now = SystemClock.uptimeMillis();
        for (WmClient.Task t : stack) {
            int[] rect = {t.left, t.top, t.right, t.bottom};
            int[] previous = geometrySeen.get(t.taskId);
            if (previous == null || !java.util.Arrays.equals(previous, rect)) {
                geometrySeen.put(t.taskId, rect);
                geometrySince.put(t.taskId, now);
                geometrySaved.remove(t.taskId);
                continue;
            }
            if (geometrySaved.contains(t.taskId)) continue;
            Long since = geometrySince.get(t.taskId);
            if (since == null || now - since < GEOMETRY_SETTLE_MS) continue;
            geometrySaved.add(t.taskId);
            // A Linux window is remembered by its app (its window class):
            // all of them are one activity, and Firefox should open where
            // Firefox was, not where the last Linux window was left.
            String key = LinuxWindowActivity.class.getName().equals(t.activity)
                    ? LinuxWindows.memoryKeyForTask(t.taskId)
                    : WindowMemory.keyFor(this, t.pkg, t.activity);
            if (key != null) {
                WindowMemory.remember(this, key,
                        new android.graphics.Rect(t.left, t.top, t.right, t.bottom),
                        displaySize(t.displayId));
            }
        }
        // A closed window's entries would otherwise be held for the life of the
        // service, and its task id can be handed to a different app later.
        geometrySeen.keySet().retainAll(tasks.keySet());
        geometrySince.keySet().retainAll(tasks.keySet());
        geometrySaved.retainAll(tasks.keySet());
    }

    /**
     * Height of One UI's own caption for this window, when we can see it.
     *
     * The platform's decoration is itself an accessibility window: same origin and width
     * as the task, only a caption tall. Matching its height is what stops a sliver of the
     * old title bar showing beneath ours.
     */
    private int measureCaption(AccessibilityWindowInfo host) {
        android.graphics.Rect r = new android.graphics.Rect();
        host.getBoundsInScreen(r);
        int h = r.height();
        if (h > px(CAPTION_MAX_DP)) return px(CAPTION_DP);   // that was the app window
        // Only ever grow to cover, never shrink to match. Once our bar exists it is itself
        // an accessibility window at the same origin and width as the platform's caption,
        // so a measurement can land on *us* — and a plain `return h` then latches the
        // height at whatever we last drew. Shrinking is what leaves a sliver of the old
        // title bar visible below ours; being a few px too tall costs nothing.
        return Math.max(h, px(CAPTION_DP));
    }

    /**
     * The platform's own caption window for this task: TYPE_APPLICATION, taskId -1, at the
     * task origin, task-wide, only a caption tall. Both the host we attach to and the thing
     * we measure, so our bar covers One UI's exactly.
     *
     * Returns null when it is not in the list this pass — which happens, transiently, for
     * roughly one task in two. Null means "not now", not "never": the caller keeps the bar
     * the task already has and tries again on the next pass.
     *
     * Ties break on the lowest window id so the result does not depend on the list order,
     * which is not stable between passes and would otherwise rebuild the caption endlessly.
     */
    private AccessibilityWindowInfo pickHost(List<AccessibilityWindowInfo> windows,
                                             WmClient.Task task) {
        AccessibilityWindowInfo decor = null;
        int taskHeight = task.bottom - task.top;
        android.graphics.Rect r = new android.graphics.Rect();
        for (AccessibilityWindowInfo w : windows) {
            if (w.getType() != AccessibilityWindowInfo.TYPE_APPLICATION) continue;
            w.getBoundsInScreen(r);
            // The host must span the FULL task width. Our surface is a child of the host
            // window's surface and is cropped to it: hosting on a narrower window yields a
            // bar clipped to that window even though the buffer is task-wide. Measured on
            // two-pane Settings — 705px buffer, composited 397..693. So an app using
            // activity embedding gets no caption rather than a half-covered one.
            if (Math.abs(r.left - task.left) > 2 || Math.abs(r.right - task.right) > 2) continue;
            if (r.top < task.top - 2 || r.top > task.appTop + 2) continue;
            // Caption-shaped only. There is deliberately NO fallback to the app window:
            // hosting there is below One UI's caption and therefore invisible, so falling
            // back does not degrade gracefully, it fails silently — and because this
            // window blinks out of the list for the odd pass, the fallback also caused a
            // rebuild every time it did, flipping the host back and forth forever.
            // Returning null instead means "keep what this task already has, try again".
            if (r.height() <= px(CAPTION_DP) * 3
                    && !isOurs(w)
                    && (decor == null || w.getId() < decor.getId())) {
                decor = w;
            }
        }
        return decor;
    }

    /**
     * The task's OWN app window: same rect as the task, and taller than any caption.
     *
     * This is the host on a shell that draws no caption window — see the class javadoc.
     * The height test is what keeps it honest: it excludes both a platform caption and
     * OUR bar, which is itself a window in this list at the same origin and width, and
     * which would otherwise be re-adopted as its own host on the pass after it attached.
     *
     * Matched on the task rect rather than on a package name because a window's package
     * costs a getRoot() round trip per window per pass, and the rect is already decisive:
     * a full-width, full-height window at the task's origin belongs to that task.
     *
     * Ties break on the lowest window id — the base window rather than a later child of
     * the same size (YouTube keeps two) — so the host does not change with list order,
     * which is not stable between passes and would rebuild the bar endlessly.
     */
    private AccessibilityWindowInfo appHost(List<AccessibilityWindowInfo> windows,
                                            WmClient.Task task) {
        return appHost(windows, task, false);
    }

    /**
     * {@link #appHost}; with {@code owned}, only a window whose content is the task's app's
     * now, read off its root. That costs a round trip per window, so it is for the rare pass
     * that moves a bar ({@link #followAppWindow}), where the rect alone is not enough: two
     * windows opened at the desktop's default place have the same one, and a bar moved by
     * the rect could land on another app's window.
     */
    private AccessibilityWindowInfo appHost(List<AccessibilityWindowInfo> windows,
                                            WmClient.Task task, boolean owned) {
        AccessibilityWindowInfo app = null;
        android.graphics.Rect r = new android.graphics.Rect();
        for (AccessibilityWindowInfo w : windows) {
            if (w.getType() != AccessibilityWindowInfo.TYPE_APPLICATION) continue;
            if (isOurs(w)) continue;
            w.getBoundsInScreen(r);
            if (Math.abs(r.left - task.left) > 2 || Math.abs(r.right - task.right) > 2) continue;
            if (Math.abs(r.top - task.top) > 2) continue;
            if (r.height() <= px(CAPTION_MAX_DP)) continue;  // a caption, or one of ours
            if (owned && (task.pkg == null || !task.pkg.equals(packageOf(w)))) continue;
            if (app == null || w.getId() < app.getId()) app = w;
        }
        return app;
    }

    /** The package whose content a window shows, or null where it cannot be read. */
    private static String packageOf(AccessibilityWindowInfo w) {
        try {
            android.view.accessibility.AccessibilityNodeInfo root = w.getRoot();
            if (root == null) return null;
            CharSequence p = root.getPackageName();
            return p == null ? null : p.toString();
        } catch (RuntimeException e) {
            return null;
        }
    }

    /** One of our own bars, by the title stamped on it in {@link #params}. */
    private static boolean isOurs(AccessibilityWindowInfo w) {
        CharSequence t = w.getTitle();
        return t != null && CAPTION_WINDOW_TITLE.contentEquals(t);
    }

    /**
     * The app window, but only once this task has waited HOST_GRACE_MS for a shell caption
     * window that never came.
     *
     * The clock starts on the first pass this task wanted a host and had none, and is
     * cleared the moment a shell caption does turn up, so a task that merely blinks never
     * reaches the grace. A task already wearing an app-window bar keeps returning here
     * (same window, so ensureCaption is a no-op) until pickHost finds something better.
     *
     * @return the host to attach to, or null meaning "not yet — keep waiting".
     */
    private AccessibilityWindowInfo hostOnAppWindow(List<AccessibilityWindowInfo> windows,
                                                    WmClient.Task task) {
        // Only ever dress an UNDRESSED window. A task that already has a bar is having its
        // shell caption blink out of the list — the normal case, not an absence — and
        // moving it to the app window and back on every blink rebuilds the surface twice a
        // second. Measured doing exactly that before this guard: 231 -> 233 -> 231 in nine
        // seconds. Keeping the bar it has is what the null-host path already does.
        if (captions.get(task.taskId) != null) return null;
        long now = SystemClock.uptimeMillis();
        boolean captionless = captionless(task.displayId);
        Long since = hostWaitSince.get(task.taskId);
        if (since == null) {
            hostWaitSince.put(task.taskId, now);
            if (!captionless) return null;
            since = now;
        }
        if (!captionless && now - since < HOST_GRACE_MS) return null;
        AccessibilityWindowInfo app = appHost(windows, task);
        if (app != null) {
            trace("no caption host for task " + task.taskId
                    + " after " + (now - since) + "ms — hosting on its app window"
                    + (captionless ? " (this display's shell draws none)" : ""));
            if (!hostDisplays.contains(task.displayId)) captionlessDisplays.add(task.displayId);
        }
        return app;
    }

    /**
     * Passes in a row a bar's app window has to be missing from the accessibility list before
     * its coming back counts as a new surface: one pass could be a blink.
     */
    private static final int AWAY_PASSES = 2;

    /**
     * Where a bar already on its task's app window should be now: another window to move to,
     * the same window to be put on again, or null to stay as it is.
     *
     * On a shell that draws no caption (Android 17 on the S25) the bar is part of the app's
     * own window surface, and an app can open another of its screens over that window, in
     * the same task: My Files opening the phone's storage settings does. The window
     * underneath stops, leaves this list, and its surface goes, and the bar with it; nothing
     * here used to look again, because a task that had a bar kept it (hostOnAppWindow). So
     * the bar follows: while its window is not listed it moves to the task's app window
     * that is. And the window that comes back from under the other one has a NEW surface,
     * which the bar is not part of, though its id is the same one: a bar whose window was
     * away for AWAY_PASSES passes or more is put on again, afresh.
     */
    private AccessibilityWindowInfo followAppWindow(List<AccessibilityWindowInfo> windows,
                                                    WmClient.Task task, Caption has) {
        AccessibilityWindowInfo own = null;
        for (AccessibilityWindowInfo w : windows) {
            if (w.getId() == has.windowId) {
                own = w;
                break;
            }
        }
        if (own == null) {
            has.awayPasses++;
            // Another of the task's windows, if it has one listed: ensureCaption moves the bar
            // there (its id differs). None: keep the bar, and look again next pass.
            AccessibilityWindowInfo other = appHost(windows, task, true);
            if (other != null) {
                trace("task " + task.taskId + ": its window " + has.windowId
                        + " has gone from view — the bar moves to window " + other.getId());
            }
            return other;
        }
        boolean back = has.awayPasses >= AWAY_PASSES;
        has.awayPasses = 0;
        if (!back) return null;
        trace("task " + task.taskId + ": its window " + has.windowId
                + " is back — the bar is put on it again");
        has.windowId = -1;     // so ensureCaption builds it afresh on the same window
        return own;
    }

    /**
     * Attach the bar INSIDE One UI's own caption window for this task.
     *
     * This is the whole design, and everything good about it follows from where the surface
     * lives rather than from code here. Inside the platform's caption window our surface is
     * a descendant of the task, so it moves with the window, clips with it, stacks with it,
     * and disappears behind whatever the window disappears behind — all for free, at the
     * compositor's expense rather than ours. There is no lag because nothing has to
     * reposition it, and no occlusion logic because nothing has to compute it.
     *
     * The alternatives were both tried and are both worse:
     *  - the app's own window: also glued, but permanently BELOW One UI's caption, which is
     *    a sibling of the app window in the task's decor container at z=30000. Invisible.
     *  - the DISPLAY's accessibility overlay: always visible, but above every app window, so
     *    it has to be moved by the reconcile loop (visible lag when dragging) and manually
     *    cropped against the windows in front (a rectangle cannot express an occluder that
     *    lands in the middle of a bar, so bars end up visibly cut).
     *
     * The one weakness is that the host window is not always in the accessibility window
     * list — measured missing for roughly one task in two, transiently. That is what made
     * captions "sometimes not appear", and it is a retry problem, not a design problem:
     * pickHost is re-evaluated every pass and this attaches as soon as the window shows up.
     */
    /**
     * Keep an existing bar's title and size current. Deliberately independent of the host
     * window, so a resize lands even on the passes where the host is not in the list.
     *
     * @return true if the bar is now correct and needs no rebuild.
     */
    private boolean syncCaption(WmClient.Task task) {
        Caption c = captions.get(task.taskId);
        if (c == null) return false;
        c.title.setText(labelFor(task));

        int width = task.right - task.left;
        int height = captionHeight(task.taskId);
        if (c.width == width && c.height == height) return true;
        fitBar(c, width);
        if (!relayout(c.host, width, height)) return false;   // caller rebuilds
        c.width = width;
        c.height = height;
        moved = true;                                          // a resize is motion
        return true;
    }

    private void ensureCaption(AccessibilityWindowInfo host, WmClient.Task task, boolean onApp) {
        int id = host.getId();
        int width = task.right - task.left;
        int height = captionHeight(task.taskId);
        Caption c = captions.get(task.taskId);

        // Already correct, and still on the window we think it is.
        if (c != null && c.windowId == id && c.width == width && c.height == height) return;
        if (c != null) {
            release(c);
            captions.remove(task.taskId);
        }

        try {
            Caption made = build(task, width, height);
            if (made == null) return;
            SurfaceControl sc = surfaceOf(made);
            if (sc == null) {
                release(made);
                return;
            }
            // Host-relative, and the host is not always at the task's origin. One UI's
            // caption window is (offset 0), but an app window on a shell without captions
            // may start below the strip we reserved, and a bar pinned to its top-left
            // would then sit ON the app's content with the strip left empty above it.
            // Measure the offset instead of assuming it; the surface is cropped to the
            // TASK, not to the host, so a negative y is legal and lands in the strip.
            android.graphics.Rect hb = new android.graphics.Rect();
            host.getBoundsInScreen(hb);
            final float dy = task.top - hb.top;
            attachAccessibilityOverlayToWindow(id, sc);
            // The attach only reparents and marks the surface trusted — it never shows it.
            // In normal SurfaceControlViewHost use the host SurfaceView does that
            // (SurfaceView#setChildSurfacePackage calls show). Nothing does it for an
            // accessibility overlay, so the surface sits in the tree permanently
            // "hidden by ... layer flag". We own the layer, so we show it ourselves and
            // lift it above the host's own content.
            new SurfaceControl.Transaction()
                    .setVisibility(sc, true)          // show() is @hide; this is the public one
                    .setLayer(sc, Integer.MAX_VALUE)
                    .setPosition(sc, 0f, dy)          // host-relative: the task moves us
                    .apply();
            made.windowId = id;
            made.onApp = onApp;
            // dy is the strip's share of the bar: above the host's top, over nothing.
            made.over = onApp ? Math.max(0, height + Math.round(dy)) : 0;
            captions.put(task.taskId, made);
            // The real caption now covers the platform's — retire the launch curtain and
            // stop curtaining this task (a later host blink-out must not re-cover it).
            noCurtain.add(task.taskId);
            hideCurtain(task.taskId);
            moved = true;          // a resize is motion too — keep polling fast
            trace("attached window=" + id + " task=" + task.taskId
                    + " w=" + width + " h=" + height + " sc=" + sc.isValid());
        } catch (Throwable t) {
            trace("attach failed task=" + task.taskId + ": " + t);
        }
    }

    private static SurfaceControl surfaceOf(Caption c) {
        return c.host == null || c.host.getSurfacePackage() == null
                ? null : c.host.getSurfacePackage().getSurfaceControl();
    }

    private Caption build(WmClient.Task task, int width, int height) {
        Display display = getSystemService(android.hardware.display.DisplayManager.class)
                .getDisplay(task.displayId);
        // Views MUST be inflated against the target display's Context, not the service's.
        // The service's resources describe the phone panel (~450dpi); the desktop runs at
        // its own — 160dpi on a 1x screen, 320 on a Retina one. Using the wrong one scales
        // every sp/dp by up to ~2.8 and the caption comes out enormous.
        final android.content.Context ui = createDisplayContext(display);

        Caption c = new Caption();
        c.taskId = task.taskId;
        c.width = width;
        c.height = height;
        c.host = newHost(display);
        if (c.host == null) return null;

        DexTheme theme = DexTheme.of(this);
        LinearLayout bar = new LinearLayout(ui);
        bar.setOrientation(LinearLayout.HORIZONTAL);
        bar.setGravity(Gravity.CENTER_VERTICAL);
        // Always opaque: this strip is inside the app's own window surface, so
        // anything see-through here would show the app, not the desktop. In
        // Paper mode it carries the same grain as the rest of the chrome.
        bar.setBackground(theme.surface(theme.caption, 0f));
        bar.setPadding(px(10), 0, 0, 0);
        // The strip is the window's move handle — its drag listener is attached
        // below — so it says so. Whether a pointer resolves at all here is the
        // one open question in this file: the bar lives in a
        // SurfaceControlViewHost reparented into the APP's window surface, not
        // in a window of ours, and if hover does not cross that boundary the
        // platform arrow simply stands. That is an acceptable outcome; nothing
        // else depends on it.
        DexCursors.apply(bar, DexCursors.ROLE_GRAB);

        // The widget detour's window is an alert box waiting for an answer: ✕ is all it
        // gets (see below).
        final boolean detour = WidgetDetourActivity.isDetourTask(task.taskId);

        // Back and More at the left, then the app's icon and name: what the computer's own
        // window for an app has at its left (apps/win/frame.rs), and Back works as it does
        // there — to this window's app, whichever window had the keyboard (onBack). The
        // padding goes, so Back sits in the corner as the close button does in the other.
        View more = null;
        if (!detour) {
            bar.setPadding(0, 0, 0, 0);
            bar.addView(glyphButton(ui, CaptionGlyph.BACK, getString(R.string.lx_back),
                    v -> onBack(task)), navParams(height));
            more = glyphButton(ui, CaptionGlyph.MORE, getString(R.string.cap_more),
                    v -> onMore(task, v));
            bar.addView(more, navParams(height));
        }
        android.graphics.drawable.Drawable icon = iconFor(task);
        android.widget.ImageView iv = null;
        if (icon != null) {
            iv = new android.widget.ImageView(ui);
            iv.setImageDrawable(icon);
            iv.setScaleType(android.widget.ImageView.ScaleType.FIT_CENTER);
            LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(px(16), px(16));
            lp.leftMargin = detour ? 0 : px(4);
            lp.rightMargin = px(8);
            bar.addView(iv, lp);
        }

        c.title = new TextView(ui);
        c.title.setText(labelFor(task));
        c.title.setTextColor(theme.textDim);
        // Absolute px against the desktop display: the strip is sized in its pixels (px),
        // so the text has to be sized in the same space rather than in scaled sp.
        c.title.setTextSize(TypedValue.COMPLEX_UNIT_PX, px(13));
        c.title.setSingleLine(true);
        bar.addView(c.title, new LinearLayout.LayoutParams(0,
                LinearLayout.LayoutParams.WRAP_CONTENT, 1f));

        // Snap to half the display, left or right — the same controls the commercial DeX
        // exposes from its title-bar dropdown, as explicit buttons here (a PopupWindow inside
        // a SurfaceControlViewHost on a virtual display is unreliable; buttons are not).
        //
        // The widget detour's window is an alert box waiting for an answer, so it gets none
        // of them. Snapping and maximising resize a dialog that will not grow, and — is
        // worse than useless: onMinimise HIDES the task, a hidden dialog delivers no result,
        // and the add would hang with an allocated widget id nobody can reach. ✕ stays,
        // because ours is a real close (wmd removeTask, not One UI's hide), which the detour
        // turns into a clean cancel.
        View sound = null;
        View snapLeft = null;
        View snapRight = null;
        View minimise = null;
        View maximise = null;
        if (!detour) {
            // Where the phone's sound plays, before the window's own buttons, as the
            // computer's window has it: the desktop's sound menu, under this button.
            sound = glyphButton(ui, CaptionGlyph.SOUND, getString(R.string.cap_sound),
                    v -> onSound(task, v));
            bar.addView(sound, navParams(height));
            snapLeft = button(ui, "◧", false, v -> onSnapLeft(task));
            bar.addView(snapLeft, buttonParams(height));
            snapRight = button(ui, "◨", false, v -> onSnapRight(task));
            bar.addView(snapRight, buttonParams(height));
            minimise = button(ui, "—", false, v -> onMinimise(task));
            bar.addView(minimise, buttonParams(height));
            maximise = button(ui, "▢", false, v -> onMaximise(task));
            bar.addView(maximise, buttonParams(height));
        }
        bar.addView(button(ui, "✕", true, v -> onClose(task)), buttonParams(height));
        bar.setOnTouchListener(dragHandler(c, task));

        // Least needed first: the icon says nothing the name does not; the snaps have the
        // edges and a drag; the sound has the taskbar's own menu; minimise and More before
        // maximise, which is how a narrow window is made wide again.
        c.yielding = new View[]{iv, snapRight, snapLeft, sound, minimise, more, maximise};
        c.detour = detour;
        c.fixedWidth = bar.getPaddingLeft() + bar.getPaddingRight();
        for (int i = 0; i < bar.getChildCount(); i++) {
            View child = bar.getChildAt(i);
            if (child == c.title) continue;
            LinearLayout.LayoutParams lp = (LinearLayout.LayoutParams) child.getLayoutParams();
            c.fixedWidth += lp.width + lp.leftMargin + lp.rightMargin;
        }
        fitBar(c, width);

        setView(c.host, bar, width, height);
        return c;
    }

    /** The least a bar leaves for the window's name, which is also where it is dragged by. */
    private static final int DRAG_ROOM_DP = 48;

    /**
     * Fit the bar's controls to a window {@code width} wide. They are fixed widths, and on a
     * narrow window — Android lets one be narrower than all eight and the icon — the last
     * would be pushed off the bar's end, and ✕ is the last. So the least needed make way, in
     * {@link Caption#yielding}'s order, until what is left fits with a strip to drag by;
     * Back and ✕ always stay. Shown again as the window widens.
     */
    private void fitBar(Caption c, int width) {
        if (c.yielding == null) return;
        int[] widths = new int[c.yielding.length];
        for (int i = 0; i < widths.length; i++) {
            View v = c.yielding[i];
            if (v == null) continue;
            LinearLayout.LayoutParams lp = (LinearLayout.LayoutParams) v.getLayoutParams();
            widths[i] = lp.width + lp.leftMargin + lp.rightMargin;
        }
        boolean[] shown = CaptionMath.shown(c.fixedWidth, widths, px(DRAG_ROOM_DP), width);
        boolean iconShown = false;
        for (int i = 0; i < c.yielding.length; i++) {
            View v = c.yielding[i];
            if (v == null) continue;
            int vis = shown[i] ? View.VISIBLE : View.GONE;
            if (v.getVisibility() != vis) v.setVisibility(vis);
            if (i == 0) iconShown = shown[i];
        }
        // With no icon in front of it, the name keeps the icon's gap from More.
        int pad = iconShown || c.detour ? 0 : px(6);
        if (c.title.getPaddingLeft() != pad) c.title.setPadding(pad, 0, 0, 0);
    }

    /**
     * A SurfaceControlViewHost needs an InputTransferToken. Which one is right depends
     * entirely on where the surface is going to live.
     *
     * For an overlay attached to a WINDOW it must belong to a live window, so that
     * WindowlessWindowManager#addToDisplay -> IWindowSession#grantInputChannel accepts it;
     * a freshly-minted Binder fails in the worst possible way, with the constructor and the
     * attach both succeeding and the surface simply never appearing in the layer tree.
     *
     * For an overlay attached to a DISPLAY — what we do now — a NEW token is correct, and
     * borrowing one is actively wrong: the borrowed token parents our surface under that
     * window, and the reparent onto the display's overlay layer then leaves it with no
     * parent at all. Same silent symptom, opposite cause.
     */
    private SurfaceControlViewHost newHost(Display display) {
        Object token = anchorToken(display);
        if (token == null) {
            if (ticks % 25 == 0) trace("no host token yet");
            return null;
        }
        try {
            return SurfaceControlViewHost.class
                    .getConstructor(android.content.Context.class, Display.class,
                            Class.forName("android.window.InputTransferToken"))
                    .newInstance(this, display, token);
        } catch (Throwable t) {
            trace("SurfaceControlViewHost failed: " + t);
            return null;
        }
    }

    /**
     * 1x1 invisible windows that exist only to own a valid host token: one per display a
     * bar is drawn on, the desktop's first screen and each of its other screens.
     */
    private final SparseArray<View> anchors = new SparseArray<>();

    /**
     * Our own token source, so captions do not depend on the launcher Activity being up.
     * An AccessibilityService may add TYPE_ACCESSIBILITY_OVERLAY windows without
     * SYSTEM_ALERT_WINDOW, and a window context binds it to the desktop display.
     *
     * The anchor draws nothing and takes no input; only its InputTransferToken matters.
     * A window overlay needs a token belonging to a LIVE window — a freshly minted Binder,
     * or a fresh InputTransferToken, fails in the worst possible way: the constructor and
     * the attach both succeed and the surface never appears in the layer tree.
     */
    private Object anchorToken(Display display) {
        try {
            int id = display.getDisplayId();
            View anchorView = anchors.get(id);
            if (anchorView == null) {
                // A display that is gone takes its anchor's window with it; its entry
                // goes here, the next time any anchor is asked for.
                dropGoneAnchors();
                android.content.Context ctx = createDisplayContext(display)
                        .createWindowContext(
                                WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY, null);
                View v = new View(ctx);
                WindowManager.LayoutParams lp = new WindowManager.LayoutParams(
                        1, 1, WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
                        WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE
                                | WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE,
                        PixelFormat.TRANSLUCENT);
                ctx.getSystemService(WindowManager.class).addView(v, lp);
                anchors.put(id, v);
                anchorView = v;
                trace("anchor added on display " + id);
            }
            android.view.AttachedSurfaceControl root = anchorView.getRootSurfaceControl();
            return root == null ? null : root.getInputTransferToken();
        } catch (Throwable t) {
            trace("anchor failed: " + t);
            return null;
        }
    }

    /** The anchors of displays that no longer exist. */
    private void dropGoneAnchors() {
        android.hardware.display.DisplayManager dm =
                getSystemService(android.hardware.display.DisplayManager.class);
        for (int i = anchors.size() - 1; i >= 0; i--) {
            if (dm != null && dm.getDisplay(anchors.keyAt(i)) != null) continue;
            removeAnchor(anchors.valueAt(i));
            anchors.removeAt(i);
        }
    }

    private static void removeAnchor(View anchorView) {
        try {
            anchorView.getContext().getSystemService(WindowManager.class)
                    .removeViewImmediate(anchorView);
        } catch (Throwable ignored) {
        }
    }

    private void dropAnchor() {
        for (int i = 0; i < anchors.size(); i++) removeAnchor(anchors.valueAt(i));
        anchors.clear();
    }

    /**
     * Only {@code setView(View, int, int)} is public, and it builds LayoutParams with
     * {@code flags = 0} — i.e. a focusable window. We want FLAG_NOT_FOCUSABLE so keyboard
     * focus stays with the app while touch still lands on the strip (input dispatch does
     * not require focus for touch). The LayoutParams overload that would let us say so is
     * {@code @hide}, so try it reflectively and fall back to the public one.
     */
    private static void setView(SurfaceControlViewHost host, View view, int w, int h) {
        try {
            SurfaceControlViewHost.class
                    .getMethod("setView", View.class, WindowManager.LayoutParams.class)
                    .invoke(host, view, params(w, h));
            return;
        } catch (Throwable ignored) {
            // hidden-API enforcement or a signature change — public path below still works
        }
        host.setView(view, w, h);
    }

    private static WindowManager.LayoutParams params(int w, int h) {
        WindowManager.LayoutParams lp = new WindowManager.LayoutParams(
                w, h, WindowManager.LayoutParams.TYPE_APPLICATION,
                WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE,
                PixelFormat.TRANSLUCENT);
        // So a host picker can recognise our own bars in the window list — see isOurs.
        // The field is @hide, hence the reflection, and the whole thing is optional: if it
        // does not land, or an embedded hierarchy never surfaces the title, every picker
        // still rejects our bars on height. This is only ever a second, cheaper filter.
        accessibilityTitle(lp, CAPTION_WINDOW_TITLE);
        return lp;
    }

    /** The @hide title the accessibility window list reports a window of ours by. */
    static void accessibilityTitle(WindowManager.LayoutParams lp, CharSequence title) {
        try {
            WindowManager.LayoutParams.class.getField("accessibilityTitle").set(lp, title);
        } catch (Throwable ignored) {
            // optional — see params
        }
    }

    /**
     * Resize an existing bar in place.
     *
     * Rebuilding instead would need the host window, and the host is missing on a fair
     * share of passes — so a window resized while it is missing would keep a bar at the old
     * width. The surface is then clipped to the (narrower) window and the buttons, which
     * sit at the right end, simply vanish until the window is widened again.
     *
     * Note the public {@code relayout(int,int)} builds LayoutParams with {@code flags = 0},
     * i.e. a FOCUSABLE window — the same trap as {@code setView}. Every resize would hand
     * the bar keyboard focus and take it from the app. Prefer the LayoutParams overload.
     *
     * @return false if the host cannot be resized, in which case the caller rebuilds.
     */
    private static boolean relayout(SurfaceControlViewHost host, int w, int h) {
        if (host == null) return false;
        try {
            SurfaceControlViewHost.class
                    .getMethod("relayout", WindowManager.LayoutParams.class)
                    .invoke(host, params(w, h));
            return true;
        } catch (Throwable ignored) {
            // fall through to the public form
        }
        try {
            host.relayout(w, h);
            return true;
        } catch (Throwable t) {
            return false;
        }
    }

    /**
     * The desktop display's density, as a multiple of 160 dpi — what every size in here is
     * drawn at. This was written when the desktop ran at 1.0 and px was dp; a display the
     * desktop app fits to a Retina screen runs at 2.0, and a bar sized at 1.0 there is half
     * a title bar with One UI's own showing underneath. Followed every pass, see
     * {@link #trackDensity}.
     */
    private float density = 1f;

    /** dp → px on the desktop display. */
    private int px(int dp) {
        return Math.round(dp * density);
    }

    /**
     * Follow the desktop display's density. On a change — the Display size setting, a new
     * session on a different computer screen — the bars and the heights measured for them
     * are in the old pixels, so they are dropped and the next pass builds them again.
     *
     * Read off the Display (getRealMetrics), which is current the moment `wm density`
     * lands: the service's own Resources describe the phone panel, and a display
     * context's would be one more Context per pass.
     */
    private void trackDensity(int display) {
        float d;
        try {
            Display disp = getSystemService(android.hardware.display.DisplayManager.class)
                    .getDisplay(display);
            if (disp == null) return;
            android.util.DisplayMetrics dm = new android.util.DisplayMetrics();
            disp.getRealMetrics(dm);
            d = dm.densityDpi / 160f;
        } catch (Throwable t) {
            return;
        }
        if (d <= 0f || d == density) return;
        density = d;
        for (int i = 0; i < captions.size(); i++) release(captions.valueAt(i));
        captions.clear();
        captionHeights.clear();
        trace("desktop density " + d + " — captions dropped for rebuild");
    }

    private LinearLayout.LayoutParams buttonParams(int height) {
        // 46px under the Windows 11 shell, which is the width its own caption
        // buttons are; ours is narrower because the DeX strip carries five.
        return new LinearLayout.LayoutParams(px(DexTheme.of(this).win11 ? 46 : 38), height);
    }

    /**
     * Back, More and Sound: narrower than the window's own buttons, as the computer's
     * window has them (40 to its 46, apps/win/frame.rs) — eight buttons have to leave a
     * phone-sized window some room for its name.
     */
    private LinearLayout.LayoutParams navParams(int height) {
        return new LinearLayout.LayoutParams(px(DexTheme.of(this).win11 ? 40 : 34), height);
    }

    /**
     * A caption control drawn as a mark rather than set as text — Back, More, Sound (see
     * CaptionGlyph) — with the same fills as {@link #button}. No tooltip: a tooltip is a
     * popup window, and this bar has no window of ours to hang one from.
     */
    private View glyphButton(android.content.Context ui, int kind, String label,
                             View.OnClickListener onClick) {
        DexTheme theme = DexTheme.of(this);
        android.widget.ImageView b = new android.widget.ImageView(ui);
        b.setImageDrawable(new CaptionGlyph(kind, px(16), Math.max(1f, 1.4f * density),
                theme.textDim));
        b.setScaleType(android.widget.ImageView.ScaleType.CENTER);
        b.setContentDescription(label);
        b.setOnClickListener(onClick);
        StateListDrawable bg = new StateListDrawable();
        bg.addState(new int[]{android.R.attr.state_pressed}, new ColorDrawable(theme.hover));
        bg.addState(new int[]{android.R.attr.state_hovered}, new ColorDrawable(theme.hover));
        bg.addState(new int[0], new ColorDrawable(0x00000000));
        b.setBackground(bg);
        DexCursors.apply(b, DexCursors.ROLE_HAND);
        return b;
    }

    /** component -> its icon, as the bars show it: an app's icon does not change while it runs. */
    private final Map<String, android.graphics.drawable.Drawable.ConstantState> icons =
            new HashMap<>();

    /**
     * The app's icon for its bar, where the computer's window shows it: the activity's own,
     * else the app's; a Linux app's window, its own window's. Null when there is none to show.
     * A fresh drawable each time — one drawable in two bars (a rebuild, the same app twice)
     * would have two views fighting over its bounds.
     */
    private android.graphics.drawable.Drawable iconFor(WmClient.Task task) {
        if (LinuxWindowActivity.class.getName().equals(task.activity)) {
            android.graphics.Bitmap b = LinuxWindows.iconForTask(task.taskId);
            return b == null ? null : new android.graphics.drawable.BitmapDrawable(getResources(), b);
        }
        if (task.pkg == null || task.pkg.isEmpty()) return null;
        String key = task.pkg + "/" + task.activity;
        android.graphics.drawable.Drawable.ConstantState kept = icons.get(key);
        if (kept != null) return kept.newDrawable(getResources()).mutate();
        if (icons.containsKey(key)) return null;      // asked before: it has none
        android.graphics.drawable.Drawable d = null;
        PackageManager pm = getPackageManager();
        if (task.activity != null && !task.activity.isEmpty() && !"?".equals(task.activity)) {
            try {
                d = pm.getActivityIcon(new ComponentName(task.pkg, task.activity));
            } catch (Exception ignored) {
                // aliases and non-exported entry points can fail to resolve
            }
        }
        if (d == null) {
            try {
                d = pm.getApplicationIcon(task.pkg);
            } catch (Exception ignored) {
            }
        }
        // One that cannot be copied is not kept: it is looked up again for the next bar.
        if (d == null) {
            icons.put(key, null);
        } else if (d.getConstantState() != null) {
            icons.put(key, d.getConstantState());
        }
        return d;
    }

    /**
     * One caption control.
     *
     * {@code close} marks the ✕, and only matters under the Windows 11 shell:
     * a red close button is the one piece of that title bar everybody can name,
     * and it is also a real affordance — the destructive control being the one
     * you cannot hit by accident without seeing it go red first.
     *
     * The fills are a StateListDrawable rather than a ripple: this view lives
     * in a SurfaceControlViewHost reparented into the app's own window surface,
     * where whether hover crosses the boundary at all is the open question of
     * this file (see build). Pressed does cross it, so the button is never
     * silent even where hover turns out not to resolve.
     */
    private TextView button(android.content.Context ui, String glyph, boolean close,
                            View.OnClickListener onClick) {
        DexTheme theme = DexTheme.of(this);
        TextView b = new TextView(ui);
        b.setText(glyph);
        b.setTextSize(TypedValue.COMPLEX_UNIT_PX, px(12));
        b.setGravity(Gravity.CENTER);
        b.setOnClickListener(onClick);

        boolean hot = close && theme.win11;
        int lit = hot ? 0xFFc42b1c : theme.hover;
        StateListDrawable bg = new StateListDrawable();
        bg.addState(new int[]{android.R.attr.state_pressed}, new ColorDrawable(lit));
        bg.addState(new int[]{android.R.attr.state_hovered}, new ColorDrawable(lit));
        bg.addState(new int[0], new ColorDrawable(0x00000000));
        b.setBackground(bg);
        b.setTextColor(hot
                // white on the red, in both themes — the fill is the same red
                // either way, so the ink over it cannot follow the palette
                ? new ColorStateList(
                        new int[][]{{android.R.attr.state_pressed},
                                {android.R.attr.state_hovered}, {}},
                        new int[]{0xFFffffff, 0xFFffffff, theme.textDim})
                : ColorStateList.valueOf(theme.textDim));

        DexCursors.apply(b, DexCursors.ROLE_HAND);
        return b;
    }

    /**
     * Drag the window by its title bar.
     *
     * The bar is a child of the app's window surface, so it travels with the task for
     * free — we only have to move the task. Bounds are pushed through the daemon's MOVE,
     * which uses applyTransaction (measured 2.49 ms on this device) rather than a
     * transition: transitions serialize behind one another and cannot be issued per
     * frame, applyTransaction can.
     *
     * Latest-wins coalescing, never drop: the final frame of a gesture carries the final
     * position, so discarding it would leave the window short of where it was released.
     */
    private View.OnTouchListener dragHandler(Caption caption, WmClient.Task task) {
        return new View.OnTouchListener() {
            private int grabDx, grabDy;
            private boolean dragging;
            private int wantX, wantY;
            private boolean pending;
            /** Uptime of the last tap that was a tap, not a drag. 0 = no tap pending. */
            private long lastTap;
            private int lastTapX, lastTapY;
            /**
             * Whether this display's shell moves a window's picture with its bounds, decided
             * at each press. Where it does not (no shell caption on the display — the S25 on
             * Android 17 has no desktop decor there at all), MOVE changes the bounds and the
             * picture stays put: the window is dragged as an outline and moved once, by a
             * transition, on release — the edges' own way (ResizeEdges).
             */
            private boolean follows = true;
            private ResizeEdges.Outline outline;

            @Override
            public boolean onTouch(View v, android.view.MotionEvent e) {
                int rawX = (int) e.getRawX();
                int rawY = (int) e.getRawY();
                switch (e.getActionMasked()) {
                    case android.view.MotionEvent.ACTION_DOWN:
                        // Double-click the bar to maximise/restore, as on Windows. Only the
                        // empty space gets here: the buttons are child views and consume
                        // their own taps, so this cannot fire from ✕ or ▢. The title is a
                        // plain TextView, not clickable, so it counts as empty space.
                        if (lastTap != 0
                                && SystemClock.uptimeMillis() - lastTap <= DOUBLE_TAP_MS
                                && Math.abs(rawX - lastTapX) <= px(DOUBLE_TAP_SLOP_DP)
                                && Math.abs(rawY - lastTapY) <= px(DOUBLE_TAP_SLOP_DP)) {
                            lastTap = 0;          // consumed: a third tap starts a new pair
                            dragging = false;
                            onMaximise(task);
                            return true;
                        }
                        // The window as the last poll saw it, not as it was when this bar was
                        // built: a snap, a maximise or a drag of an edge since then moved it
                        // without telling this listener, and a grab measured from the old
                        // corner makes the window jump there on the first move.
                        WmClient.Task now = tasks.get(task.taskId);
                        if (now != null) {
                            task.left = now.left;
                            task.top = now.top;
                            task.right = now.right;
                            task.bottom = now.bottom;
                        }
                        grabDx = rawX - task.left;
                        grabDy = rawY - task.top;
                        dragging = false;
                        // A drag whose release never came — a stream that ended without an
                        // UP — must not leave its outline on the desktop for good.
                        if (outline != null) {
                            outline.hide();
                            outline = null;
                        }
                        follows = !captionless(task.displayId);
                        wm.post(() -> wm.front(task.displayId, task.taskId));
                        return true;
                    case android.view.MotionEvent.ACTION_MOVE:
                        if (!dragging
                                && Math.abs(rawX - (task.left + grabDx)) < px(TOUCH_SLOP_DP)
                                && Math.abs(rawY - (task.top + grabDy)) < px(TOUCH_SLOP_DP)) {
                            return true;   // still a tap; let the buttons win
                        }
                        dragging = true;
                        // Dragging a maximised window ungrips it, so the maximise button goes
                        // back to "maximise" and does not try to restore to a stale rect.
                        maximized.remove(task.taskId);
                        // No surface move here. The bar lives inside the task, so moving
                        // the task moves it — the compositor keeps them together with no
                        // lag and nothing for us to synchronise.
                        if (follows) {
                            send(rawX - grabDx, rawY - grabDy);
                        } else {
                            showOutline(rawX - grabDx, rawY - grabDy);
                        }
                        return true;
                    case android.view.MotionEvent.ACTION_UP:
                    case android.view.MotionEvent.ACTION_CANCEL:
                        if (dragging) {
                            if (follows) {
                                send(rawX - grabDx, rawY - grabDy);   // replay the last point
                            } else {
                                moveTo(rawX - grabDx, rawY - grabDy);
                            }
                            dragging = false;
                            lastTap = 0;   // a drag is not half of a double-click
                            return true;
                        }
                        // Remember it as the first half of a possible double-click. Doing
                        // this on UP rather than DOWN is what makes a drag-then-tap not
                        // count as one.
                        lastTap = SystemClock.uptimeMillis();
                        lastTapX = rawX;
                        lastTapY = rawY;
                        return false;      // a tap — let onClick run
                }
                return false;
            }

            private void send(int x, int y) {
                wantX = x;
                wantY = y;
                if (pending) return;       // a pump is already in flight; it will see the
                pending = true;            // newest position when it drains
                wm.post(this::pump);
            }

            private void pump() {
                int x, y;
                synchronized (this) {
                    x = wantX;
                    y = wantY;
                    pending = false;
                }
                wm.move(task.displayId, task.taskId, x, y);
                task.left = x;
                task.top = y;
            }

            /** The window's own size, at {@code x, y}: where the outline is. */
            private int[] rectAt(int x, int y) {
                return new int[]{x, y, x + (task.right - task.left), y + (task.bottom - task.top)};
            }

            private void showOutline(int x, int y) {
                if (outline == null) {
                    outline = new ResizeEdges.Outline(overlayContext(task.displayId),
                            Math.round(2 * density));
                }
                outline.show(rectAt(x, y));
            }

            /**
             * The move itself, in one transition: on a shell that does not follow a bare
             * bounds change, a transition's finish is what puts a window's picture where
             * its bounds are. The caption strip goes with it, as RESIZE sets both.
             */
            private void moveTo(int x, int y) {
                if (outline != null) {
                    outline.hide();
                    outline = null;
                }
                final int[] r = rectAt(x, y);
                final int display = task.displayId;
                final int id = task.taskId;
                final int px = captionHeight(id);
                task.left = r[0];
                task.top = r[1];
                task.right = r[2];
                task.bottom = r[3];
                wm.post(() -> wm.resize(display, id, r[0], r[1], r[2], r[3], px));
                kick();
            }
        };
    }

    /** Movement under this is a click on the bar, not the start of a drag. */
    private static final int TOUCH_SLOP_DP = 6;

    /** Two taps this close together, in time and in space, are a double-click. */
    private static final long DOUBLE_TAP_MS =
            android.view.ViewConfiguration.getDoubleTapTimeout();
    /**
     * In the desktop display's dp — the scaled value from ViewConfiguration describes the
     * phone panel (~450dpi) and would be ~3x too large here. Deliberately looser than
     * TOUCH_SLOP_DP: a double-click is aimed once and clicked twice, and a few px of drift
     * between the two must not lose the gesture.
     */
    private static final int DOUBLE_TAP_SLOP_DP = 24;

    /**
     * Window title: the top activity's label, falling back to the application
     * label and finally the package name.
     *
     * Activity first because that is what a window is — most apps leave the
     * activity label unset and {@code ActivityInfo#loadLabel} then returns the
     * application label anyway, so this only differs where the app meant it to
     * (our own Settings window is titled "Settings", not "Open Android DeX").
     */
    private String labelFor(WmClient.Task task) {
        // A Linux app's window: its own title, which changes as the app goes
        // (a document's name, a page's) — every one of them is the same activity.
        if (LinuxWindowActivity.class.getName().equals(task.activity)) {
            String title = LinuxWindows.titleForTask(task.taskId);
            if (title != null) return title;
        }
        PackageManager pm = getPackageManager();
        if (task.activity != null && !task.activity.isEmpty() && !"?".equals(task.activity)) {
            try {
                return pm.getActivityInfo(
                        new ComponentName(task.pkg, task.activity), 0).loadLabel(pm).toString();
            } catch (Exception ignored) {
                // aliases and non-exported entry points can fail to resolve
            }
        }
        try {
            return pm.getApplicationLabel(pm.getApplicationInfo(task.pkg, 0)).toString();
        } catch (Exception e) {
            return task.pkg;
        }
    }

    // ── caption actions ────────────────────────────────────────────────────

    /**
     * ✕ — a real close (wmd removeTask), not One UI's hide.
     *
     * Our own windows that would end something running — Linux, Docker, File
     * transfer, a Linux app's — are ASKED rather than closed, and close
     * themselves once the user confirms (OwnWindows.askToClose). Everything
     * else, including our own Settings window, closes here as before.
     */
    private void onClose(WmClient.Task task) {
        final int display = task.displayId;
        final int id = task.taskId;
        if (getPackageName().equals(task.pkg) && OwnWindows.askToClose(this, id, task.activity)) {
            return;
        }
        wm.post(() -> {
            wm.unstrip(display, id);
            wm.close(id);
        });
    }

    // ── Back, More and Sound: what the computer's window for an app has too ──

    /** Ctrl, as a key held with another: the left one, which is what a keyboard sends. */
    private static final int CTRL = android.view.KeyEvent.META_CTRL_ON
            | android.view.KeyEvent.META_CTRL_LEFT_ON;

    /**
     * A press on a menu's own button within this long of a press outside the menu closing
     * it is that same press: the menu hears the press go down, the button hears it come up.
     */
    private static final long MENU_RETOGGLE_MS = 400L;

    /** The one title-bar menu open, on any bar; null when none is. */
    private CaptionMenu menu;
    /** Its window's rect as the menu opened, {l,t,r,b}: a window that moves takes the menu down. */
    private int[] menuRect;
    /** The last menu a press outside closed: when, and whose. See {@link #toggledOff}. */
    private long menuGoneAt;
    private int menuGoneTask = -1;
    private int menuGoneKind;

    /**
     * The bar's own connection to the daemon, for what a press waits on: TASKKEY holds its
     * answer while a window takes the keyboard (up to ~450 ms), and {@link #wm}'s one thread
     * is the reconcile's and the drag's, which must not queue behind it.
     */
    private WmClient barWm;

    private WmClient barWm() {
        if (barWm == null) barWm = new WmClient();
        return barWm;
    }

    /**
     * ← Back, for this window's app: the key tap the computer's window for an app sends from
     * its own Back (KEYCODE_BACK), aimed as it is there. There every app has a display of its
     * own, so Back can only reach it; here the windows share one, where a key goes to
     * whichever window has the keyboard — so the daemon gives it to this window first, as a
     * click on the window would, and sends the key only once it has it (TASKKEY). Pressed on a
     * window behind another, it brings the window forward, as a click on its bar does.
     */
    private void onBack(WmClient.Task task) {
        sendKey(task, android.view.KeyEvent.KEYCODE_BACK, 0);
    }

    /** One key to {@code task}'s app, through the daemon; see {@link #onBack}. */
    private void sendKey(WmClient.Task task, int code, int meta) {
        final int display = task.displayId;
        final int id = task.taskId;
        final WmClient client = barWm();
        client.post(() -> {
            String reply = client.taskKey(display, id, code, meta);
            // Neither a refusal nor a silence is followed by a key sent some other way: a
            // key that cannot be aimed at this window would land in another one.
            final String said = reply == null ? "no answer" : reply;
            main.post(() -> trace("key " + code + (meta != 0 ? "+" + meta : "")
                    + " for task " + id + ": " + said));
        });
    }

    /**
     * ☰ More: the computer's window's menu (apps/win/mod.rs, more_menu), as far as it means
     * anything on the phone's desktop. Copy and Paste, for a window used with no keyboard
     * (the phone as its touchpad); a phone's or a tablet's size for the app; and the phone as
     * this desktop's touchpad. Its Full screen and its game controls stay the computer's
     * window's own: here the desktop is one picture, and game controls are the computer's
     * keys turned into touches on an app's own window.
     */
    private void onMore(WmClient.Task task, View button) {
        if (toggledOff(task.taskId, CaptionMenu.MORE)) return;
        List<CaptionMenu.Item> items = new ArrayList<>();
        // A Linux app's window takes the copy and paste keys instead, which it turns into
        // what its app takes: Ctrl+Shift+C in a terminal, where Ctrl+C is an interrupt
        // (LinuxWinView#key). An Android app gets Ctrl+C and Ctrl+V, as from the computer's
        // window.
        final boolean linux = LinuxWindowActivity.class.getName().equals(task.activity);
        items.add(CaptionMenu.item(getString(R.string.cap_copy), "Ctrl+C", false,
                () -> sendKey(task, linux ? android.view.KeyEvent.KEYCODE_COPY
                        : android.view.KeyEvent.KEYCODE_C, linux ? 0 : CTRL)));
        items.add(CaptionMenu.item(getString(R.string.cap_paste), "Ctrl+V", false,
                () -> sendKey(task, linux ? android.view.KeyEvent.KEYCODE_PASTE
                        : android.view.KeyEvent.KEYCODE_V, linux ? 0 : CTRL)));
        // An app's: our own windows (Settings, Linux, a Linux app's) are the size they ask for.
        if (!getPackageName().equals(task.pkg)) {
            boolean tablet = tabletSized(task.taskId);
            items.add(CaptionMenu.separator());
            items.add(CaptionMenu.item(getString(R.string.cap_phone_size), null, !tablet,
                    () -> sizeAs(task.taskId, false)));
            items.add(CaptionMenu.item(getString(R.string.cap_tablet_size), null, tablet,
                    () -> sizeAs(task.taskId, true)));
        }
        // A computer with more than one monitor shows a screen of the desktop on each: one
        // row per other screen, numbered as the computer's windows for them are.
        WmClient.Task now = tasks.containsKey(task.taskId) ? tasks.get(task.taskId) : task;
        List<Integer> screens = screens();
        if (screens.size() > 1 && !captionsOff) {
            items.add(CaptionMenu.separator());
            for (int n = 0; n < screens.size(); n++) {
                final int to = screens.get(n);
                if (to == now.displayId) continue;
                items.add(CaptionMenu.item(getString(R.string.cap_move_to_screen, n + 1), null,
                        false, () -> moveToScreen(task.taskId, to)));
            }
        }
        if (LauncherActivity.touchpadOffered()) {
            items.add(CaptionMenu.separator());
            items.add(CaptionMenu.item(getString(R.string.cap_touchpad), null, false,
                    LauncherActivity::openTouchpadFromCaption));
        }
        openMenu(task, button, CaptionMenu.MORE, items);
    }

    /**
     * The desktop's screens in the order people number them: the first screen, then each
     * other one (a computer with more than one monitor) in the order it opened. Main thread.
     */
    private List<Integer> screens() {
        List<Integer> out = new ArrayList<>();
        if (desktopDisplayId > 0) out.add(desktopDisplayId);
        for (int d : ScreenActivity.displays()) {
            if (d > 0 && !out.contains(d)) out.add(d);
        }
        return out;
    }

    /**
     * More's Move to screen: the window to another screen of the desktop, its app left
     * running as it is (the daemon reparents the task). It keeps its size and its place in
     * proportion ({@link CaptionMath#carry}); a maximised one fills the new screen, and its
     * ▢ still brings it back to its own size there.
     */
    private void moveToScreen(int taskId, int to) {
        WmClient.Task t = tasks.get(taskId);
        if (t == null || wm == null) return;
        final int from = t.displayId;
        if (from == to) return;
        final int px = captionHeight(taskId);
        final int[] fromMax = maxRect(from);
        final int[] toMax = maxRect(to);
        final boolean wasMax = near(t, fromMax);
        final int[] r = wasMax ? toMax
                : CaptionMath.carry(new int[]{t.left, t.top, t.right, t.bottom}, fromMax, toMax);
        int[] back = restoreBounds.get(taskId);
        if (wasMax && back != null) {
            restoreBounds.put(taskId, CaptionMath.carry(back, fromMax, toMax));
        } else if (!wasMax) {
            maximized.remove(taskId);
            restoreBounds.remove(taskId);
        }
        trace("move task " + taskId + " from display " + from + " to " + to + " -> "
                + r[0] + "," + r[1] + "," + r[2] + "," + r[3]);
        wm.post(() -> {
            boolean moved = wm.toDisplay(from, taskId, to, r[0], r[1], r[2], r[3], px);
            main.post(() -> {
                if (!moved) trace("move task " + taskId + ": the daemon refused or is too old");
                kick();
            });
        });
    }

    /**
     * The sound button: where the phone's sound plays — the desktop's own Media output
     * flyout, the taskbar's (LauncherActivity#mediaOutputItems), under this button. The same
     * answers the computer's window gives (apps/sound.rs): this computer, this computer and
     * the phone, or one of the phone's own outputs.
     */
    private void onSound(WmClient.Task task, View button) {
        if (toggledOff(task.taskId, CaptionMenu.SOUND)) return;
        List<CaptionMenu.Item> items = LauncherActivity.soundMenuItems();
        if (items == null || items.isEmpty()) {
            trace("sound menu: no desktop to ask");
            return;
        }
        openMenu(task, button, CaptionMenu.SOUND, items);
    }

    /** Does this window's app have a tablet's room: 600 dp and more on its shorter side? */
    private boolean tabletSized(int taskId) {
        WmClient.Task t = tasks.get(taskId);
        return t != null && CaptionMath.tabletSized(new int[]{t.left, t.top, t.right, t.bottom},
                captionHeight(taskId), density);
    }

    /**
     * More's Phone size and Tablet size: the app given a current phone's room, or a tablet's
     * on its side, in the desktop's dp — the sizes the computer's window gives an app, fitted
     * the same way (CaptionMath#sizeFor says how). Through RESIZE, so the size and the bar's
     * strip land in one transition, and the window's place is remembered as any resize's is.
     */
    private void sizeAs(int taskId, boolean tablet) {
        WmClient.Task t = tasks.get(taskId);
        if (t == null) return;
        final int display = t.displayId;
        final int px = captionHeight(taskId);
        final int[] max = maxRect(display);
        final int[] r = CaptionMath.sizeFor(tablet, new int[]{t.left, t.top, t.right, t.bottom},
                max, px, density, near(t, max));
        if (r == null) return;
        if (r == CaptionMath.MAXIMISE) {
            if (!near(t, max)) onMaximise(t);
            return;
        }
        // Not maximised now, and not to be restored to anything: this is its size.
        maximized.remove(taskId);
        restoreBounds.remove(taskId);
        trace((tablet ? "tablet" : "phone") + " size task " + taskId + " -> "
                + r[0] + "," + r[1] + "," + r[2] + "," + r[3]);
        wm.post(() -> wm.resize(display, taskId, r[0], r[1], r[2], r[3], px));
    }

    /**
     * Open {@code items} under {@code button}, one of {@code task}'s bar's buttons. One menu
     * at a time, across every bar: another bar's goes first.
     */
    private void openMenu(WmClient.Task task, View button, int kind, List<CaptionMenu.Item> items) {
        closeMenu();
        WmClient.Task live = tasks.containsKey(task.taskId) ? tasks.get(task.taskId) : task;
        android.content.Context ctx = overlayContext(live.displayId);
        if (ctx == null) return;
        int barH = captionHeight(live.taskId);
        int left = live.left + button.getLeft();
        int[] anchor = {left, live.top, left + button.getWidth(), live.top + barH};
        android.graphics.Point size = displaySize(live.displayId);
        CaptionMenu m = new CaptionMenu(ctx, live.taskId, kind, items, this::menuGone);
        if (m.show(anchor, new int[]{size.x, size.y}, taskbarPx(live.displayId))) {
            menu = m;
            menuRect = new int[]{live.left, live.top, live.right, live.bottom};
        }
    }

    private void menuGone(CaptionMenu m, boolean byOutsidePress) {
        if (menu == m) menu = null;
        if (byOutsidePress) {
            menuGoneAt = SystemClock.uptimeMillis();
            menuGoneTask = m.taskId;
            menuGoneKind = m.kind;
        }
    }

    /**
     * A press on the button whose menu is open closes it, as a menu on a computer does. That
     * press has usually closed it already, as a press outside the menu, a moment before the
     * button hears it; a menu closed that way is not opened again by the same press.
     */
    private boolean toggledOff(int taskId, int kind) {
        boolean same = CaptionMath.samePress(menuGoneTask, menuGoneKind, menuGoneAt, taskId, kind,
                SystemClock.uptimeMillis(), MENU_RETOGGLE_MS);
        menuGoneTask = -1;
        if (same) return true;
        if (menu != null && menu.taskId == taskId && menu.kind == kind) {
            closeMenu();
            return true;
        }
        return false;
    }

    private void closeMenu() {
        CaptionMenu m = menu;
        menu = null;
        if (m != null) m.dismiss();
    }

    /** A menu whose window has gone, moved or changed size goes too: it would point at nothing. */
    private void closeMenuIfMoved() {
        if (menu == null) return;
        WmClient.Task t = tasks.get(menu.taskId);
        if (t == null || menuRect == null || t.left != menuRect[0] || t.top != menuRect[1]
                || t.right != menuRect[2] || t.bottom != menuRect[3]) {
            closeMenu();
        }
    }

    /**
     * Maximise, or restore if already maximised.
     *
     * The size to restore to is whatever the window had the moment it was first maximised or
     * snapped, so "maximise then bring it back" lands on exactly the old geometry. Both legs
     * go through RESIZE, which sets bounds and the caption strip in one animated transition —
     * the old path did a bare BOUNDS and let the reconcile re-strip a frame later, which is
     * the maximise/restore flicker.
     *
     * WHICH leg to take is decided from the window's LIVE rect, not from the {@link
     * #maximized} set. That set is a belief nothing ever reconciles against the screen, and
     * it goes out of phase every time something other than this button resizes the window:
     * the taskbar's app menu, the PC enforcer's own toggle, One UI, or simply this service
     * being restarted on a reconnect while everybody else's state survives. Out of phase, a
     * press meant to MAXIMISE ran the restore leg and dropped the window onto a stale
     * remembered rect — after a snap that rect is the left half of the display, which is
     * exactly the "maximise does not go full width" report. The rect on screen cannot be out
     * of phase with itself, so it is the only safe thing to branch on.
     */
    private void onMaximise(WmClient.Task task) {
        final int display = task.displayId;
        final int id = task.taskId;
        final int px = captionHeight(id);
        // The poll-refreshed record, never the snapshot this listener closed over when the
        // bar was built: pump() only ever writes left/top back, so a captured right/bottom
        // can be several resizes old.
        final WmClient.Task live = tasks.containsKey(id) ? tasks.get(id) : task;
        final int[] max = maxRect(display);
        if (near(live, max)) {
            maximized.remove(id);
            int[] r = restoreBounds.remove(id);
            // Never "restore" to the window's current rect: at this point that IS the
            // maximise pin, so the press would do nothing and the button reads as dead.
            final int[] rr = r != null ? r : defaultRestore(display);
            trace("restore task " + id + " -> " + rr[0] + "," + rr[1] + "," + rr[2] + ","
                    + rr[3]);
            wm.post(() -> wm.resize(display, id, rr[0], rr[1], rr[2], rr[3], px));
            return;
        }
        rememberRestore(live);
        maximized.add(id);
        trace("maximise task " + id + " -> " + max[0] + "," + max[1] + "," + max[2] + ","
                + max[3]);
        wm.post(() -> wm.resize(display, id, max[0], max[1], max[2], max[3], px));
    }

    private void onSnapLeft(WmClient.Task task) {
        snap(task, true);
    }

    private void onSnapRight(WmClient.Task task) {
        snap(task, false);
    }

    /**
     * Fill the left or right half of the display; a snapped window is not "maximised".
     *
     * Height stops at the taskbar for the same reason maximise does — the taskbar is an
     * overlay drawn above app windows, so the rows underneath it are pixels the window can
     * never show. It matters twice over here: the PC enforcer adopts whatever rect a
     * non-maximised window is observed at as that task's restore target, so a snap that
     * runs under the taskbar teaches the PC to restore under the taskbar too.
     */
    private void snap(WmClient.Task task, boolean left) {
        final int display = task.displayId;
        final int id = task.taskId;
        final int px = captionHeight(id);
        rememberRestore(tasks.containsKey(id) ? tasks.get(id) : task);
        maximized.remove(id);
        final android.graphics.Point size = displaySize(display);
        final int half = size.x / 2;
        final int bottom = size.y - taskbarPx(display);
        if (left) {
            wm.post(() -> wm.resize(display, id, 0, 0, half, bottom, px));
        } else {
            wm.post(() -> wm.resize(display, id, half, 0, size.x, bottom, px));
        }
    }

    /** Capture the window's current rect as its restore target, once, until it is restored. */
    private void rememberRestore(WmClient.Task task) {
        if (!restoreBounds.containsKey(task.taskId)) {
            restoreBounds.put(task.taskId,
                    new int[]{task.left, task.top, task.right, task.bottom});
        }
    }

    /**
     * The desktop display's size, in ITS pixels. Feeds maximise and both snaps, so every
     * rect those three produce is only as right as this is.
     *
     * Asked through a WINDOW context, and the "window" there is load-bearing.
     *
     * A display context alone is NOT enough, and this is measured rather than reasoned:
     * {@code createDisplayContext(d).getSystemService(WindowManager.class)} is a non-UI
     * context, so the WindowManager it hands back is not bound to that display — it answers
     * for the process's own, which for this service is the phone panel. On SM-S938B, with
     * the desktop at 1920x1080 (display 82), it returned 1080x2340 and maximise traced
     * {@code 0,0,1076,2288}: a window 56% of the width, left-flush, running off the bottom.
     * That is the "maximise does not go full width" report, exactly.
     *
     * {@link android.content.Context#createWindowContext} is what actually associates the
     * WindowManager with the display — the same call the caption anchor and the curtain
     * already make a few hundred lines up, which is why THEIR geometry was always right and
     * only this was wrong.
     *
     * The fallback is the display context's Resources, which are display-adjusted even
     * though its WindowManager is not (that asymmetry is the whole bug): it is what
     * {@link #taskbarPx} reads, and it demonstrably reported the desktop's density of 1.0
     * while the metrics above were reporting the phone.
     */
    private android.graphics.Point displaySize(int display) {
        final android.graphics.Point size = new android.graphics.Point();
        Display d = null;
        try {
            d = getSystemService(android.hardware.display.DisplayManager.class)
                    .getDisplay(display);
            android.graphics.Rect b = createDisplayContext(d)
                    .createWindowContext(
                            WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY, null)
                    .getSystemService(WindowManager.class)
                    .getMaximumWindowMetrics().getBounds();
            size.set(b.width(), b.height());
            return size;
        } catch (Throwable t) {
            trace("window metrics unavailable for " + display + " (" + t + ")");
        }
        try {
            android.util.DisplayMetrics dm =
                    createDisplayContext(d).getResources().getDisplayMetrics();
            size.set(dm.widthPixels, dm.heightPixels);
            return size;
        } catch (Throwable t) {
            // Deliberately not the service's own metrics: a phone-shaped answer looks
            // plausible and silently mis-sizes every window, which is worse than a default
            // that is at least obviously a default.
            trace("display size unavailable for " + display + " (" + t + ")");
            size.set(1920, 1080);
        }
        return size;
    }

    /**
     * Where a maximised window sits: the whole display, bar the taskbar and four pixels of
     * width. Both insets are load-bearing and neither is cosmetic.
     *
     * The taskbar is a 52dp overlay pinned to the bottom of the desktop and always composited
     * ABOVE app windows, so a window owning those rows owns pixels it can never show.
     *
     * The 4px is the handshake with the PC. The enforcer treats a freeform task spanning the
     * FULL display width as "something other than us just made this full-width" (scrcpy.rs,
     * Enforcer::fills) and reacts to it, and its own pin is 4px narrow precisely so its own
     * work is not mistaken for that event. Maximising to exactly (0,0,W,H) — what this used
     * to send — made every press of our ▢ indistinguishable from it, so one press was counted
     * twice: once here, once by the enforcer's toggle. Whenever the two toggles were out of
     * phase (a taskbar-menu maximise, a parked retry, a caption-service restart on reconnect)
     * the enforcer's half ran as a RESTORE onto the last rect it had observed the window
     * windowed at — the left half of the display, after a snap. Hence "maximise goes half
     * width". Same arithmetic as maxed_rect on the PC side, so both agree on which rect means
     * maximised.
     */
    private int[] maxRect(int display) {
        final android.graphics.Point size = displaySize(display);
        return new int[]{0, 0, size.x - 4, size.y - taskbarPx(display)};
    }

    /**
     * The taskbar's height in the DESKTOP display's pixels.
     *
     * Read from a display context of its own rather than through px(int), which follows
     * the display the captions were last laid out on: this one is asked about a display by
     * id, and the launcher lays its taskbar out in dp against that display's density. This
     * is also why it cannot come from the service's own Resources, which describe the phone
     * panel.
     */
    private int taskbarPx(int display) {
        try {
            Display d = getSystemService(android.hardware.display.DisplayManager.class)
                    .getDisplay(display);
            float density = createDisplayContext(d).getResources()
                    .getDisplayMetrics().density;
            return Math.round(LauncherActivity.TASKBAR_DP * density);
        } catch (Throwable t) {
            trace("taskbar height unavailable for " + display + " (" + t + ")");
            return px(LauncherActivity.TASKBAR_DP);
        }
    }

    /**
     * Is this task sitting on that rect? The ±8px slack is the same the PC enforcer allows
     * (scrcpy.rs, near), so "maximised" means the same thing on both sides of the wire even
     * when the two computed the pin from densities that round differently.
     */
    private static boolean near(WmClient.Task t, int[] r) {
        return Math.abs(t.left - r[0]) <= 8
                && Math.abs(t.top - r[1]) <= 8
                && Math.abs(t.right - r[2]) <= 8
                && Math.abs(t.bottom - r[3]) <= 8;
    }

    /**
     * Restore target of last resort: a centred window at three fifths of the display, the
     * same shape the enforcer hands a launch (scrcpy.rs, default_windowed). Only reached when
     * the remembered rect was lost — the caption is torn down and rebuilt whenever a task
     * stops being freeform/visible for a pass, and that sweep drops restoreBounds with it.
     */
    private int[] defaultRestore(int display) {
        final android.graphics.Point size = displaySize(display);
        return new int[]{size.x / 5, size.y / 8, size.x * 4 / 5, size.y * 8 / 9};
    }

    /**
     * Minimise, i.e. hide the window but keep the app open.
     *
     * This used to send the task to the back, which reads as a CLOSE: the launcher is a
     * fullscreen task, so anything at the bottom is fully occluded, the window manager
     * stops it, and it drops out of the taskbar's open-apps list along with everything else
     * that is not visible. setHidden says what we actually mean, and the package is pinned
     * below so the taskbar keeps offering it.
     */
    private void onMinimise(WmClient.Task task) {
        final int display = task.displayId;
        final int id = task.taskId;
        Min m = new Min(task.pkg, task.activity, SystemClock.uptimeMillis());
        m.display = display;
        minimised.put(id, m);
        publishMinimised();
        wm.post(() -> wm.hide(display, id));
    }

    /** One window we minimised: what to pin in the taskbar, and how far the hide has got. */
    private static final class Min {
        final String pkg;
        /**
         * The task's top activity. Package alone cannot address a restore:
         * our own package owns TWO windows (Settings and Linux), and a
         * pkg-only match would un-hide whichever came first.
         */
        final String activity;
        /** uptime the minimise was issued at — the grace window starts here. */
        final long since;
        /** Set once the task has actually been observed hidden. */
        boolean hidden;
        /**
         * Where in the stack this window was when it went away, 0 = topmost.
         *
         * Only "show desktop" fills it in, because only "show desktop" puts
         * several windows away at once and has to give them back in the order
         * they were in. A window minimised on its own comes back on top, which
         * is what the user just asked for, and carries {@link #LOOSE}.
         */
        int depth = LOOSE;

        /** Not part of a batch — restore before anything that is. */
        static final int LOOSE = -1;

        /**
         * The display the window was hidden on, -1 if not known: the desktop can have
         * more than one screen, and a window is shown again where it is.
         */
        int display = -1;

        Min(String pkg, String activity, long since) {
            this.pkg = pkg;
            this.activity = activity;
            this.since = since;
        }

        /** Where to show it again: its own display, or {@code fallback} if not known. */
        int on(int fallback) {
            return display > 0 ? display : fallback;
        }
    }

    /**
     * How long a hide gets to land before we stop pinning its package.
     *
     * Only reached when the hide genuinely failed (daemon gone, task already dying); a
     * transition that runs normally is observed committed well inside it.
     */
    private static final long HIDE_GRACE_MS = 2_000L;

    /**
     * taskId -> the window we minimised.
     *
     * Needed because a minimised task and a closed one are indistinguishable downstream:
     * One UI's caption ✕ also merely hides the task, so "not visible" cannot mean "gone".
     * Only the side that performed the minimise knows the difference, and that is here.
     */
    private final Map<Integer, Min> minimised = new HashMap<>();

    /** Taskbar click on a minimised app — un-hide it rather than launching it again. */
    /**
     * "Show desktop", from a touchpad gesture — one action, both directions.
     *
     * A toggle rather than two commands because the user performs one gesture
     * and expects it to undo itself, and because only this service can answer
     * which way round it currently is.
     */
    private final android.content.BroadcastReceiver showDesktopReceiver =
            new android.content.BroadcastReceiver() {
                @Override
                public void onReceive(android.content.Context ctx, android.content.Intent i) {
                    int way = i.getIntExtra(LauncherActivity.EXTRA_DESKTOP_WAY, LauncherActivity.DESKTOP_TOGGLE);
                    if (way == LauncherActivity.DESKTOP_CLEAR_FOR_DRAWER) {
                        clearForDrawer();
                    } else if (way == LauncherActivity.DESKTOP_BACK_FROM_DRAWER) {
                        backFromDrawer();
                    } else {
                        onShowDesktop();
                    }
                }
            };

    /** The windows put away for the app drawer, to come back when it closes (clearForDrawer). */
    private final java.util.LinkedHashSet<Integer> clearedForDrawer = new java.util.LinkedHashSet<>();

    /**
     * The app drawer is opening inside the desktop (LauncherActivity#showDrawer), which is
     * under every window where overlays are buried: on a Galaxy A13 it opened behind the
     * Gallery window over it. So the windows on screen are put away as Show desktop puts
     * them, and remembered — those, and none the person minimised before — to come back
     * when the drawer closes with nothing opened from it. Nothing on screen, nothing to do.
     */
    private void clearForDrawer() {
        if (wm == null || lastShown.isEmpty()) return;
        clearedForDrawer.clear();
        for (WmClient.Task t : lastShown) clearedForDrawer.add(t.taskId);
        onShowDesktop();
    }

    /**
     * The drawer closed with nothing opened from it: the windows it put away come back where
     * they were, deepest first, as Show desktop brings them. Not after an app was opened
     * from it (the launcher does not ask then): bringing them back raises them, over the app
     * just opened — they stay on the taskbar instead, as after Show desktop on a computer.
     */
    private void backFromDrawer() {
        if (wm == null || clearedForDrawer.isEmpty()) return;
        final int display = desktopDisplayId;
        List<Map.Entry<Integer, Min>> back = new ArrayList<>();
        for (Map.Entry<Integer, Min> e : minimised.entrySet()) {
            if (clearedForDrawer.contains(e.getKey())) back.add(e);
        }
        clearedForDrawer.clear();
        java.util.Collections.sort(back, (a, b) -> b.getValue().depth - a.getValue().depth);
        for (Map.Entry<Integer, Min> e : back) {
            final int id = e.getKey();
            final int on = e.getValue().on(display);
            wm.post(() -> wm.show(on, id));
        }
    }

    /**
     * Hide every window, or bring back the ones we hid.
     *
     * Goes through the same {@code minimised} map the caption's — button does,
     * and for the same reason: the PC builds the taskbar's open-apps list from
     * visibility, so a window hidden without being recorded here simply
     * disappears from the taskbar with nothing able to bring it back. "Show
     * desktop" would then mean "close everything".
     */
    private void onShowDesktop() {
        if (wm == null) return;
        final int display = desktopDisplayId;
        // An app full screen is cleared too, not only the windows. Left out, it was not
        // hidden but covered by the desktop that Home raises right after, so it was in
        // neither the taskbar nor this map, and Home again brought back only the windows:
        // a video made full screen was gone for good (Galaxy A13, 2026-11-17).
        List<WmClient.Task> open = lastShown;
        // Which way the toggle goes is decided by what is ON SCREEN, not by
        // whether anything happens to be minimised. A user who minimised one
        // window by hand and then asks for the desktop means "clear the other
        // two", not "put that one back".
        if (open.isEmpty()) {
            // DEEPEST FIRST. wm.show un-hides AND raises, so replaying the
            // stack from the bottom puts every window back where it was; an
            // unordered walk — and `minimised` is a HashMap — would hand back
            // a desktop shuffled into an arbitrary order with the wrong window
            // focused.
            // This screen's alone: a window minimised on another screen of the desktop
            // stays where its own taskbar can bring it back.
            List<Map.Entry<Integer, Min>> back = new ArrayList<>();
            for (Map.Entry<Integer, Min> e : minimised.entrySet()) {
                if (e.getValue().on(display) == display) back.add(e);
            }
            java.util.Collections.sort(back, (a, b) -> b.getValue().depth - a.getValue().depth);
            for (Map.Entry<Integer, Min> e : back) {
                final int id = e.getKey();
                wm.post(() -> wm.show(display, id));
            }
            // Left in `minimised` on purpose: the reconcile drops each entry
            // once the un-hide has actually landed, which is also what keeps
            // the taskbar from un-pinning a window mid-transition.
            return;
        }
        // The daemon's topmost-first order, which is the only record of how the
        // desktop looked before this gesture.
        for (int i = 0; i < open.size(); i++) {
            WmClient.Task t = open.get(i);
            Min m = new Min(t.pkg, t.activity, SystemClock.uptimeMillis());
            m.depth = i;
            m.display = display;
            minimised.put(t.taskId, m);
            final int id = t.taskId;
            wm.post(() -> wm.hide(display, id));
        }
        // Once, after the whole batch: the launcher rebuilds its taskbar on
        // every one of these, and N windows should not cost N rebuilds.
        publishMinimised();
    }

    private final android.content.BroadcastReceiver restoreReceiver =
            new android.content.BroadcastReceiver() {
                @Override
                public void onReceive(android.content.Context ctx, android.content.Intent i) {
                    String pkg = i.getStringExtra("pkg");
                    if (pkg == null) return;
                    // Optional narrowing for the one package with several
                    // windows (ours: Settings and Linux). Absent = any window
                    // of the package, the taskbar's meaning.
                    String activity = i.getStringExtra("activity");
                    final int display = desktopDisplayId;
                    // The screen whose taskbar asked, when one did: a window minimised
                    // there is the one meant, ahead of the same app's on another screen.
                    final int from = i.getIntExtra("display", -1);
                    Map.Entry<Integer, Min> pick = null;
                    for (Map.Entry<Integer, Min> e : minimised.entrySet()) {
                        if (!pkg.equals(e.getValue().pkg)) continue;
                        if (activity != null && !activity.equals(e.getValue().activity)) continue;
                        if (pick == null || e.getValue().on(display) == from) pick = e;
                        if (from < 0 || e.getValue().on(display) == from) break;
                    }
                    if (pick != null) {
                        final int taskId = pick.getKey();
                        final int on = pick.getValue().on(display);
                        // The reconcile drops it from `minimised` once it is visible again.
                        wm.post(() -> unhide(on, taskId, pkg, 0));
                        return;
                    }
                    // Not minimised. Every sender means "show me this window": the Task
                    // Manager's row for a window of ours, or a taskbar pin that went stale.
                    // A window that is open behind others is shown by bringing it to the
                    // front, as a click on it does. This used to do nothing at all, so the
                    // Task Manager's row only ever worked on a minimised window.
                    final int first = from > 0 ? from : display;
                    wm.post(() -> raiseOnAnyScreen(first, display, pkg, activity));
                }
            };

    /**
     * The open window of {@code pkg} (and of {@code activity}, when one is named) to the
     * front. On the daemon's thread.
     *
     * A hidden one this service no longer remembers hiding (the minimised set does not
     * survive a restart of the service) is un-hidden, since a reorder alone leaves it
     * hidden.
     */
    private boolean raise(int display, String pkg, String activity) {
        List<WmClient.Task> live = wm.list(display);
        if (live == null) return false;
        for (WmClient.Task t : live) {                       // topmost first
            if (!pkg.equals(t.pkg) || isDesktopTask(t)) continue;
            if (activity != null && !activity.equals(t.activity)) continue;
            if (t.visible) {
                bringForward(display, t, pkg);
            } else {
                unhide(display, t.taskId, pkg, 0);
            }
            return true;
        }
        return false;
    }

    /**
     * {@link #raise} on {@code first}, then on the desktop's first screen, then on every
     * other screen of the desktop: a window of ours (Settings, the Task Manager) is open
     * once, on whichever screen it was opened or moved to. On the daemon's thread.
     */
    private void raiseOnAnyScreen(int first, int desktop, String pkg, String activity) {
        if (raise(first, pkg, activity)) return;
        if (desktop != first && raise(desktop, pkg, activity)) return;
        for (int d : ScreenActivity.displays()) {
            if (d != first && d != desktop && raise(d, pkg, activity)) return;
        }
    }

    /**
     * A shown window to the front. On the daemon's thread.
     *
     * Where the daemon will not raise it (FRONT answers ERR: Android 10 has no reorder, and
     * Android 12 ignores one across a fullscreen app), a window of ours is started again
     * instead. Each is singleTask on a task of its own, so that brings forward the window
     * it already has, as its taskbar tile does, and opens no second one.
     */
    private void bringForward(int display, WmClient.Task t, String pkg) {
        if (wm.front(display, t.taskId)) return;
        trace("raise: the daemon would not raise task " + t.taskId + " (" + t.activity + ")");
        if (getPackageName().equals(pkg)) {
            final String own = t.activity;
            main.post(() -> startOwnWindow(own));
        }
    }

    /** When an un-hide is read back, per try: the daemon answers before the window manager acts. */
    private static final long[] SHOW_CHECK_MS = {600, 2000};

    /**
     * Un-hide a task, then read it back. On the daemon's thread.
     *
     * SHOW's answer proves little: the daemon answers once it has handed the change over,
     * and answers OK either way. So a moment later the task is looked at again:
     * - shown and in front: done;
     * - shown but behind (Android 12 un-hides, then ignores a reorder across a fullscreen
     *   app): brought forward like any window behind others ({@link #bringForward});
     * - still hidden: asked once more, a little later (a daemon that was restarting, a
     *   transition that was dropped);
     * - gone: nothing left to show, and its pin and row go with it.
     *
     * Starting the activity again is no fallback for a task that stays hidden, unlike for
     * one that will not come forward: it does not clear the hidden flag (measured, see
     * LauncherActivity.launch). Only the daemon can. A task still hidden after the second
     * try stays minimised, where its taskbar pin still offers it, and the breadcrumb says so.
     */
    private void unhide(int display, int taskId, String pkg, int attempt) {
        boolean answered = wm.show(display, taskId);
        wm.postDelayed(() -> {
            List<WmClient.Task> live = wm.list(display);
            WmClient.Task t = live == null ? null : byId(live, taskId);
            if (live != null && t == null) {
                trace("restore: task " + taskId + " is gone");
                return;
            }
            if (t != null && t.visible) {
                if (!inFront(live, t)) bringForward(display, t, pkg);
                return;
            }
            if (attempt + 1 < SHOW_CHECK_MS.length) {
                unhide(display, taskId, pkg, attempt + 1);
                return;
            }
            trace("restore: task " + taskId + " is still hidden after " + SHOW_CHECK_MS.length
                    + " tries" + (answered ? "" : "; the daemon refused or did not answer")
                    + (live == null ? "; no window list" : ""));
        }, SHOW_CHECK_MS[attempt]);
    }

    /** Whether {@code t} is the front window: the first shown one in the daemon's topmost-first list, the desktop aside. */
    private boolean inFront(List<WmClient.Task> live, WmClient.Task t) {
        for (WmClient.Task o : live) {
            if (!o.visible || isDesktopTask(o)) continue;
            return o.taskId == t.taskId;
        }
        return false;
    }

    /** One of our windows, started again to bring it forward. Main thread: OwnWindows is. */
    private void startOwnWindow(String activity) {
        if (!OwnWindows.list().contains(activity)) return;  // only a window of ours that is open
        try {
            startActivity(new android.content.Intent()
                    .setClassName(this, activity)
                    .addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK));
        } catch (RuntimeException e) {
            trace("raise: could not start " + activity + ": " + e);
        }
    }

    private static WmClient.Task byId(List<WmClient.Task> tasks, int taskId) {
        for (WmClient.Task t : tasks) {
            if (t.taskId == taskId) return t;
        }
        return null;
    }

    /** Tell the launcher which packages to keep in the taskbar despite being invisible. */
    private void publishMinimised() {
        StringBuilder pkgs = new StringBuilder();
        StringBuilder activities = new StringBuilder();
        StringBuilder displays = new StringBuilder();
        for (Min m : minimised.values()) {
            if (pkgs.length() > 0) {
                pkgs.append(',');
                activities.append(',');
                displays.append(',');
            }
            pkgs.append(m.pkg);
            activities.append(m.activity);
            displays.append(m.on(desktopDisplayId));
        }
        sendBroadcast(new android.content.Intent(LauncherActivity.ACTION_MINIMISED)
                .setPackage(getPackageName())
                .putExtra("pkgs", pkgs.toString())
                // aligned with pkgs — the launcher needs the per-window view
                // to route its own two windows' restore correctly
                .putExtra("activities", activities.toString())
                // aligned too: each screen of the desktop keeps its own windows' pins
                .putExtra("displays", displays.toString()));
    }

    private void release(Caption c) {
        if (c == null) return;
        try {
            if (c.host != null) c.host.release();
        } catch (Throwable ignored) {
        }
    }

    // ── launch curtain ─────────────────────────────────────────────────────
    //
    // A display-level cover for One UI's own caption during the window between a task
    // appearing and our real caption attaching to it.

    /**
     * Put an opaque strip over the task's caption area, or move an existing one to match.
     *
     * Drawn as a display-level {@code TYPE_ACCESSIBILITY_OVERLAY} — the same window type the
     * anchor uses, and the only kind available here: the task's caption host is not yet in
     * the accessibility list, so there is no window to parent a window-level overlay to. The
     * colour matches the real bar so the handoff in {@link #ensureCaption} is invisible.
     */
    private void showCurtain(WmClient.Task task) {
        int w = task.right - task.left;
        int h = captionHeight(task.taskId);
        if (w <= 0 || h <= 0) return;
        try {
            View existing = curtains.get(task.taskId);
            if (existing != null) {
                existing.getContext().getSystemService(WindowManager.class)
                        .updateViewLayout(existing, curtainParams(task, w, h));
                return;
            }
            Display display = getSystemService(android.hardware.display.DisplayManager.class)
                    .getDisplay(task.displayId);
            if (display == null) return;
            android.content.Context ctx = createDisplayContext(display)
                    .createWindowContext(
                            WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY, null);
            View v = new View(ctx);
            v.setBackgroundColor(DexTheme.of(this).caption);   // == the real bar's background
            ctx.getSystemService(WindowManager.class).addView(v, curtainParams(task, w, h));
            curtains.put(task.taskId, v);
            curtainSince.put(task.taskId, SystemClock.uptimeMillis());
            trace("curtain up task=" + task.taskId + " w=" + w + " h=" + h);
        } catch (Throwable t) {
            trace("curtain failed task=" + task.taskId + ": " + t);
        }
    }

    /**
     * Absolute placement on the desktop display: gravity TOP|LEFT with x/y at the task
     * origin, sized to the task width and the caption height. NOT_TOUCHABLE so a stray tap
     * during the (brief) cover still reaches the app; NOT_FOCUSABLE so it never takes focus.
     */
    private static WindowManager.LayoutParams curtainParams(WmClient.Task task, int w, int h) {
        WindowManager.LayoutParams lp = new WindowManager.LayoutParams(
                w, h, WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
                WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE
                        | WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE
                        | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
                PixelFormat.TRANSLUCENT);
        lp.gravity = Gravity.TOP | Gravity.LEFT;
        lp.x = task.left;
        lp.y = task.top;
        return lp;
    }

    private void hideCurtain(int taskId) {
        View v = curtains.get(taskId);
        if (v == null) return;
        curtains.remove(taskId);
        curtainSince.remove(taskId);
        try {
            v.getContext().getSystemService(WindowManager.class).removeViewImmediate(v);
        } catch (Throwable ignored) {
        }
    }
}
