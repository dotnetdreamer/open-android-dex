package com.ccrstech.openandroiddex.launcher;

import org.robolectric.annotation.Implementation;
import org.robolectric.annotation.Implements;

import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

/**
 * {@link LinuxCores} on a computer: how many cores the app has at this moment is
 * the test's to say, and what {@link PtyShadow} starts keeps for good those of
 * the one that started it, as on a phone.
 */
@Implements(value = LinuxCores.class, isInAndroidSdk = false)
public class CoresShadow {

    static final int ALL = 8;
    /** The app's own: 8 with a window on screen, 3 in a Samsung's background. */
    static volatile int self = ALL;
    /** The fast ones, one bit for each; 0 for a phone whose cores are all alike. */
    static volatile long fast;
    private static final Map<String, Integer> born = new ConcurrentHashMap<>();

    static void reset() {
        self = ALL;
        fast = 0;
        born.clear();
    }

    /** A process that was started by one with this many cores. */
    static void born(int pid, int cores) {
        born.put(String.valueOf(pid), cores);
    }

    @Implementation
    protected static int of(String pid) {
        return pid.equals("self") ? self : born.getOrDefault(pid, 0);
    }

    @Implementation
    protected static int all() {
        return ALL;
    }

    @Implementation
    protected static long fast() {
        return fast;
    }

    @Implementation
    protected static String where(String pid) {
        return of(pid) + " of " + ALL + " cores";
    }
}
