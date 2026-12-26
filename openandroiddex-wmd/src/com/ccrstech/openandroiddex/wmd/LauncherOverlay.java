package com.ccrstech.openandroiddex.wmd;

import android.os.Process;

import java.io.File;
import java.io.IOException;
import java.io.RandomAccessFile;
import java.nio.channels.FileLock;
import java.util.HashSet;
import java.util.Set;
import java.util.function.BooleanSupplier;

/**
 * The launcher let draw over other apps, while something of this server's
 * needs it: the phone's touchpad, which is an overlay ({@link AppPad}), the
 * drag catcher on the phone's own screen, and, from Android 17, the ones on the
 * windows' displays ({@link AppDrags}), which are overlays there.
 *
 * <p>Given by whichever needs it first, unless the launcher has it already (a
 * desktop session gives it too, for its taskbar); taken back when the last
 * need goes, unless a desktop is running then — its taskbar is an overlay as
 * well. Who gave it is kept on the phone, not in this process: a server that
 * dies with it given (Android 17's fonts end one at its first live Calendar
 * icon) used to leave it given for good, the next server taking it for the
 * launcher's own.
 *
 * <p>The last need of all the servers on the phone, that is: the program that
 * shows the phone's own screen has one beside the app's ({@link AppServers}),
 * and the first of the two to be done is not to take it from the other.
 */
final class LauncherOverlay {

    private static final File DIR = new File("/data/local/tmp");
    /** A server gave it, and it is not back yet. */
    private static final File GIVEN = new File(DIR, "oadx-overlay-given");
    /** One for each server that needs it now, the process's number after it. */
    private static final String NEEDED = "oadx-overlay-needed-";
    /** What the servers take turns on while they give it and take it back: never deleted. */
    private static final File LOCK = new File(DIR, "oadx-overlay.lock");

    private static final Set<String> needs = new HashSet<>();

    private LauncherOverlay() {
    }

    /** {@code who} needs the launcher to draw over other apps: true if it may now. */
    static synchronized boolean need(String who) {
        needs.add(who);
        return turn(() -> {
            touch(needed(), "needed by this server");
            if (allowed()) return true;
            String out = AppTasks.exec(5, "cmd", "appops", "set", WmDaemon.LAUNCHER, "SYSTEM_ALERT_WINDOW", "allow");
            if (!allowed()) {
                AppServer.log("the launcher was not let draw over other apps, for " + who + " (" + out.trim() + ")");
                return false;
            }
            touch(GIVEN, "given");
            AppServer.log("the launcher may draw over other apps now, for " + who);
            return true;
        });
    }

    /**
     * {@code who} no longer needs it. With nothing else needing it, here or in
     * another server, it is taken back — if a server gave it, and no desktop
     * ({@code desktop}) is running on it.
     */
    static synchronized void release(String who, boolean desktop) {
        if (!needs.remove(who) || !needs.isEmpty()) return;
        turn(() -> {
            needed().delete();
            return desktop || takenBack("nothing here needs it");
        });
    }

    /**
     * What a server left given that was killed, taken back now: not only once
     * another has needed it too. Whether a desktop is running on it is asked
     * ({@code desktop}) only if there is something to take back.
     */
    static synchronized void recover(BooleanSupplier desktop) {
        if (!needs.isEmpty() || !GIVEN.exists() || desktop.getAsBoolean()) return;
        turn(() -> takenBack("a server that is gone had it given"));
    }

    /** Taken back, if a server gave it and none that is running needs it. In a {@link #turn}. */
    private static boolean takenBack(String why) {
        if (!GIVEN.exists() || neededElsewhere()) return true;
        AppTasks.exec(5, "cmd", "appops", "set", WmDaemon.LAUNCHER, "SYSTEM_ALERT_WINDOW", "default");
        if (!GIVEN.delete()) AppServer.log("the launcher's overlay app-op is back, but still marked as given here");
        AppServer.log("the launcher's drawing over other apps is taken back: " + why);
        return true;
    }

    /** Another server that is running needs it. What a killed one left says nothing, and goes. */
    private static boolean neededElsewhere() {
        File[] marks = DIR.listFiles((dir, name) -> name.startsWith(NEEDED));
        if (marks == null) return false;
        boolean needed = false;
        for (File f : marks) {
            if (AppServers.running(f.getName().substring(NEEDED.length()))) needed = true;
            else f.delete();
        }
        return needed;
    }

    /** This server's mark that it needs it. */
    private static File needed() {
        return new File(DIR, NEEDED + Process.myPid());
    }

    private static void touch(File mark, String says) {
        try {
            if (!mark.exists() && !mark.createNewFile()) throw new IOException("not made");
        } catch (Exception e) {
            AppServer.log("the launcher's overlay app-op is not marked as " + says + " (" + e.getMessage() + ")");
        }
    }

    /**
     * {@code body} with no other server giving it or taking it back meanwhile:
     * one that asks as another takes it back would find it still there, and
     * then be without it. With no lock to be had, without that care.
     */
    private static boolean turn(BooleanSupplier body) {
        try (RandomAccessFile file = new RandomAccessFile(LOCK, "rw"); FileLock ignored = file.getChannel().lock()) {
            return body.getAsBoolean();
        } catch (IOException e) {
            AppServer.log("the launcher's overlay app-op, with no turn among the servers (" + e.getMessage() + ")");
            return body.getAsBoolean();
        }
    }

    private static boolean allowed() {
        String out = AppTasks.exec(5, "cmd", "appops", "get", WmDaemon.LAUNCHER, "SYSTEM_ALERT_WINDOW");
        return out.contains("SYSTEM_ALERT_WINDOW: allow");
    }
}
