package com.ccrstech.openandroiddex.launcher;

/**
 * When a window that shows an install should ask for it again: state.env names
 * a phase on the way ({@link Linux#isInstallPhase}) and no {@code :linux}
 * process is alive to be doing it.
 *
 * Android takes that process when memory runs out. On a 2 GB Redmi 9A it took
 * it in the middle of an install while the install screen stayed up, and that
 * screen went on showing the last step for 28 minutes: nothing that dies to
 * SIGKILL writes a phase that says so. The only other ask is a window being
 * created, which a window that stayed up never is.
 *
 * Where Android brings the service back by itself, for remote access, "Open in
 * a browser" or a program that is kept running, there is a process again and
 * nothing is asked here: the service goes on with the install of its own accord
 * ({@code LinuxService.resumeCutOff}).
 *
 * After a grace, so that the start which wrote the phase has the time to bring
 * {@code :linux} up, and then on a cooldown. A second ask while a run is in
 * flight is ignored by the service ({@code LinuxService.provision}), and a run
 * that picks an install back up keeps the bar where it was.
 *
 * One per window. Not thread-safe: the windows call it from their main thread.
 */
final class InstallWatch {
    static final long GRACE_MS = 5_000;
    static final long RETRY_MS = 15_000;

    private boolean orphaned;
    private long orphanSince;
    private boolean asked;
    private long askedAt;

    /**
     * @param installPhase state.env's phase is one on the way to ready
     * @param linuxAlive   a {@code :linux} process is running
     * @param now          {@code SystemClock.uptimeMillis()}
     * @return true when the window should ask for the install now
     */
    boolean shouldAsk(boolean installPhase, boolean linuxAlive, long now) {
        if (!installPhase || linuxAlive) {
            orphaned = false;
            return false;
        }
        if (!orphaned) {
            orphaned = true;
            orphanSince = now;
            return false;
        }
        if (now - orphanSince < GRACE_MS) return false;
        if (asked && now - askedAt < RETRY_MS) return false;
        asked = true;
        askedAt = now;
        return true;
    }
}
