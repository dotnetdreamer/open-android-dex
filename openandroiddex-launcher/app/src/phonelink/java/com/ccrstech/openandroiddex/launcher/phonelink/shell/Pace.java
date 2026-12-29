package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import java.util.ArrayDeque;

/**
 * How fast texts may go out. Android counts what one app sends, and from the
 * 31st part within a minute on it asks a person at the phone each time
 * (SmsUsageMonitor). After hours out of reach a whole outbox comes at once, and
 * nobody may be at the phone: so the rest waits for the next minute. Plain
 * Java, for the tests.
 */
final class Pace {

    private static final int MOST = 30;
    private static final long MINUTE_MS = 60_000;
    /** A little for Android's clock being read later than ours. */
    private static final long LATER_MS = 2000;

    /** Android's number, less a tenth for whatever else sends as the shell. */
    private final int most;
    private final long minute;
    private final ArrayDeque<long[]> gone = new ArrayDeque<>();

    /** The two settings a maker may have changed the count and the minute with; null or no number: as Android has them. */
    Pace(String most, String minute) {
        int m = (int) number(most, MOST);
        this.most = m - m / 10;
        this.minute = number(minute, MINUTE_MS) + LATER_MS;
    }

    private static long number(String s, long usual) {
        try {
            long n = s == null ? 0 : Long.parseLong(s.trim());
            return n > 0 && n < 1_000_000_000 ? n : usual;
        } catch (NumberFormatException e) {
            return usual;
        }
    }

    /** How long until {@code parts} more may go; 0: now. */
    synchronized long wait(int parts, long now) {
        int n = 0;
        // One from later than now: the clock was set back since.
        gone.removeIf(g -> g[0] <= now - minute || g[0] > now + minute);
        for (long[] g : gone) n += g[1];
        if (n == 0 || n + parts <= most) return 0;
        for (long[] g : gone) {
            n -= g[1];
            if (n == 0 || n + parts <= most) return Math.max(1, g[0] + minute - now);
        }
        return 0;
    }

    synchronized void went(int parts, long now) {
        gone.add(new long[]{now, parts});
    }
}
