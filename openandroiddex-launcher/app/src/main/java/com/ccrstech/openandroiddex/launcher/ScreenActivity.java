package com.ccrstech.openandroiddex.launcher;

import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;

import java.lang.ref.WeakReference;
import java.util.ArrayList;
import java.util.Iterator;
import java.util.LinkedHashSet;
import java.util.List;

/**
 * Another screen of the desktop.
 *
 * <p>A computer with more than one monitor shows the desktop on each: the desktop app
 * makes a display on the phone per monitor, one more scrcpy session each, and starts this
 * on every display after the first. It is the desktop itself, wallpaper, taskbar, Start
 * menu and all, and apps opened from it open on its own display. What belongs to the
 * phone as a whole stays with the first screen ({@link LauncherActivity#extraScreen}).
 *
 * <p>A class of its own, and not a second instance of {@link LauncherActivity}, for three
 * reasons. The first screen is singleTask, and a start of it on another display MOVES it
 * there. The window daemon finds the desktop by that class's name (DESKTOP), and the
 * computer's enforcer by the same: both must keep meaning the first screen. And the
 * manifest gives this its own task affinity, so nothing started from one screen without
 * a task of its own joins the other's.
 *
 * <p>Its taskbar is kept from its own display's task list, read from the window daemon
 * here on the phone, where the first screen's comes from the computer's broadcast: that
 * broadcast is built from the first screen's display alone.
 */
public class ScreenActivity extends LauncherActivity {

    /** Every screen that is up, in the order they came. Main thread only. */
    private static final List<WeakReference<ScreenActivity>> screens = new ArrayList<>();

    /** How often the taskbar re-reads this display's windows. */
    private static final long POLL_MS = 1000L;

    private final Handler main = new Handler(Looper.getMainLooper());
    private WmClient wm;
    private boolean polling;

    @Override
    boolean extraScreen() {
        return true;
    }

    /** The screens that are up. Main thread. */
    static List<LauncherActivity> all() {
        List<LauncherActivity> out = new ArrayList<>();
        for (Iterator<WeakReference<ScreenActivity>> it = screens.iterator(); it.hasNext(); ) {
            ScreenActivity s = it.next().get();
            if (s == null || s.isDestroyed()) {
                it.remove();
            } else if (!s.isFinishing()) {
                out.add(s);
            }
        }
        return out;
    }

    /**
     * The displays the other screens are on, for the caption service: their windows wear
     * bars as the first screen's do. Any thread: copied under the class lock.
     */
    static int[] displays() {
        synchronized (ScreenActivity.class) {
            return shownOn.clone();
        }
    }

    /** {@link #displays}, kept beside the list so another thread can read it safely. */
    private static int[] shownOn = new int[0];

    private static void publish() {
        List<LauncherActivity> up = all();
        int[] ids = new int[up.size()];
        int n = 0;
        for (LauncherActivity s : up) {
            int id = s.displayId();
            if (id > 0) ids[n++] = id;
        }
        int[] out = java.util.Arrays.copyOf(ids, n);
        synchronized (ScreenActivity.class) {
            shownOn = out;
        }
    }

    @Override
    boolean duplicate() {
        int here = displayId();
        for (LauncherActivity s : all()) {
            if (s != this && s.displayId() == here) return true;
        }
        return false;
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        if (isFinishing()) return;      // a duplicate: closed as it opened
        screens.add(new WeakReference<>(this));
        publish();
        wm = new WmClient();
        polling = true;
        main.post(poll);
    }

    @Override
    protected void onDestroy() {
        polling = false;
        main.removeCallbacks(poll);
        for (Iterator<WeakReference<ScreenActivity>> it = screens.iterator(); it.hasNext(); ) {
            ScreenActivity s = it.next().get();
            if (s == null || s == this) it.remove();
        }
        publish();
        if (wm != null) wm.shutdown();
        super.onDestroy();
    }

    @Override
    protected void onResume() {
        super.onResume();
        // A display id can change under a recreate; the list says where we are now.
        publish();
    }

    /**
     * This display's windows, for the taskbar: every task on it but the desktop's own,
     * hidden ones too, since a minimised window is still open.
     */
    private final Runnable poll = new Runnable() {
        @Override
        public void run() {
            if (!polling) return;
            final int display = displayId();
            final WmClient client = wm;
            if (display <= 0 || client == null) {
                main.postDelayed(this, POLL_MS);
                return;
            }
            client.post(() -> {
                List<WmClient.Task> tasks = client.list(display);
                main.post(() -> {
                    if (!polling) return;
                    // Null is "the daemon did not answer", not "nothing is open": the row
                    // stays as it was rather than emptying for a beat (see WmClient#list).
                    if (tasks != null) showRunning(packagesOf(tasks, getPackageName()));
                    main.postDelayed(poll, POLL_MS);
                });
            });
        }
    };

    /** The packages with a window in {@code tasks}, topmost first; the desktop's own left out. */
    static LinkedHashSet<String> packagesOf(List<WmClient.Task> tasks, String ownPackage) {
        LinkedHashSet<String> out = new LinkedHashSet<>();
        for (WmClient.Task t : tasks) {
            if (t.pkg == null || t.pkg.isEmpty() || "?".equals(t.pkg)) continue;
            // Our own package's windows never resolve to an app in the list, and the
            // desktop's task is this activity: nothing of ours is shown here.
            if (t.pkg.equals(ownPackage)) continue;
            out.add(t.pkg);
        }
        return out;
    }
}
