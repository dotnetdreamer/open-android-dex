package com.ccrstech.openandroiddex.launcher;

/**
 * What LinuxService does once linux-setup.sh has exited on its own, neither
 * stopped for Skip or Restart nor for a wipe: nothing, run it again, or say
 * the install failed.
 *
 * The script ends every run with a verdict: ready, or an error the install
 * screen offers Retry on. A run that exits with state.env's phase still on
 * the way ({@link Linux#isInstallPhase}) was killed from outside, the script
 * and not the app: Android's limit on an app's child processes, or its
 * low-memory killer picking the script. The {@code :linux} process lives
 * on, so the install window's watch (InstallWatch), which asks again only
 * when no {@code :linux} process is alive, never did: the bar stood at its
 * last step until the window was opened again (audit, 2026-12-13).
 *
 * Such a run is picked straight back up, as the stamps allow, twice in a
 * row at most. A third in a row is a failure that says so, with Retry: a
 * run that dies at the same point each time must not loop for ever. A run
 * with a verdict starts the count again.
 *
 * One per process, like the service's provisioning flag. Not thread-safe:
 * only the service's io thread, one thread, asks.
 */
final class SetupEnd {
    enum Next { NOTHING, AGAIN, FAILED }

    /** Runs in a row that may end with no verdict and still be run again. */
    static final int AGAIN_MAX = 2;

    private int silentInARow;

    /**
     * @param onTheWay state.env's phase, read after the script exited, is
     *                 one on the way to ready
     */
    Next after(boolean onTheWay) {
        if (!onTheWay) {
            silentInARow = 0;
            return Next.NOTHING;
        }
        if (++silentInARow <= AGAIN_MAX) return Next.AGAIN;
        silentInARow = 0;
        return Next.FAILED;
    }
}
