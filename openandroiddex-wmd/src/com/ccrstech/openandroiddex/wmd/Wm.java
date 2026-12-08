package com.ccrstech.openandroiddex.wmd;

import android.content.ComponentName;
import android.graphics.Rect;
import android.os.IBinder;

import java.util.ArrayList;
import java.util.List;

/**
 * The privileged half of the desktop: everything that needs {@code uid 2000}.
 *
 * Two movers exist deliberately.
 *
 * {@link #applyTransaction} is the cheap one, but on this device it does NOT move a
 * surface. One UI's SystemUI registers a global {@code ShellTaskOrganizer}, and
 * {@code Task#canBeOrganized()} returns true for every root task, so every task on the
 * scrcpy display is {@code isOrganized()}. Both
 * {@code WindowContainer#updateSurfacePositionNonOrganized} and
 * {@code Task#updateSurfaceSize} early-return on that ("Avoid fighting with the
 * organizer over Surface position"), so a plain {@code setBounds} updates the app's
 * Configuration — it relayouts and reports new bounds — while the leash stays put.
 *
 * {@link #startNewTransition} is the one that actually moves pixels:
 * {@code Transition#buildFinishTransaction} calls {@code resetSurfaceTransform}
 * unconditionally for every target, doing {@code setPosition} + {@code setWindowCrop}
 * on the leash, and then re-runs {@code assignLayers}. Same {@code enforceTaskPermission}
 * gate, still no organizer registration. This is also why the old {@code resizeTask}
 * path worked at all — it wraps {@code task.resize()} in a Transition itself.
 *
 * Keep state-only changes (focusable, always-on-top, drag-resizing) on
 * {@code applyTransaction}; they have no surface consequence and do not deserve a
 * transition.
 */
final class Wm {

    /** WindowManager.TRANSIT_CHANGE */
    static final int TRANSIT_CHANGE = 6;

    private static Object atm;                 // IActivityTaskManager
    private static Object woc;                 // IWindowOrganizerController
    private static Object wms;                 // IWindowManager
    private static Class<?> wctCls;            // android.window.WindowContainerTransaction
    private static Class<?> tokenCls;          // android.window.WindowContainerToken

    private Wm() {
    }

    // ── service handles ────────────────────────────────────────────────────

    static Object atm() {
        if (atm == null) {
            atm = Refl.callStatic(Refl.cls("android.app.ActivityTaskManager"),
                    "getService", new Class<?>[]{});
        }
        return atm;
    }

    static Object organizer() {
        if (woc == null) woc = Refl.call(atm(), "getWindowOrganizerController");
        return woc;
    }

    static Object windowManager() {
        if (wms == null) {
            IBinder b = (IBinder) Refl.callStatic(Refl.cls("android.os.ServiceManager"),
                    "getService", new Class<?>[]{String.class}, "window");
            if (b == null) throw new Refl.WmError("no window service");
            wms = Refl.callStatic(Refl.cls("android.view.IWindowManager$Stub"),
                    "asInterface", new Class<?>[]{IBinder.class}, b);
        }
        return wms;
    }

    static Class<?> wctClass() {
        if (wctCls == null) wctCls = Refl.cls("android.window.WindowContainerTransaction");
        return wctCls;
    }

    static Class<?> tokenClass() {
        if (tokenCls == null) tokenCls = Refl.cls("android.window.WindowContainerToken");
        return tokenCls;
    }

    // ── task enumeration ───────────────────────────────────────────────────

    /** One root task, flattened out of RunningTaskInfo so nothing else needs reflection. */
    static final class TaskRec {
        int taskId;
        int displayId;
        int windowingMode;
        int activityType;
        boolean visible;
        Rect bounds = new Rect();
        Rect appBounds = new Rect();
        String pkg = "?";
        String activity = "?";
        String root = "?";     // the task's base activity, as "pkg/cls"
        Object token;          // WindowContainerToken
        Object info;           // the raw RunningTaskInfo
        /**
         * The smallest the window manager lets this task be, as it holds it
         * (Task#adjustForMinimalTaskDimensions, via TaskInfo): the task's own minimum in
         * pixels, as parsed from its ROOT activity's {@code <layout android:minWidth>} and
         * applied as is on any display, or -1 for none; and the display's default for a
         * resizable task, in dp. -1 as well where this build's TaskInfo has no such field.
         */
        int minWidth = -1;
        int minHeight = -1;
        int defaultMinDp = -1;

        /** 20 tokens; readers that know only the first 17 (older launchers, wm.rs) still work. */
        String line(int index) {
            return "TASK " + index + " " + taskId + " " + displayId + " " + windowingMode
                    + " " + activityType + " " + (visible ? 1 : 0)
                    + " " + bounds.left + " " + bounds.top + " " + bounds.right + " " + bounds.bottom
                    + " " + appBounds.left + " " + appBounds.top + " " + appBounds.right + " " + appBounds.bottom
                    + " " + pkg + " " + activity
                    + " " + minWidth + " " + minHeight + " " + defaultMinDp;
        }
    }

    /** TaskInfo fields this build lacks, looked for once rather than on every list. */
    private static final java.util.Set<String> MISSING =
            java.util.concurrent.ConcurrentHashMap.newKeySet();

    /** An int field of a TaskInfo, or -1 where this build has none by that name. */
    private static int intField(Object info, String name) {
        if (MISSING.contains(name)) return -1;
        try {
            Object v = Refl.field(info, name);
            return v instanceof Integer ? (Integer) v : -1;
        } catch (Refl.WmError e) {
            MISSING.add(name);
            return -1;
        }
    }

    private static void readMinimum(TaskRec t, Object info) {
        t.minWidth = intField(info, "minWidth");
        t.minHeight = intField(info, "minHeight");
        t.defaultMinDp = intField(info, "defaultMinSize");
    }

    /**
     * Root tasks on one display, in the order the framework returns them.
     *
     * `getAllRootTaskInfosOnDisplay` is documented nowhere; the ordering is verified
     * against `dumpsys activity containers` by {@code Probe order}. Do not assume it
     * without running that — the whole z-order design depends on which end is the top.
     */
    static List<TaskRec> tasksOnDisplay(int displayId) {
        Object raw = Refl.callSig(atm(), "getAllRootTaskInfosOnDisplay",
                new Class<?>[]{int.class}, displayId);
        List<?> infos = (List<?>) raw;
        List<TaskRec> out = new ArrayList<>();
        for (Object info : infos) out.add(read(info));
        return out;
    }

    /**
     * Every root task on every display. Used to locate the desktop without depending on
     * accessibility window enumeration, which does not reliably report a freshly created
     * virtual display and cannot distinguish a live scrcpy session from the corpses that
     * previous sessions leave behind.
     */
    static List<TaskRec> allTasks() {
        List<?> infos = (List<?>) Refl.callSig(atm(), "getAllRootTaskInfos", new Class<?>[]{});
        List<TaskRec> out = new ArrayList<>();
        for (Object info : infos) out.add(read(info));
        return out;
    }

    /**
     * Every running task on every display, with its id, display, token and what it shows —
     * and nothing else filled in.
     *
     * For the callers that must work on Android 11 too. The root-task calls above are
     * Android 12's; {@code getTasks} answers on every release and has carried each task's
     * token since Android 11 (read on a Redmi 9A, Android 11, and a Galaxy A13, Android 12).
     * Its parameters are what moved: (int) on 11, (int, boolean, boolean) on 12, and later
     * releases append a display to filter by. So it is bound by its name and its leading
     * int, with every filter left at "everything": false for a boolean, -1 for any further
     * int (INVALID_DISPLAY, which is "any display" to the one that takes it).
     */
    static List<TaskRec> runningTasks() {
        Object atm = atm();
        for (java.lang.reflect.Method m : atm.getClass().getMethods()) {
            if (!m.getName().equals("getTasks")) continue;
            Class<?>[] p = m.getParameterTypes();
            if (p.length == 0 || p[0] != int.class) continue;
            Object[] args = new Object[p.length];
            args[0] = RUNNING_TASKS_MAX;
            boolean bound = true;
            for (int i = 1; i < p.length && bound; i++) {
                if (p[i] == boolean.class) {
                    args[i] = false;
                } else if (p[i] == int.class) {
                    args[i] = -1;
                } else {
                    bound = false;
                }
            }
            if (!bound) continue;
            List<?> infos;
            try {
                infos = (List<?>) m.invoke(atm, args);
            } catch (Throwable t) {
                Throwable cause = t.getCause() != null ? t.getCause() : t;
                throw new Refl.WmError("getTasks: " + cause);
            }
            List<TaskRec> out = new ArrayList<>();
            if (infos == null) return out;
            for (Object info : infos) {
                TaskRec t = new TaskRec();
                t.info = info;
                t.taskId = (Integer) Refl.field(info, "taskId");
                t.displayId = (Integer) Refl.field(info, "displayId");
                t.token = Refl.field(info, "token");
                readMinimum(t, info);
                ComponentName top = (ComponentName) Refl.field(info, "topActivity");
                if (top == null) top = (ComponentName) Refl.field(info, "baseActivity");
                if (top != null) {
                    t.pkg = top.getPackageName();
                    t.activity = top.getClassName();
                }
                ComponentName root = (ComponentName) Refl.field(info, "baseActivity");
                if (root != null) t.root = root.flattenToString();
                out.add(t);
            }
            return out;
        }
        throw new Refl.WmError("no getTasks this daemon can call");
    }

    /** Enough for every task a phone has running; the list comes most recently used first. */
    private static final int RUNNING_TASKS_MAX = 100;

    /** The display the desktop was last seen on: what an update's gap answers with. */
    private static volatile int lastDesktop = -1;

    /**
     * The display the desktop is on, or -1. The rule is {@link DesktopDisplay}'s, kept
     * apart from Android so it can be checked on its own: this feeds it the task tree,
     * and remembers where it last found the desktop for the gap an update makes.
     */
    static int displayHosting(String pkg) {
        List<DesktopDisplay.Task> tasks = new ArrayList<>();
        for (TaskRec t : allTasks()) {
            tasks.add(new DesktopDisplay.Task(t.displayId, t.pkg + "/" + t.activity, t.root));
        }
        int display = DesktopDisplay.pick(tasks, pkg + "/" + pkg + ".LauncherActivity", lastDesktop);
        if (display > 0) lastDesktop = display;
        return display;
    }

    /** Is {@code displayId} one of the desktop's screens? {@link DesktopDisplay#isScreen}. */
    static boolean desktopScreen(String pkg, int displayId) {
        List<DesktopDisplay.Task> tasks = new ArrayList<>();
        for (TaskRec t : allTasks()) {
            tasks.add(new DesktopDisplay.Task(t.displayId, t.pkg + "/" + t.activity, t.root));
        }
        return DesktopDisplay.isScreen(tasks, displayId, pkg + "/" + pkg + ".LauncherActivity",
                pkg + "/" + pkg + ".ScreenActivity");
    }

    static TaskRec taskById(int displayId, int taskId) {
        for (TaskRec t : tasksOnDisplay(displayId)) {
            if (t.taskId == taskId) return t;
        }
        throw new Refl.WmError("no task " + taskId + " on display " + displayId);
    }

    /**
     * Where a task is in its display's stack, 0 = topmost; -1 when it is not there. How a
     * reorder applied without a transition is checked: Android 12 leaves the stack as it
     * was for one it will not do, and a caller told OK would skip the fallback that does
     * get there — the PC's Home did, raising nothing over a window.
     */
    static int depth(int displayId, int taskId) {
        List<TaskRec> tasks = tasksOnDisplay(displayId);
        for (int i = 0; i < tasks.size(); i++) {
            if (tasks.get(i).taskId == taskId) return i;
        }
        return -1;
    }

    private static TaskRec read(Object info) {
        TaskRec t = new TaskRec();
        t.info = info;
        t.taskId = (Integer) Refl.field(info, "taskId");
        t.displayId = (Integer) Refl.field(info, "displayId");
        t.visible = Boolean.TRUE.equals(Refl.field(info, "isVisible"));
        t.token = Refl.field(info, "token");
        readMinimum(t, info);

        Object config = Refl.field(info, "configuration");
        Object winConfig = Refl.field(config, "windowConfiguration");
        t.windowingMode = (Integer) Refl.call(winConfig, "getWindowingMode");
        t.activityType = (Integer) Refl.call(winConfig, "getActivityType");
        Rect b = (Rect) Refl.call(winConfig, "getBounds");
        if (b != null) t.bounds.set(b);
        Rect ab = (Rect) Refl.call(winConfig, "getAppBounds");
        if (ab != null) t.appBounds.set(ab);

        ComponentName top = (ComponentName) Refl.field(info, "topActivity");
        if (top == null) top = (ComponentName) Refl.field(info, "baseActivity");
        if (top != null) {
            t.pkg = top.getPackageName();
            t.activity = top.getClassName();
        }
        ComponentName root = (ComponentName) Refl.field(info, "baseActivity");
        if (root != null) t.root = root.flattenToString();
        return t;
    }

    // ── transactions ───────────────────────────────────────────────────────

    static Object newTransaction() {
        try {
            return wctClass().getConstructor().newInstance();
        } catch (Throwable e) {
            throw new Refl.WmError("WindowContainerTransaction: " + e);
        }
    }

    static void setBounds(Object wct, Object token, Rect bounds) {
        Refl.callSig(wct, "setBounds", new Class<?>[]{tokenClass(), Rect.class}, token, bounds);
    }

    static void setAppBounds(Object wct, Object token, Rect bounds) {
        Refl.callSig(wct, "setAppBounds", new Class<?>[]{tokenClass(), Rect.class}, token, bounds);
    }

    static void reorder(Object wct, Object token, boolean onTop) {
        Refl.callSig(wct, "reorder", new Class<?>[]{tokenClass(), boolean.class}, token, onTop);
    }

    /**
     * The single most important call in the chrome design.
     *
     * Without it, a chrome task that reaches {@code mFocusedApp} makes
     * {@code DisplayContent#mFindFocusedWindow} abort with a null result and the whole
     * display loses keyboard focus — silently, no crash, no obvious log.
     * {@code FLAG_NOT_FOCUSABLE} on the window does not prevent it, because
     * {@code ActivityRecord#isFocusable} is windowing-mode based. A non-focusable task is
     * also skipped by {@code resumeFocusedTasksTopActivities}, which is what keeps the app
     * underneath RESUMED and holding the top-resumed slot.
     */
    static void setFocusable(Object wct, Object token, boolean focusable) {
        Refl.callSig(wct, "setFocusable", new Class<?>[]{tokenClass(), boolean.class},
                token, focusable);
    }

    /**
     * Real minimise. `reorder(..., false)` only pushes a task down the stack, where the
     * fullscreen launcher occludes it — the window manager then stops it anyway, so it
     * looks the same on screen but the task is merely a casualty of occlusion. setHidden
     * states the intent, and the task stays attached to the display so it can be restored.
     */
    static void setHidden(Object wct, Object token, boolean hidden) {
        Refl.callSig(wct, "setHidden", new Class<?>[]{tokenClass(), boolean.class},
                token, hidden);
    }

    static void setAlwaysOnTop(Object wct, Object token, boolean alwaysOnTop) {
        Refl.callSig(wct, "setAlwaysOnTop", new Class<?>[]{tokenClass(), boolean.class},
                token, alwaysOnTop);
    }

    /**
     * Publish a captionBar inset over {@code frame} so apps lay out below it.
     *
     * This is the same call AOSP's own desktop caption makes
     * ({@code WindowDecoration.WindowDecorationInsets#update}). The signature grew
     * across releases — 14 took (token, owner, index, type, frame), 15 added
     * boundingRects, 16 added flags — so bind it by arity at runtime rather than
     * guessing, because being wrong here throws inside system_server.
     *
     * WM link-to-death's {@code owner}, so it must be a binder the daemon keeps.
     */
    static void addCaptionInset(Object wct, Object token, Rect frame) {
        int type = android.view.WindowInsets.Type.captionBar();
        java.lang.reflect.Method m = pickInsetsMethod("addInsetsSource");
        Class<?>[] p = m.getParameterTypes();
        try {
            if (p.length == 5) {
                m.invoke(wct, token, insetOwner(), 0, type, frame);
            } else if (p.length == 6) {
                m.invoke(wct, token, insetOwner(), 0, type, frame, null);
            } else {
                m.invoke(wct, token, insetOwner(), 0, type, frame, null, 0);
            }
        } catch (Throwable e) {
            Throwable c = e.getCause() != null ? e.getCause() : e;
            throw new Refl.WmError("addInsetsSource/" + p.length + ": " + c);
        }
    }

    static void removeCaptionInset(Object wct, Object token) {
        int type = android.view.WindowInsets.Type.captionBar();
        java.lang.reflect.Method m = pickInsetsMethod("removeInsetsSource");
        try {
            m.invoke(wct, token, insetOwner(), 0, type);
        } catch (Throwable e) {
            Throwable c = e.getCause() != null ? e.getCause() : e;
            throw new Refl.WmError("removeInsetsSource: " + c);
        }
    }

    /**
     * Android 16 ships two 7-arg {@code addInsetsSource} overloads that differ only in
     * their 5th parameter — {@code Insets} vs {@code Rect}. Selecting by arity alone
     * picks arbitrarily and then throws inside system_server, so select by type: we
     * always supply an absolute {@code Rect} frame.
     */
    private static java.lang.reflect.Method pickInsetsMethod(String name) {
        java.lang.reflect.Method best = null;
        for (java.lang.reflect.Method m : wctClass().getDeclaredMethods()) {
            if (!m.getName().equals(name)) continue;
            Class<?>[] p = m.getParameterTypes();
            boolean rectFramed = p.length < 5 || p[4] == Rect.class;
            if (!rectFramed) continue;
            if (best == null || p.length > best.getParameterTypes().length) best = m;
        }
        if (best == null) throw new Refl.WmError("no Rect-framed " + name
                + " on WindowContainerTransaction");
        best.setAccessible(true);
        return best;
    }

    /** Long-lived owner for inset sources; WM holds a death recipient on it. */
    private static android.os.IBinder insetOwner;

    static android.os.IBinder insetOwner() {
        if (insetOwner == null) insetOwner = new android.os.Binder();
        return insetOwner;
    }

    /** Applies immediately. Correct for state; does NOT move an organized surface. */
    static void applyTransaction(Object wct) {
        Refl.callSig(organizer(), "applyTransaction", new Class<?>[]{wctClass()}, wct);
    }

    /** Wraps the transaction in a TRANSIT_CHANGE transition — this one moves pixels. */
    static Object startNewTransition(Object wct) {
        return Refl.callSig(organizer(), "startNewTransition",
                new Class<?>[]{int.class, wctClass()}, TRANSIT_CHANGE, wct);
    }

    /**
     * A transition where the platform has {@link #startNewTransition}, and the plain
     * transaction where it does not. Android 12 has no such method, and every verb that
     * called it unconditionally failed there with "no method". Applied plainly on a
     * Galaxy A13 (Android 12), a minimise and a restore land, and so does a raise among
     * windows — but a reorder ACROSS windows and the fullscreen desktop is accepted and
     * ignored, either way round, so FRONT and BACK check the stack after it ({@link #depth}).
     */
    static void transition(Object wct) {
        if (hasStartNewTransition()) {
            startNewTransition(wct);
        } else {
            applyTransaction(wct);
        }
    }

    /**
     * Whether this platform moves TASKS between displays, or still moves STACKS.
     *
     * The two take a different id for the same window, so a caller that has both
     * has to know which one to hand over.
     */
    static boolean hasRootTaskMove() {
        return Refl.hasMethod(atm().getClass(), "moveRootTaskToDisplay", int.class, int.class);
    }

    static boolean hasStartNewTransition() {
        try {
            return Refl.hasMethod(organizer().getClass(), "startNewTransition",
                    int.class, wctClass());
        } catch (Throwable t) {
            return false;
        }
    }

    /** Enforced by REMOVE_TASKS, not MANAGE_ACTIVITY_TASKS — verified granted to shell. */
    static void removeTask(int taskId) {
        Refl.callSig(atm(), "removeTask", new Class<?>[]{int.class}, taskId);
    }

    /**
     * A task's windowing mode, the way Android 10 and 11 change it: the task's stack takes the
     * mode (ActivityTaskManagerService#setTaskWindowingMode, MANAGE_ACTIVITY_STACKS, which
     * the shell holds). On Android 10 nothing else the shell can reach turns a full-screen
     * task into a window: `am start --windowingMode 5` re-delivers the intent to the task as
     * it is, and resizeTask refuses a task that is not freeform already ("resizeTask not
     * allowed", measured on a Redmi Note 7, Android 10). False where the call is gone
     * (Android 12 on, where a transaction does it) or the framework said no.
     */
    static boolean setTaskWindowingMode(int taskId, int mode) {
        if (!Refl.hasMethod(atm().getClass(), "setTaskWindowingMode", int.class, int.class, boolean.class)) {
            return false;
        }
        Object done = Refl.callSig(atm(), "setTaskWindowingMode",
                new Class<?>[]{int.class, int.class, boolean.class}, taskId, mode, true);
        return !Boolean.FALSE.equals(done);
    }

    /**
     * A task brought in front the way Recents does it (moveTaskToFront), for Android 10 and
     * 11, which have no window-organizer reorder. A click into a window there gives it the
     * focus and puts its stack on top, and on MIUI (Redmi Note 7, Android 10) the screen
     * kept the window that had been in front drawn over it: SurfaceFlinger's layers stayed
     * in the old order. Moving the task to front puts them right, as `am start` of it does,
     * without handing the app an intent. False where neither signature is there.
     */
    static boolean moveTaskToFront(int taskId) {
        Class<?> thread = Refl.cls("android.app.IApplicationThread");
        if (Refl.hasMethod(atm().getClass(), "moveTaskToFront",
                thread, String.class, int.class, int.class, android.os.Bundle.class)) {
            Refl.callSig(atm(), "moveTaskToFront",
                    new Class<?>[]{thread, String.class, int.class, int.class, android.os.Bundle.class},
                    null, "com.android.shell", taskId, 0, null);
            return true;
        }
        if (Refl.hasMethod(atm().getClass(), "moveTaskToFront", int.class, int.class, android.os.Bundle.class)) {
            Refl.callSig(atm(), "moveTaskToFront", new Class<?>[]{int.class, int.class, android.os.Bundle.class},
                    taskId, 0, null);
            return true;
        }
        return false;
    }

    /** Legacy mover, kept as a fallback and as the A/B control for the gate. */
    static void resizeTask(int taskId, Rect bounds) {
        Refl.callSig(atm(), "resizeTask", new Class<?>[]{int.class, Rect.class, int.class},
                taskId, bounds, 0 /* RESIZE_MODE_SYSTEM */);
    }

    /**
     * Move a whole root task to another display.
     *
     * This is how a window that belongs to the desktop is taken back after the phone
     * claimed it. ActivityStarter looks for a reusable task across EVERY display
     * ({@code RootWindowContainer#findTask} searches the preferred display area first and
     * then all the others), so a tap on the phone's own launcher — or a notification —
     * can resolve to a task living on the desktop and drag it off the monitor mid-use.
     * Nothing on the launch side can prevent that, because the launch is not ours.
     *
     * Named {@code moveRootTaskToDisplay} since Android 12; {@code moveStackToDisplay}
     * before that. Both are gated on INTERNAL_SYSTEM_WINDOW, which uid 2000 holds — the
     * same permission {@link #setShouldShowSystemDecors} already relies on.
     */
    static void moveTaskToDisplay(int taskId, int displayId) {
        Class<?>[] sig = new Class<?>[]{int.class, int.class};
        if (Refl.hasMethod(atm().getClass(), "moveRootTaskToDisplay", int.class, int.class)) {
            Refl.callSig(atm(), "moveRootTaskToDisplay", sig, taskId, displayId);
        } else {
            Refl.callSig(atm(), "moveStackToDisplay", sig, taskId, displayId);
        }
    }

    // ── display decoration policy ──────────────────────────────────────────
    //
    // The live device already runs DesktopModeWindowDecorViewModel with
    // isDesktopFirst=true on the scrcpy display, and creates a WindowDecoration +
    // Freeform Outline per task — but reserves no caption strip (task bounds ==
    // app bounds). These two knobs are what decides whether the platform's own
    // caption is allowed to appear. Both are gated on INTERNAL_SYSTEM_WINDOW,
    // which uid 2000 holds.

    static boolean shouldShowSystemDecors(int displayId) {
        return Boolean.TRUE.equals(Refl.callSig(windowManager(), "shouldShowSystemDecors",
                new Class<?>[]{int.class}, displayId));
    }

    static void setShouldShowSystemDecors(int displayId, boolean on) {
        Refl.callSig(windowManager(), "setShouldShowSystemDecors",
                new Class<?>[]{int.class, boolean.class}, displayId, on);
    }

    static boolean shouldShowIme(int displayId) {
        return Boolean.TRUE.equals(Refl.callSig(windowManager(), "shouldShowIme",
                new Class<?>[]{int.class}, displayId));
    }

    static void setShouldShowIme(int displayId, boolean on) {
        Refl.callSig(windowManager(), "setShouldShowIme",
                new Class<?>[]{int.class, boolean.class}, displayId, on);
    }

    static int uid() {
        return (Integer) Refl.callStatic(Refl.cls("android.os.Process"), "myUid",
                new Class<?>[]{});
    }
}
