package com.ccrstech.openandroiddex.launcher;

import android.content.BroadcastReceiver;
import android.content.Context;

import org.json.JSONObject;

import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;

/**
 * Where the classes in this folder call the launcher's own half of Linux.
 *
 * <p>This folder is compiled into two apps: the launcher, which the desktop app
 * brings, and LinuxOnDroid. The launcher has one source folder more
 * (app/src/phonelink, see app/build.gradle), and nothing of what is in there may
 * reach LinuxOnDroid. So no class here names a class of that folder: this one
 * asks for its face by name, once, and every call below does nothing where the
 * answer is that there is none. LinuxOnDroid is then what it would be without
 * this class.
 *
 * <p>The calls say what has just happened to Linux and nothing more; what
 * follows from it is that folder's business. None of them throws, and none
 * holds its caller up for longer than a few files take.
 */
final class PhoneLinkHook {

    /** PhoneLink's static methods are called by name: the names below and there belong together. */
    private static final String FACE = "com.ccrstech.openandroiddex.launcher.phonelink.PhoneLink";
    private static final Class<?> THERE = find();

    private PhoneLinkHook() {
    }

    private static Class<?> find() {
        try {
            return Class.forName(FACE);
        } catch (ClassNotFoundException | LinkageError notInThisApp) {
            return null;
        }
    }

    /** This app is the one that has it. */
    static boolean here() {
        return THERE != null;
    }

    /** A Linux session is about to start on this X display ({@link LinuxAppsLink#DESKTOP} or WINDOWS). In ":linux". */
    static void sessionStarting(Context ctx, String display) {
        call("sessionStarting", new Class<?>[]{Context.class, String.class}, ctx, display);
    }

    /**
     * That session is over. {@code asked}: stopped by this app, or logged out of;
     * else it fell over, or never came up. Not said when this process was killed with it.
     */
    static void sessionEnded(Context ctx, String display, boolean asked) {
        call("sessionEnded", new Class<?>[]{Context.class, String.class, boolean.class}, ctx, display, asked);
    }

    /**
     * A run of the setup is about to begin on this thread. True when it is to wait:
     * nobody has asked for it to use mobile data, and there is nothing else now.
     * It is asked for again when there is. In ":linux".
     */
    static boolean setupWaits(Context ctx) {
        return Boolean.TRUE.equals(call("setupWaits", new Class<?>[]{Context.class}, ctx));
    }

    /** A run of the setup ended, well or not, and no other follows it by itself. In ":linux". */
    static void setupEnded(Context ctx) {
        call("setupEnded", new Class<?>[]{Context.class}, ctx);
    }

    /** Linux is about to be uninstalled, and all of it is still there. Some seconds at most. In ":linux". */
    static void removing(Context ctx) {
        call("removing", new Class<?>[]{Context.class}, ctx);
    }

    /** Linux was uninstalled, and nothing of it is left. In ":linux". */
    static void removed(Context ctx) {
        call("removed", new Class<?>[]{Context.class}, ctx);
    }

    /** Android should bring ":linux" back if it takes the process now. */
    static boolean sticky(Context ctx) {
        return Boolean.TRUE.equals(call("sticky", new Class<?>[]{Context.class}, ctx));
    }

    /** Linux goes on with nothing of it on the screen (LinuxActivity's end, SamsungSlowdown). */
    static boolean unattended(Context ctx) {
        return Boolean.TRUE.equals(call("unattended", new Class<?>[]{Context.class}, ctx));
    }

    /** Linux's window shows the desktop on the phone's own screen, or (false) on another one. null: it no longer does. */
    static void shownOn(Context ctx, Boolean phone) {
        call("shownOn", new Class<?>[]{Context.class, Boolean.class}, ctx, phone);
    }

    /**
     * The app is back after something ended its processes, or the desktop has just
     * come up. {@code receiver}: of the receiver this is called from, else null.
     */
    static void resume(Context ctx, String why, BroadcastReceiver.PendingResult receiver) {
        call("resume", new Class<?>[]{Context.class, String.class, BroadcastReceiver.PendingResult.class}, ctx, why, receiver);
    }

    /** The one program of a small Linux ({@link Linux#small}) is not wanted now, and so it is not in there. */
    static boolean screenEmpty(Context ctx) {
        return Boolean.TRUE.equals(call("screenEmpty", new Class<?>[]{Context.class}, ctx));
    }

    /** ...and what it is called in Linux's menu, the name of its .desktop file without the ending. null: it is not in there. */
    static String screenApp(Context ctx) {
        return (String) call("screenApp", new Class<?>[]{Context.class}, ctx);
    }

    /** Somebody opens that program on the phone: it comes to the front in the Linux that runs, or in the one that starts now. */
    static void screenAppWanted(Context ctx) {
        call("screenAppWanted", new Class<?>[]{Context.class}, ctx);
    }

    /**
     * No desktop yet, and this phone brings it up by itself: after a restart of the phone,
     * an update of the app, the end of the setup. Asking starts nothing. In ":linux".
     */
    static boolean comesUp(Context ctx) {
        return Boolean.TRUE.equals(call("comesUp", new Class<?>[]{Context.class}, ctx));
    }

    /** What a computer asks about this phone (RemoteProvider's status): its own word added. */
    static void describe(Context ctx, JSONObject out) {
        call("describe", new Class<?>[]{Context.class, JSONObject.class}, ctx, out);
    }

    private static Object call(String name, Class<?>[] types, Object... with) {
        if (THERE == null) return null;
        try {
            Method m = THERE.getMethod(name, types);
            return m.invoke(null, with);
        } catch (InvocationTargetException e) {
            DexLog.warn("link", name, e.getCause());
        } catch (ReflectiveOperationException | RuntimeException e) {
            DexLog.warn("link", name, e);
        }
        return null;
    }
}
