package com.ccrstech.openandroiddex.wmd;

import android.os.Binder;
import android.os.IBinder;
import android.os.Parcel;
import android.os.RemoteException;
import android.view.Display;

import org.json.JSONException;
import org.json.JSONObject;

/**
 * The phone's own screen, as it is held at one moment: its size, which way up,
 * how dense, and how many pictures a second its panel makes. Read, never set.
 */
final class PhoneScreen {

    /** Its size as it is held now, in its own pixels. */
    final int width;
    final int height;
    /** How far it is turned from the way it was built, in quarters (Surface.ROTATION_*). */
    final int rot;
    final int dpi;
    /** What SurfaceFlinger calls what is on it: a mirror made the old way names it (ScreenMirror). */
    final int layerStack;
    /** The most pictures a second it can make in the mode it is in, or in one of the same size. */
    final int rate;

    private PhoneScreen(int width, int height, int rot, int dpi, int layerStack, int rate) {
        this.width = width;
        this.height = height;
        this.rot = rot;
        this.dpi = dpi;
        this.layerStack = layerStack;
        this.rate = rate;
    }

    /** The screen now. */
    static PhoneScreen now() {
        Object displays = Refl.callStatic(Refl.cls("android.hardware.display.DisplayManagerGlobal"),
                "getInstance", new Class<?>[]{});
        Object info = Refl.callSig(displays, "getDisplayInfo", new Class<?>[]{int.class}, Display.DEFAULT_DISPLAY);
        if (info == null) throw new Refl.WmError("the phone does not say what its screen is");
        return new PhoneScreen((Integer) Refl.field(info, "logicalWidth"), (Integer) Refl.field(info, "logicalHeight"),
                (Integer) Refl.field(info, "rotation"), (Integer) Refl.field(info, "logicalDensityDpi"),
                (Integer) Refl.field(info, "layerStack"), rate(info));
    }

    /** The fastest of the panel's modes that has the size it has now: a panel that slows down while nothing moves speeds up again. */
    private static int rate(Object info) {
        float most = 0;
        try {
            Display.Mode now = (Display.Mode) Refl.callSig(info, "getMode", new Class<?>[]{});
            most = now.getRefreshRate();
            for (Display.Mode m : (Display.Mode[]) Refl.field(info, "supportedModes")) {
                if (m.getPhysicalWidth() == now.getPhysicalWidth() && m.getPhysicalHeight() == now.getPhysicalHeight()) {
                    most = Math.max(most, m.getRefreshRate());
                }
            }
        } catch (Refl.WmError e) {
            // a build that keeps its modes elsewhere: what nearly every panel makes
        }
        return most < 1 ? 60 : Math.round(most);
    }

    /** Nothing a computer is told of has changed since {@code o}. */
    boolean same(PhoneScreen o) {
        return o != null && width == o.width && height == o.height && rot == o.rot && dpi == o.dpi && layerStack == o.layerStack;
    }

    /** The computer's word for it. */
    JSONObject json() {
        try {
            return new JSONObject().put("t", "screen").put("w", width).put("h", height).put("rot", rot).put("dpi", dpi);
        } catch (JSONException e) {
            throw new IllegalStateException(e); // whole numbers: never
        }
    }

    // ── what lies over the apps on it ──

    /** Its lock screen is up, or taken not to be where Android will not say. */
    static boolean locked() {
        try {
            return Boolean.TRUE.equals(Refl.callSig(Wm.windowManager(), "isKeyguardLocked", new Class<?>[]{}));
        } catch (Refl.WmError e) {
            return false;
        }
    }

    /** Its notifications pulled down, or its quick settings; anything else shuts what is down. */
    static void panel(String what) {
        IBinder b = (IBinder) Refl.callStatic(Refl.cls("android.os.ServiceManager"), "getService", new Class<?>[]{String.class}, "statusbar");
        Object bar = Refl.callStatic(Refl.cls("com.android.internal.statusbar.IStatusBarService$Stub"), "asInterface",
                new Class<?>[]{IBinder.class}, b);
        switch (what) {
            case "notifications":
                // Some makers' builds want a number with it (scrcpy's StatusBarManager).
                if (Refl.hasMethod(bar.getClass(), "expandNotificationsPanel")) Refl.call(bar, "expandNotificationsPanel");
                else Refl.call(bar, "expandNotificationsPanel", 0);
                break;
            case "settings":
                // Which of the quick settings to open: none in particular.
                Refl.callSig(bar, "expandSettingsPanel", new Class<?>[]{String.class}, (Object) null);
                break;
            default:
                Refl.call(bar, "collapsePanels");
        }
    }

    // ── hearing of a change ──

    /**
     * Word that the screen may have changed: turned, or given another size.
     * Only a hint to look again ({@link #now}), and it comes on a binder's
     * thread.
     *
     * <p>From the window manager, by two calls. The one for rotations is there
     * in every Android this runs on and speaks as the screen turns; the other
     * speaks of a new size or density too (a folding phone opened, a resolution
     * chosen in Settings), from Android 11. DisplayManager's own listener, the
     * one an app has, says nothing to a process like this one from Android 14:
     * it holds its words back from what it takes for an app at rest.
     */
    static final class Watch {
        private static final String TURNS = "android.view.IRotationWatcher";
        private static final String CHANGES = "android.view.IDisplayWindowListener";

        private final Object turns;
        private final Object changes;

        Watch(Runnable changed) {
            turns = listen(TURNS, changed);
            boolean ok = false;
            try {
                Refl.callSig(Wm.windowManager(), "watchRotation", new Class<?>[]{Refl.cls(TURNS), int.class},
                        turns, Display.DEFAULT_DISPLAY);
                ok = true;
            } catch (Refl.WmError e) {
                AppServer.log("the phone does not say when its screen turns (" + e.getMessage() + ")");
            }
            Object more = null;
            try {
                more = listen(CHANGES, changed);
                Refl.callSig(Wm.windowManager(), "registerDisplayWindowListener", new Class<?>[]{Refl.cls(CHANGES)}, more);
            } catch (Refl.WmError e) {
                more = null;
                if (!ok) AppServer.log("nor when it changes (" + e.getMessage() + "): it is looked at now and then");
            }
            changes = more;
        }

        /** An AIDL interface of ours whose every word means the same: look again. */
        static Object listen(String name, Runnable changed) {
            Binder ears = new Binder() {
                @Override
                protected boolean onTransact(int code, Parcel data, Parcel reply, int flags) throws RemoteException {
                    if (code < IBinder.FIRST_CALL_TRANSACTION || code > IBinder.LAST_CALL_TRANSACTION) {
                        return super.onTransact(code, data, reply, flags);
                    }
                    changed.run();
                    return true;
                }
            };
            ears.attachInterface(null, name);
            return Refl.callStatic(Refl.cls(name + "$Stub"), "asInterface", new Class<?>[]{IBinder.class}, ears);
        }

        void stop() {
            try {
                Refl.callSig(Wm.windowManager(), "removeRotationWatcher", new Class<?>[]{Refl.cls(TURNS)}, turns);
            } catch (Refl.WmError ignored) {
                // it was never heard
            }
            if (changes == null) return;
            try {
                Refl.callSig(Wm.windowManager(), "unregisterDisplayWindowListener", new Class<?>[]{Refl.cls(CHANGES)}, changes);
            } catch (Refl.WmError ignored) {
                // the same
            }
        }
    }
}
