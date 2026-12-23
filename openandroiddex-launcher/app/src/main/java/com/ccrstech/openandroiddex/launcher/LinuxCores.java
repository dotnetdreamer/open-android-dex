package com.ccrstech.openandroiddex.launcher;

import java.io.BufferedReader;
import java.io.FileReader;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/**
 * How many of the phone's processor cores a process may use.
 *
 * <p>Android sorts processes into groups with cores of their own. An app is
 * moved from one to the other as its windows come and go: the one the user
 * looks at has all of them, and one in the background a phone's few small ones.
 * An app that runs only a foreground service is in the background in this
 * respect on Samsung's phones (LinuxService.coreGroupForLinux). What an app has
 * started is never moved: it stays for good in the group it was born in.
 */
final class LinuxCores {

    private LinuxCores() {
    }

    /**
     * The cores Android leaves this process, by its pid or "self"; 0 when it does not say. One that is
     * on fast ones only has all of them: {@link LinuxFastCores} has put it there, and lets it go again.
     */
    static int of(String pid) {
        long mask = mask("/proc/" + pid + "/status");
        return within(mask, fast()) ? all() : Long.bitCount(mask);
    }

    /** The cores this /proc/…/status says its process or thread may use, one bit for each; 0 when it does not say. */
    static long mask(String status) {
        // "ff", or "ff,ffffffff" with more than 32 of them
        String hex = value(status, "Cpus_allowed:").replace(",", "");
        try {
            return Long.parseUnsignedLong(hex.substring(Math.max(0, hex.length() - 16)), 16);
        } catch (NumberFormatException e) {
            return 0;
        }
    }

    /** These cores, one bit for each, are some of those and no others. */
    static boolean within(long mask, long of) {
        return mask != 0 && (mask & ~of) == 0;
    }

    private static long fast = -1;

    /** The phone's fast cores, one bit for each; 0 where all are much alike, or where it does not say. */
    static synchronized long fast() {
        if (fast == -1) {
            // What each can do at its best, by the kernel's own measure: the strongest is 1024.
            List<Integer> can = new ArrayList<>();
            for (String s; can.size() < 64 && !(s = value(
                    "/sys/devices/system/cpu/cpu" + can.size() + "/cpu_capacity", "")).isEmpty(); ) {
                can.add(Integer.parseInt(s));
            }
            fast = fast(can);
        }
        return fast;
    }

    /** Those that can do more than 60 % of what the strongest can. */
    static long fast(List<Integer> can) {
        int best = can.isEmpty() ? 0 : Collections.max(can);
        long mask = 0;
        for (int i = 0; i < can.size(); i++) if (can.get(i) * 10 > best * 6) mask |= 1L << i;
        return Long.bitCount(mask) == can.size() ? 0 : mask;
    }

    /** The cores the phone has. */
    static int all() {
        return LinuxService.cpuCount(value("/sys/devices/system/cpu/present", ""));
    }

    /** Half of them or fewer: what runs there is slow for it. */
    static boolean few(int cores, int all) {
        return cores > 0 && all > 0 && cores * 2 <= all;
    }

    /** For the log: which group a process is in, and what that leaves it. */
    static String where(String pid) {
        String group = value("/proc/" + pid + "/cpuset", "");
        return (group.isEmpty() ? "an unknown core group" : group) + ", " + of(pid) + " of " + all() + " cores";
    }

    /** What follows {@code key} at the start of a line of this file, or "". Read to its end: such files have no length. */
    private static String value(String file, String key) {
        try (BufferedReader r = new BufferedReader(new FileReader(file))) {
            for (String line; (line = r.readLine()) != null; ) {
                if (line.startsWith(key)) return line.substring(key.length()).trim();
            }
        } catch (Exception ignored) {
            // no such process any more, or not one of ours
        }
        return "";
    }
}
