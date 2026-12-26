package com.ccrstech.openandroiddex.wmd;

import android.os.Process;

import java.io.File;
import java.nio.file.Files;
import java.util.HashSet;
import java.util.Set;

/**
 * The phone's own panel dark while its screen goes on in a window on the
 * computer (doc/phone-screen.md, "The phone's own panel"): {@link Screen}'s
 * lever, and when it is let go again.
 *
 * <p>Dark for as long as a window that asked for it has its computer. The panel
 * lights the moment the connection goes, not when the window gives up on it:
 * somebody may have pulled the cable, and has a black phone in the hand. Android
 * knows nothing of it and takes the panel for lit: the phone's own power button
 * puts the phone to sleep, and {@link AppScreen} wakes it again, lit. A phone
 * that has slept is not dark by our doing any more ({@link #slept}).
 */
final class ScreenDark {

    private static final File DIR = new File("/data/local/tmp");
    /**
     * There while a server has the panel dark, one for each, that server's
     * process after it: one that is killed meanwhile leaves the phone dark, and
     * the next one that starts lights it ({@link #recover}). And the first
     * of two to be done does not light it for the other's computer.
     */
    private static final String MARK = "oadx-screen-dark-";

    /** The windows that want it dark, and have their computer. */
    private static final Set<AppScreen> wanting = new HashSet<>();
    /** This server's mark was written, and nobody here has taken it away. */
    private static boolean marked;

    private ScreenDark() {
    }

    /** Whether the panel can be turned off from here at all. Not cheap the first time (Screen#panels). */
    static boolean can() {
        try {
            return !Screen.panels().isEmpty();
        } catch (Throwable t) {
            return false;
        }
    }

    static boolean on() {
        return Screen.isOff();
    }

    /** {@code w} wants it dark: false, and said, if the phone does not do it. */
    static synchronized boolean want(AppScreen w) {
        wanting.add(w);
        if (on()) return true;
        try {
            // Marked before it is dark: killed in between, the next one still lights it.
            Files.write(mine().toPath(), new byte[0]);
            marked = true;
        } catch (Throwable t) {
            AppServer.log("the dark panel is not marked (" + t + ")");
        }
        try {
            Screen.power(false);
            return true;
        } catch (Throwable t) {
            AppServer.log("the phone's panel stays on: " + t.getMessage());
            wanting.remove(w);
            try {
                // Of two panels one may have gone dark before the other refused.
                Screen.power(true);
            } catch (Throwable ignored) {
                // refused as well: then nothing went dark
            }
            unmark();
            return false;
        }
    }

    /** {@code w} does not want it dark, or has lost its computer: lit, unless another window wants it so. */
    static synchronized void leave(AppScreen w) {
        if (!wanting.remove(w) || !wanting.isEmpty()) return;
        if (!AppServer.phoneAwake()) {
            // Its power button was pressed a moment ago.
            slept();
            return;
        }
        if (darkElsewhere()) {
            // Theirs from here on, and nothing of ours to undo.
            slept();
            return;
        }
        Screen.restore();
        if (!on()) unmark();
    }

    /** The phone has slept: it lights its panel by itself as it wakes, and turning it on now would light a sleeping phone. */
    static synchronized void slept() {
        wanting.clear();
        Screen.slept();
        unmark();
    }

    /** The phone sleeps, which ends it for every server: each finds its mark gone ({@link #over}). */
    static synchronized void sleeps() {
        for (File f : marks()) f.delete();
        slept();
    }

    /**
     * Not dark any more, though nobody here lit it: the phone has slept, and
     * another window of this server's, or another server's, saw it first and
     * had it awake again before this one looked.
     */
    static synchronized boolean over() {
        return !on() || marked && !mine().exists();
    }

    /**
     * Lit, whatever Android thinks. Woken before it had quite gone to sleep a
     * phone does not light its panel by itself: to Android it never went out.
     * For a phone that is awake.
     */
    static synchronized void light() {
        if (on() || darkElsewhere()) return;
        try {
            Screen.power(true);
        } catch (Throwable t) {
            AppServer.log("the phone's panel is not lit: " + t.getMessage());
        }
    }

    /** A panel left dark by a server that was killed, lit. For a phone that is awake. */
    static synchronized void recover() {
        int left = marks().length;
        if (on() || left == 0 || darkElsewhere() || marks().length == left) return;
        try {
            Screen.power(true);
            AppServer.log("the phone's panel, left dark by a server that is gone, is lit");
        } catch (Throwable t) {
            AppServer.log("a panel left dark: " + t.getMessage());
        }
    }

    /** This server's mark. */
    private static File mine() {
        return new File(DIR, MARK + Process.myPid());
    }

    private static void unmark() {
        marked = false;
        mine().delete();
    }

    private static File[] marks() {
        File[] marks = DIR.listFiles((dir, name) -> name.startsWith(MARK));
        return marks == null ? new File[0] : marks;
    }

    /** Another server that is running has it dark. What a killed one left goes. */
    private static boolean darkElsewhere() {
        boolean dark = false;
        for (File f : marks()) {
            String pid = f.getName().substring(MARK.length());
            if (pid.equals(String.valueOf(Process.myPid()))) continue;
            if (AppServers.running(pid)) dark = true;
            else f.delete();
        }
        return dark;
    }
}
