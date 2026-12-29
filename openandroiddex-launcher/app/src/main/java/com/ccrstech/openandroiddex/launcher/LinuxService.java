package com.ccrstech.openandroiddex.launcher;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.ServiceConnection;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;

import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.security.MessageDigest;
import java.util.Map;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * Owns the Linux container's whole lifecycle inside this app: download +
 * verify the rootfs, run the provisioning script, and host the proot / Xvnc /
 * websockify runtime. Everything runs as this app's uid in its own storage —
 * no daemon, no shell, no PC. It is a foreground service so Android does not
 * reap the long-running native process tree while the desktop window sits in
 * the background.
 *
 * Driven by start intents, never bound: PROVISION (idempotent, safe to fire on
 * every launcher start), RERUN (the install screen's Skip and Restart: stop
 * the run in flight and start the next), START w h, STOP. When the app is
 * force-stopped (e.g. the PC ends a DeX session) Android kills every process
 * of this uid, which takes the runtime down with it; the rootfs, living in
 * private storage, survives for next time — and an install it cut off picks
 * itself up again from RemoteResumeReceiver.
 */
public class LinuxService extends Service {

    static final String ACTION_PROVISION = "com.ccrstech.openandroiddex.launcher.linux.PROVISION";
    static final String ACTION_START = "com.ccrstech.openandroiddex.launcher.linux.START";
    static final String ACTION_STOP = "com.ccrstech.openandroiddex.launcher.linux.STOP";
    /** The Linux window is gone, and a desktop that runs goes on without it: {@link #windowGone}. */
    static final String ACTION_WINDOW_GONE = "com.ccrstech.openandroiddex.launcher.linux.WINDOW_GONE";
    /** Wipe the container and build it again from nothing. */
    static final String ACTION_RESET = "com.ccrstech.openandroiddex.launcher.linux.RESET";
    /** Wipe the container and leave it gone, with the storage free. */
    static final String ACTION_UNINSTALL = "com.ccrstech.openandroiddex.launcher.linux.UNINSTALL";
    /**
     * Stop the setup run in flight, if there is one, and start a fresh run:
     * what Skip and Restart on the install screen send, after recording what
     * the next run should do differently. See {@link #skipStep} and
     * {@link #restartStep}.
     */
    static final String ACTION_RERUN = "com.ccrstech.openandroiddex.launcher.linux.RERUN";
    /** Remote access on: the tunnel and the guest's sshd. See {@link RemoteHost}. */
    static final String ACTION_REMOTE_ON = "com.ccrstech.openandroiddex.launcher.linux.REMOTE_ON";
    static final String ACTION_REMOTE_OFF = "com.ccrstech.openandroiddex.launcher.linux.REMOTE_OFF";
    /** Start remote access again if the user left it on — boot, an update, a PC session ending. */
    static final String ACTION_REMOTE_RESUME = "com.ccrstech.openandroiddex.launcher.linux.REMOTE_RESUME";
    /** Open "Add a computer" with the code in {@link #EXTRA_CODE}. */
    static final String ACTION_REMOTE_PAIR = "com.ccrstech.openandroiddex.launcher.linux.REMOTE_PAIR";
    static final String ACTION_REMOTE_PAIR_CANCEL = "com.ccrstech.openandroiddex.launcher.linux.REMOTE_PAIR_CANCEL";
    /** A computer on the cable is about to open the desktop as video: be up to answer. See {@link LinuxStream}. */
    static final String ACTION_STREAM = "com.ccrstech.openandroiddex.launcher.linux.STREAM";
    /** The page a browser is served, in the APK's assets: never the guest's, which root in Linux can rewrite. */
    static final String BROWSER_ASSETS = "linux/browser/";
    /**
     * Start a Linux app as a window of its own (doc/linux-windows.md): the
     * window session first, if it is not running, then the app in it.
     */
    static final String ACTION_WIN_RUN = "com.ccrstech.openandroiddex.launcher.linux.WIN_RUN";
    /** End the window session, and every app in it. */
    static final String ACTION_WIN_STOP = "com.ccrstech.openandroiddex.launcher.linux.WIN_STOP";
    /**
     * Start the desktop with no window: "Start Linux with the phone" (see
     * {@link LinuxBoot}), at the size it last had and with its sound off.
     */
    static final String ACTION_BOOT_START = "com.ccrstech.openandroiddex.launcher.linux.BOOT_START";
    /**
     * "Open in a browser" (LinuxOnDroid's Settings): listen for a browser on the
     * phone's network, and keep listening while the switch is on. Also what
     * brings it back after a boot or an update. See {@link LinuxBrowserServer}.
     */
    static final String ACTION_BROWSER_ON = "com.ccrstech.openandroiddex.launcher.linux.BROWSER_ON";
    static final String ACTION_BROWSER_OFF = "com.ccrstech.openandroiddex.launcher.linux.BROWSER_OFF";
    /** Every browser was signed out on the phone: one watching now is ended, and told. */
    static final String ACTION_BROWSER_SIGNOUT = "com.ccrstech.openandroiddex.launcher.linux.BROWSER_SIGNOUT";
    /**
     * Something of a Linux without a desktop is about to run, or should be
     * running again: be up for as long as it does. See {@link LinuxHeadless}.
     */
    static final String ACTION_GUEST = "com.ccrstech.openandroiddex.launcher.linux.GUEST";
    /** The program the user keeps running in it: Start, Stop, and Start again. */
    static final String ACTION_PROGRAM_START = "com.ccrstech.openandroiddex.launcher.linux.PROGRAM_START";
    static final String ACTION_PROGRAM_STOP = "com.ccrstech.openandroiddex.launcher.linux.PROGRAM_STOP";
    static final String ACTION_PROGRAM_RESTART = "com.ccrstech.openandroiddex.launcher.linux.PROGRAM_RESTART";
    /**
     * All of Linux, ended: the desktop, the terminals and the program. STOP is
     * the desktop alone, since closing its window must not take a server down.
     */
    static final String ACTION_SHUTDOWN = "com.ccrstech.openandroiddex.launcher.linux.SHUTDOWN";
    static final String EXTRA_W = "w";
    static final String EXTRA_H = "h";
    static final String EXTRA_CODE = "code";
    static final String EXTRA_CMD = "cmd";
    static final String EXTRA_DPI = "dpi";
    /** On REMOTE_OFF: it came from the notification's Turn off. */
    private static final String EXTRA_FROM_NOTIFICATION = "from_notification";
    /** On BROWSER_ON: the switch was just turned on, on screen; start the desktop too. */
    private static final String EXTRA_PRESTART = "prestart";

    private static final String CHANNEL = "linux";
    private static final int NOTIF_ID = 0x1D;

    /** One provisioning run at a time, across every intent that asks for one. */
    private static final AtomicBoolean provisioning = new AtomicBoolean(false);
    /**
     * A Skip or Restart stopped the run in flight so a new one can take over:
     * provision() goes straight into the next run instead of finishing.
     */
    private static final AtomicBoolean rerun = new AtomicBoolean(false);
    /** Runs that ended killed, with no verdict, and what follows them. io only. */
    private static final SetupEnd setupEnd = new SetupEnd();
    /** linux-setup.sh while it runs, for {@link #stopSetup}. One per process, like provisioning. */
    private static volatile Process setupProc;

    /**
     * One thread, as Executors.newSingleThreadExecutor() gives, but with its
     * queue in reach: idleStop must not stop the service while a start's work
     * still waits here (see {@link #workQueued}).
     */
    private final ThreadPoolExecutor io = new ThreadPoolExecutor(
            1, 1, 0L, TimeUnit.MILLISECONDS, new LinkedBlockingQueue<>());
    private final android.os.Handler mainHandler = new android.os.Handler(android.os.Looper.getMainLooper());
    /**
     * ":linuxapps", where the apps a session starts run (LinuxAppsService):
     * held while a desktop or a window session is up, so that Android, short
     * of processes, closes an app before the session itself.
     */
    private final LinuxAppsLink appsProcess = new LinuxAppsLink(this);
    /** Remote access, while it is on. Never null after onCreate. */
    private RemoteHost remote;
    /** A Linux without a desktop, at work; null in the desktop's build, which has none. */
    private LinuxHeadless headless;
    /** What the notification said last, so a remote change can repost it. */
    private String foregroundText;
    /** Kept only so the runtime process is not GC-reaped mid-life. */
    private Process runtimeProc;
    /**
     * The runtime this process spawned, for {@link #runtimeAlive}. Static
     * because the runtime belongs to the process, which can outlive an
     * instance of this service.
     */
    private static volatile Process liveRuntime;

    /**
     * A runtime this process started is still running.
     *
     * rt.pid alone cannot say so: linux-rt.sh removes it when the session
     * ends, but a runtime killed along with this process — an app update, a
     * force-stop, the PC's end-of-session clean-up — leaves the file behind,
     * naming a desktop that is gone. Remote access asks this before telling a
     * computer the desktop is up; a runtime always dies with the process that
     * started it, so one this process did not start is not running.
     */
    static boolean runtimeAlive() {
        Process p = liveRuntime;
        return p != null && p.isAlive();
    }
    /**
     * True from the instant we spawn a runtime until we stop it. Guards against
     * the double-start race: two START intents can both see rt.pid absent
     * (the runtime writes it a beat after spawn), and the second Xvnc then
     * fails to bind the port while rt.pid ends up pointing at the loser —
     * leaving a working desktop the window never connects to.
     */
    private volatile boolean runtimeUp;
    /** elapsedRealtime of the last spawn; see idleStop. */
    private volatile long runtimeSpawnedAt;
    /**
     * Wipes (a reset or an uninstall) sent to io and not yet finished.
     *
     * A wipe is queued like everything else, and io is a single thread, so
     * without this one sent during an install waited out the whole install,
     * which can be most of an hour, and only then deleted what it had just
     * built. While this is above zero an install in flight is stopped
     * (onStartCommand, runSetup, the download loop), a provision queued ahead
     * of the wipe stands aside, and idleStop leaves the service up: the work
     * still queued behind it would go with the service.
     */
    private final java.util.concurrent.atomic.AtomicInteger wipesQueued =
            new java.util.concurrent.atomic.AtomicInteger();
    /** Newest start we have seen, so idleStop cannot cancel a start in flight. */
    private volatile int lastStartId;
    /** No start has come yet. Main thread. */
    private boolean untouched = true;
    /**
     * onStartCommand calls running on the main thread. One is counted from
     * before it moves lastStartId until the work it sends to io is queued, so
     * idleStop can tell a start whose work has not run yet; see idleStop.
     */
    private final java.util.concurrent.atomic.AtomicInteger startsInProgress =
            new java.util.concurrent.atomic.AtomicInteger();
    /** idleStop as queued on io, told apart from the work it waits for. */
    private final Runnable idleStopTask = this::idleStop;

    /**
     * Provision if — and only if — there is anything to provision.
     *
     * The check is here rather than inside the service because starting a
     * foreground service is the expensive, dangerous part. The desktop kicks
     * this on every launch, and on a busy first launch the main thread did not
     * get round to onStartCommand inside the platform's five-second window; the
     * framework then threw ForegroundServiceDidNotStartInTimeException, which
     * force-finished LinuxActivity AND LauncherActivity — the taskbar vanishing
     * and the display going black on the first Linux open, with the desktop
     * needing a relaunch. Reading four small files off the main thread costs
     * nothing and skips the service entirely in the common case.
     */
    static void provision(Context ctx) {
        final Context app = ctx.getApplicationContext();
        new Thread(() -> {
            // An uninstall that was asked for and is not done: the process
            // died in the middle of the wipe, or the start that asked for it
            // never landed. Every way the app opens comes through here (the
            // desktop 3 s into its start, the Linux window, the home screen),
            // and nothing else would come back for it: the removing marker
            // holds provisioning off, and the uninstall turned remote access,
            // the one thing that restarts the service by itself, off first.
            // So it is finished from here. A removal that is running already
            // ignores the second ask (queueWipe).
            if (Linux.isRemoving(app)) {
                DexLog.step("linux", "an uninstall is not finished; asking the service to finish it");
                send(app, ACTION_UNINSTALL, 0, 0);
                return;
            }
            // Linux.needsProvision answers false while the chooser has not been
            // through, which is what keeps the desktop's provision-on-launch
            // from starting a 1.5 GB download behind a question nobody has been
            // shown. Said out loud here rather than folded into the line below,
            // because "already provisioned" would be a lie about a phone with
            // no container on it at all.
            if (Linux.needsAppChoice(app)) {
                DexLog.step("linux", "waiting for the app choice before installing");
                return;
            }
            if (!Linux.needsProvision(app)) {
                DexLog.step("linux", "already provisioned (v" + Linux.PAYLOAD_VERSION
                        + " f" + Linux.FEATURE_LEVEL + ") — " + Linux.installedApps(app));
                return;
            }
            send(app, ACTION_PROVISION, 0, 0);
        }, "linux-provision-check").start();
    }

    /**
     * Pick up an install that was cut off — see RemoteResumeReceiver.
     * Synchronous, unlike {@link #provision(Context)}: it is called from inside
     * a broadcast, and a thread spawned there can be frozen along with the
     * process the moment onReceive returns. Every test that decides whether
     * there is work is the service's own, in provision().
     *
     * @return false when Android refused the start from where we are
     */
    static boolean resumeInstall(Context ctx) {
        return send(ctx, ACTION_PROVISION, 0, 0);
    }

    /**
     * Finish an uninstall that was cut off: what RemoteResumeReceiver does on
     * a boot, an update or the end of a desktop session, synchronously for the
     * same reason {@link #resumeInstall} is.
     *
     * @return false when Android refused the start from where we are
     */
    static boolean finishRemoval(Context ctx) {
        return send(ctx, ACTION_UNINSTALL, 0, 0);
    }

    static void start(Context ctx, int w, int h) {
        send(ctx, ACTION_START, w, h);
    }

    /**
     * The desktop, started at boot with nobody looking (LinuxBoot): no window
     * to give it a size, so the size it last had, and no sound until a window
     * opens. Synchronous, like {@link #resumeInstall}, because it is called
     * from inside a broadcast.
     *
     * @return false when Android refused the start from where we are
     */
    static boolean bootStart(Context ctx) {
        return send(ctx, ACTION_BOOT_START, 0, 0);
    }

    static void stop(Context ctx) {
        send(ctx, ACTION_STOP, 0, 0);
    }

    /**
     * The window is gone, and nobody asked for Linux to end: a desktop that is
     * needed with nobody looking ({@link PhoneLinkHook#unattended}) goes on, as
     * one does that came up with the phone, with its sound off. Where none is up,
     * this clears away what a session has left, as {@link #stop} does.
     */
    static void windowGone(Context ctx) {
        send(ctx, ACTION_WINDOW_GONE, 0, 0);
    }

    /** Everything Linux runs, ended ({@link #ACTION_SHUTDOWN}). */
    static void shutDown(Context ctx) {
        // Here and not only there: a restart of the service that overtakes the
        // intent must not bring the program back.
        LinuxHeadless.setWanted(ctx, false);
        send(ctx, ACTION_SHUTDOWN, 0, 0);
    }

    /**
     * A terminal or the program is about to start, or its switch changed: have
     * the service up, which keeps the process, and what runs in it, alive.
     *
     * @return false when Android refused the start from where we are
     */
    static boolean guestStarts(Context ctx) {
        return send(ctx, ACTION_GUEST, 0, 0);
    }

    /** Start the program, and keep it running until {@link #programStop}. */
    static void programStart(Context ctx) {
        LinuxHeadless.setWanted(ctx, true);
        lift(ctx);
        send(ctx, ACTION_PROGRAM_START, 0, 0);
    }

    static void programStop(Context ctx) {
        LinuxHeadless.setWanted(ctx, false);
        send(ctx, ACTION_PROGRAM_STOP, 0, 0);
    }

    /** Stop it and start it, with the text it has now. */
    static void programRestart(Context ctx) {
        LinuxHeadless.setWanted(ctx, true);
        lift(ctx);
        send(ctx, ACTION_PROGRAM_RESTART, 0, 0);
    }

    /**
     * Have this process where the caller's window is, for the moment in which
     * the program is started: what is started stays for good on the cores this
     * process has then ({@link LinuxCores}). It has a phone's small ones at that
     * moment on a Samsung, whenever Android was the one to start the service,
     * with the home screen open or not. A window that depends on the service
     * brings it up; nothing depends on it for longer than it takes.
     */
    private static void lift(Context from) {
        Context app = from.getApplicationContext();
        ServiceConnection c = new ServiceConnection() {
            @Override
            public void onServiceConnected(ComponentName name, IBinder binder) {
            }

            @Override
            public void onServiceDisconnected(ComponentName name) {
            }
        };
        try {
            app.bindService(new Intent(app, LinuxService.class), c, Context.BIND_IMPORTANT);
        } catch (RuntimeException e) {
            DexLog.warn("linux", "the start is not helped along", e);
            return;
        }
        new Handler(Looper.getMainLooper()).postDelayed(() -> app.unbindService(c), LIFT_MS);
    }

    private static final long LIFT_MS = 5000;

    /**
     * The program again, if it was running when something ended this app in the
     * same boot: an update, say. Nothing at all otherwise. Synchronous, from
     * inside a broadcast.
     *
     * @return false when Android refused the start from where we are
     */
    static boolean programResume(Context ctx) {
        return !LinuxHeadless.wanted(ctx) || guestStarts(ctx);
    }

    /** Throw the container away and install a clean one. Not reversible. */
    static void reset(Context ctx) {
        send(ctx, ACTION_RESET, 0, 0);
    }

    /**
     * Try again, for an install that failed, as both screens send it: an
     * install, except after a Reinstall that could not clear the old
     * container, where it is the Reinstall again; an install there would build
     * on the old guest.
     */
    static void retry(Context ctx) {
        if ("reset-failed".equals(Linux.readStatus(ctx).msg)) {
            reset(ctx);
        } else {
            provision(ctx);
        }
    }

    /**
     * Throw the container away and leave the storage free. Not reversible.
     *
     * The removing marker goes down here, before the intent, so that anything
     * reading the container from now on sees an uninstall under way rather
     * than whatever it was before. It stays until the wipe is done, and a
     * start that could not be delivered is not lost: the next start of the
     * service, for anything, finishes it (see onStartCommand).
     */
    static void uninstall(Context ctx) {
        Linux.setRemoving(ctx, true);
        send(ctx, ACTION_UNINSTALL, 0, 0);
    }

    /** "Open in a browser"'s files: the switch, the code, the browsers let in, the certificate. */
    static LinuxBrowser browser(Context ctx) {
        return new LinuxBrowser(new File(ctx.getFilesDir(), "browser"));
    }

    /**
     * Let browsers on the phone's network in, and remember that it is on.
     *
     * @return false when Android refused to start the service from where the
     *         caller is; it is still on, and comes up at the next start
     */
    static boolean browserOn(Context ctx) {
        browser(ctx).setOn(true);
        // The desktop starts now too, if it can, while the page that turned
        // this on is in front: see ACTION_BROWSER_ON's handler for why.
        return start(ctx, new Intent(ctx, LinuxService.class).setAction(ACTION_BROWSER_ON)
                .putExtra(EXTRA_PRESTART, true));
    }

    /** Stop listening, and stay so. A browser watching now loses its picture. */
    static void browserOff(Context ctx) {
        LinuxBrowser b = browser(ctx);
        b.setOn(false);
        // A code works only while the switch is on and the card shows it.
        b.closePairing();
        send(ctx, ACTION_BROWSER_OFF, 0, 0);
    }

    /**
     * Every browser out, as the card's "Sign them out" says: the tokens and the
     * code here, and in {@code :linux} the one watching now, which a token
     * checked when it began would otherwise keep, and every connection that
     * has not yet become a stream.
     */
    static void browserSignOut(Context ctx) {
        browser(ctx).signOutAll();
        send(ctx, ACTION_BROWSER_SIGNOUT, 0, 0);
    }

    /**
     * Listening again after a boot or an update, if the switch was left on;
     * nothing at all otherwise. Synchronous, from inside a broadcast.
     *
     * @return false when Android refused the start from where we are
     */
    static boolean browserResume(Context ctx) {
        if (!browser(ctx).isOn() || Linux.isRemoving(ctx)) return true;
        return send(ctx, ACTION_BROWSER_ON, 0, 0);
    }

    /**
     * The install screen's Skip: {@code app} comes off the tick list — just as
     * if the chooser had been answered without it, which is also how it comes
     * back — and the setup runs again without it. A run in flight is stopped
     * first, and the next one repairs whatever dpkg was in the middle of and
     * clears what the app left behind (linux-setup.sh's repair_if_dirty and
     * drop_unwanted).
     */
    static boolean skipStep(Context ctx, String app) {
        // Skipping the desktop is only offered where it is being added to a
        // Linux that works without one (LinuxActivity.skippable).
        if ("desktop".equals(app)) {
            if (!Linux.leaveDesktopOut(ctx)) return false;
            DexLog.step("linux", "leaving the desktop out — asked on the install screen");
            send(ctx, ACTION_RERUN, 0, 0);
            return true;
        }
        java.util.LinkedHashSet<String> keep = new java.util.LinkedHashSet<>();
        for (String id : Linux.OPTIONAL_APPS) {
            if (!id.equals(app) && Linux.wantsApp(ctx, id)) keep.add(id);
        }
        if (!Linux.setApps(ctx, keep)) return false;
        DexLog.step("linux", "skipping " + app + " — asked on the install screen");
        send(ctx, ACTION_RERUN, 0, 0);
        return true;
    }

    /**
     * The install screen's Restart: stop the run, and have the next one start
     * {@code step} over from its beginning, without what it had half-fetched.
     */
    static void restartStep(Context ctx, String step) {
        Linux.requestStepRestart(ctx, step);
        DexLog.step("linux", "restarting the " + step + " step — asked on the install screen");
        send(ctx, ACTION_RERUN, 0, 0);
    }

    /**
     * Turn remote access on, and remember that it is on.
     *
     * @return false when Android refused to start the service from where the
     *         caller is. It is still on, and comes up at the next chance —
     *         boot, an update, the desktop or the Linux window opening.
     */
    static boolean remoteOn(Context ctx) {
        LinuxRemote.setEnabled(ctx, true);
        LinuxRemote.clearSshdGaveUp(ctx);
        return send(ctx, ACTION_REMOTE_ON, 0, 0);
    }

    /** Turn remote access off: every session ends, and it stays off. */
    static void remoteOff(Context ctx) {
        LinuxRemote.setEnabled(ctx, false);
        send(ctx, ACTION_REMOTE_OFF, 0, 0);
    }

    /**
     * Bring remote access back if the user left it on, and do nothing at all
     * otherwise. Safe to call from anywhere and as often as you like — boot,
     * an app update, the desktop starting, the Linux window opening — which is
     * why nothing calls ACTION_REMOTE_ON for this.
     *
     * @return false when Android refused to start the service from where we
     *         are (background start restrictions); the caller may then ask
     *         the user to tap something, which is always allowed to.
     */
    static boolean remoteResume(Context ctx) {
        if (!LinuxRemote.tunnelOn(ctx) || !LinuxRemote.available(ctx)) return true;
        return send(ctx, ACTION_REMOTE_RESUME, 0, 0);
    }

    /**
     * Remote desktop was switched on or off: the tunnel it reaches computers
     * through comes up with it, and goes with it unless Linux's remote access
     * still wants it.
     */
    static void phoneRemoteChanged(Context ctx) {
        if (!LinuxRemote.available(ctx)) return;
        send(ctx, LinuxRemote.tunnelOn(ctx) ? ACTION_REMOTE_RESUME : ACTION_REMOTE_OFF, 0, 0);
    }

    /**
     * Open "Add a computer" for {@code code}; turns remote access on if it was
     * off. Not with Remote desktop on: the tunnel is up for it already, and a
     * computer added for the phone's screen must not open Linux's SSH too.
     */
    static void remotePair(Context ctx, String code) {
        if (!PhoneRemote.isEnabled(ctx)) LinuxRemote.setEnabled(ctx, true);
        Intent i = new Intent(ctx, LinuxService.class).setAction(ACTION_REMOTE_PAIR)
                .putExtra(EXTRA_CODE, code);
        start(ctx, i);
    }

    static void remotePairCancel(Context ctx) {
        send(ctx, ACTION_REMOTE_PAIR_CANCEL, 0, 0);
    }

    /**
     * Have the service up, listening for a computer on the cable
     * ({@link LinuxStream}). It stays for as long as a session is open, and
     * idles out shortly after one never comes.
     *
     * @return false when Android refused to start it from where we are
     */
    static boolean wakeForStream(Context ctx) {
        return send(ctx, ACTION_STREAM, 0, 0);
    }

    /**
     * Run {@code command} on the window display, starting the window session
     * at w×h and {@code dpi} first if it is not up. See {@link LinuxWindows}.
     */
    static boolean winRun(Context ctx, String command, int w, int h, int dpi) {
        Intent i = new Intent(ctx, LinuxService.class).setAction(ACTION_WIN_RUN)
                .putExtra(EXTRA_CMD, command).putExtra(EXTRA_W, w).putExtra(EXTRA_H, h)
                .putExtra(EXTRA_DPI, dpi);
        return start(ctx, i);
    }

    static void winStop(Context ctx) {
        send(ctx, ACTION_WIN_STOP, 0, 0);
    }

    private static boolean send(Context ctx, String action, int w, int h) {
        Intent i = new Intent(ctx, LinuxService.class).setAction(action);
        if (w > 0) i.putExtra(EXTRA_W, w).putExtra(EXTRA_H, h);
        return start(ctx, i);
    }

    private static boolean start(Context ctx, Intent i) {
        try {
            // null is a refusal too, and the quiet kind: ActiveServices drops
            // a start of an app the user restricted in the background
            // without an exception ("Background start not allowed"), and an
            // answer of "started" would leave its caller waiting for a
            // service that never comes, with nothing offered instead.
            if (ctx.startForegroundService(i) == null) {
                DexLog.warn("linux", "Android dropped the start of the service for " + i.getAction());
                return false;
            }
            return true;
        } catch (Exception e) {
            // Background-start restrictions can refuse this outright. Losing a
            // Linux command is a bad outcome; taking the desktop shell down
            // with an uncaught exception is a far worse one.
            DexLog.warn("linux", "could not start the service for " + i.getAction(), e);
            return false;
        }
    }

    // A lifetime connection from LinuxActivity. Commands still arrive as intents.
    private final IBinder desktopBinder = new android.os.Binder();

    @Override
    public IBinder onBind(Intent intent) {
        return desktopBinder;
    }

    /**
     * Enter the foreground the instant this service exists, not merely on the
     * first onStartCommand. The platform's five-second deadline runs from the
     * caller's startForegroundService(), and onStartCommand is queued behind
     * whatever else the main thread is doing — during the desktop's own launch
     * that was enough to miss it and take the whole shell down with a
     * ForegroundServiceDidNotStartInTimeException.
     */
    @Override
    public void onCreate() {
        super.onCreate();
        if (Linux.hasHomeScreen(this)) {
            headless = LinuxHeadless.of(this);
            headless.setService(this::guestChanged);
        }
        remote = RemoteHost.of(this);
        remote.setListener(new RemoteHost.Listener() {
            @Override
            public void remoteChanged() {
                mainHandler.post(() -> {
                    refreshForeground();
                    // The host stops itself when it finds remote access switched
                    // off behind its back; with it gone this service may have
                    // nothing left to be foreground for.
                    if (!remote.running() && !LinuxRemote.tunnelOn(LinuxService.this)) {
                        syncSlowdown();
                        idleStopQueued();
                    }
                });
            }

            @Override
            public void startDesktop(int w, int h) {
                try {
                    io.execute(() -> startRuntimeForComputer(w, h));
                } catch (java.util.concurrent.RejectedExecutionException destroyed) {
                    // onDestroy has run; the daemon's wait runs out and the
                    // computer is told the desktop did not start.
                }
            }
        });
        // The desktop as video for a computer on the cable. Up for as long as
        // this service is, whatever remote access is doing: the cable needs
        // no tunnel, and adb has already said who is on the other end.
        LinuxStream.start(this, new LinuxStream.Host() {
            @Override
            public String desktopState() {
                return remote.desktopForCable();
            }

            @Override
            public void startDesktop(int w, int h) {
                remote.startDesktopForCable(w, h);
            }

            @Override
            public String vncPassword() {
                return Linux.readStatus(LinuxService.this).pass;
            }

            @Override
            public String stoppedWhy(long waitMs) {
                return LinuxService.this.stoppedWhy(waitMs);
            }

            @Override
            public boolean startsItself() {
                return startsAnew || PhoneLinkHook.comesUp(LinuxService.this);
            }

            @Override
            public boolean startsAnew() {
                return startsAnew;
            }

            @Override
            public void streaming(boolean on) {
                streamAwake(on);
                // The notification says when a browser has the picture ("Linux
                // is open in a browser"), and this is the moment it does: the
                // server's own word comes before LinuxStream has the stream,
                // too soon for that line, which stayed "Open … in a browser"
                // all through a session on the S25.
                mainHandler.post(LinuxService.this::refreshForeground);
                // A session that ended may have been the last reason to be up.
                if (!on) idleStopQueued();
            }

            @Override
            public String phoneId() {
                LinuxRemote.Identity id = LinuxRemote.available(LinuxService.this)
                        ? LinuxRemote.identity(LinuxService.this) : null;
                return id != null ? id.id : "";
            }

            @Override
            public String phoneName() {
                return LinuxRemote.phoneName(LinuxService.this);
            }
        });
        goForeground(getString(R.string.ln_installing));
        dropStaleRuntime();
    }

    /**
     * Forget a runtime that an earlier {@code :linux} process started.
     *
     * A runtime dies with the process that spawned it ({@link #runtimeAlive}),
     * but its rt.pid stays on disk when that death was a kill: nothing gets to
     * run the clean-up. Read by anyone after this process came up, that file
     * says a desktop is running that is not.
     *
     * There is only ever one {@code :linux} process, so a service starting in
     * one with no runtime of its own up or on its way knows every rt.pid it
     * finds is a leftover. No pid is compared: the old rt.owner named the
     * spawning process by pid, and a new process given the same number kept
     * the leftover. The check and the drop run under RuntimeLock's guard, so
     * a spawn by an earlier instance of this service in the same process (its
     * io thread can outlive it) either counts as this process's runtime or
     * writes its rt.pid after the drop, never before it.
     */
    private void dropStaleRuntime() {
        final File dir = Linux.root(this);
        RuntimeLock.unlessHeldHere(() -> {
            boolean hadPid = new File(dir, "rt.pid").delete();
            // rt.owner was written by a build between rt.pid and the lock.
            new File(dir, "rt.owner").delete();
            if (hadPid) DexLog.step("linux", "rt.pid of a runtime this process never started dropped");
        });
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        startsInProgress.incrementAndGet();
        try {
            return handleStart(intent, flags, startId);
        } finally {
            startsInProgress.decrementAndGet();
        }
    }

    private int handleStart(Intent intent, int flags, int startId) {
        // Repeated on every start: the deadline is armed per startForegroundService
        // call, and a start that arrives after an idleStop dropped us out of the
        // foreground has its own five seconds to satisfy.
        lastStartId = startId;
        String action = intent != null ? intent.getAction() : null;
        // What it said last, not "Installing…" every time: a start that is
        // about nothing the text describes (remote access going off with the
        // desktop up, say) must not leave it claiming an install. A desktop
        // started with the phone says "Linux" from its first moment.
        goForeground(foregroundText != null ? foregroundText
                : getString(ACTION_BOOT_START.equals(action) ? R.string.ln_label : R.string.ln_installing));
        // A null intent is Android restarting us after killing the process —
        // which only happens because the return below said START_STICKY, which
        // it only says while remote access is on, or another of the things
        // stickiness() names. So: bring that back.
        if (intent == null) action = ACTION_REMOTE_RESUME;
        // An uninstall that was asked for and is not done: the process died in
        // the middle of the wipe, or the start that asked for it never landed.
        // It is finished before anything else this start wants, because the
        // user asked for the storage back and the marker holds every install
        // off until it is (Linux.needsProvision).
        if (!ACTION_UNINSTALL.equals(action) && Linux.isRemoving(this) && !removalQueued.get()) {
            DexLog.step("linux", "an uninstall was left unfinished; finishing it");
            queueWipe(true);
        }
        // An install that the last process took with it. Not for the four that
        // see to one themselves.
        if (untouched && !ACTION_PROVISION.equals(action) && !ACTION_RERUN.equals(action)
                && !ACTION_RESET.equals(action) && !ACTION_UNINSTALL.equals(action)) {
            resumeCutOff();
        }
        untouched = false;
        // Not only on the null intent, though: Android re-creates a sticky
        // service with whatever start was pending when it died, and only
        // falls back to null when there was none — closing the Linux window
        // can be that start. So every start that is not the one switching
        // remote access off brings it up when it is on. start() is a no-op
        // while it is running.
        boolean remoteWanted = LinuxRemote.tunnelOn(this) && LinuxRemote.available(this);
        // Ahead of remote.start(), so the sshd it starts is born on the big
        // cores too. Every switch of remote access comes through here.
        syncSlowdown();
        if (remoteWanted && !ACTION_REMOTE_OFF.equals(action) && !ACTION_UNINSTALL.equals(action)
                && !Linux.isRemoving(this)) {
            remote.start();
            // RemoteResumeReceiver's "paused — tap to resume", if one is up:
            // whatever brought remote access back, it is not paused now.
            try {
                getSystemService(NotificationManager.class).cancel(0x1E);
            } catch (Exception ignored) {
            }
        }
        // And what else kept this process sticky, after Android took it.
        if (intent == null) PhoneLinkHook.resume(this, "sticky", null);
        // The program the user keeps running, the same way: up after every
        // start while it is wanted, whatever ended it. Nothing when it runs,
        // and left to guestStart when this start is about the program itself:
        // a Restart would find it just started, and start it twice.
        if (headless != null && !ACTION_SHUTDOWN.equals(action) && !ACTION_RESET.equals(action)
                && !ACTION_UNINSTALL.equals(action) && !ACTION_PROGRAM_START.equals(action)
                && !ACTION_PROGRAM_STOP.equals(action) && !ACTION_PROGRAM_RESTART.equals(action)
                && !Linux.isRemoving(this)) {
            headless.resumeProgram();
        }
        // "Open in a browser", the same way: listening after every start while
        // the switch is on (a sticky restart, a boot, the window opening), and
        // not while Linux is being removed. Only the notification's Turn off
        // clears the switch here; Settings cleared it before it sent the Off.
        if (ACTION_BROWSER_OFF.equals(action) && intent.getBooleanExtra(EXTRA_FROM_NOTIFICATION, false)) {
            browser(this).setOn(false);
        }
        // The door also lets a browser see the phone's own screen (Remote
        // desktop): up for either switch. With only Remote desktop on, it
        // offers nothing of Linux's (LinuxBrowserServer.Host#linuxOn), and
        // Linux being removed leaves it up for the phone's screen alone.
        boolean linuxDoor = linuxDoorWanted() && !ACTION_UNINSTALL.equals(action);
        boolean browserWanted = linuxDoor || PhoneRemote.isEnabled(this);
        if (browserWanted) {
            startBrowserServer();
            // Linux's switch went off (or Linux is going) with the door kept
            // up for Remote desktop: Linux's picture and files end as they do
            // when the door stops.
            if (!linuxDoor) linuxDoorClosed();
        } else {
            stopBrowserServer();
        }
        // And from anywhere: Remote desktop's Cloudflare tunnel to the same
        // door, while its switch is on (PhoneTunnel).
        PhoneTunnel.of(this).want(browserWanted && PhoneRemote.isEnabled(this) && PhoneTunnel.switchedOn(this)
                && PhoneTunnel.available(this), LinuxBrowser.PORT);
        // And Remote desktop's stream, listening in the app's own process
        // whenever the switch is on, so that a computer let in finds it even
        // with neither control nor screen sharing there to hold it: after
        // the app was stopped, as a Xiaomi phone's Clear all does.
        if (PhoneRemote.isEnabled(this)) PhoneListenService.ensure(this);
        // "Email me when an address changes" (EmailNotice): every switch comes
        // through here, and every start of this process. Off this thread, and
        // never at Linux's expense.
        EmailNotice.fromService(this, intent == null, browserWanted);
        if (ACTION_BROWSER_ON.equals(action) && browserWanted) {
            if (!provisioning.get()) goForeground(getString(R.string.ln_label));
            // Switched on just now, in Settings: the desktop starts at once,
            // at the size it last had and with its sound off, as a computer's
            // does. Then, rather than when a browser first asks: the browser
            // finds it ready, and on Samsung's phones it is born on the big
            // cores. One UI moves an app with no window on screen to the small
            // ones about 12 s after its last one went, and a desktop started
            // there stays there (see coreGroupForLinux); a browser's first
            // connection comes minutes after the page that has the address.
            // Not after a boot or an update (no extra): "Start Linux with the
            // phone" decides that.
            if (intent.getBooleanExtra(EXTRA_PRESTART, false)) {
                io.execute(() -> {
                    Linux.Status st = Linux.readStatus(this);
                    if (!"ready".equals(st.phase) || st.running || Linux.needsProvision(this)
                            || Linux.builtWithoutDesktop(this)) {
                        return;
                    }
                    int[] size = lastGeometry();
                    DexLog.step("browser", "starting the desktop for a browser, at " + size[0] + "x" + size[1]);
                    startRuntimeForComputer(size[0], size[1]);
                });
            }
            return stickiness();
        }
        if (ACTION_BROWSER_SIGNOUT.equals(action)) {
            // The tokens are gone already (browserSignOut); what they let in goes now.
            endBrowserSafely("unauthorized");
            LinuxBrowserServer s;
            synchronized (browserLock) {
                s = browserServer;
            }
            if (s != null) s.dropOpen();
            if (!browserWanted) idleStopQueued();
            return stickiness();
        }
        if (ACTION_BROWSER_ON.equals(action) || ACTION_BROWSER_OFF.equals(action)) {
            if (!browserWanted) idleStopQueued();
            return stickiness();
        }
        if (ACTION_REMOTE_ON.equals(action) || ACTION_REMOTE_RESUME.equals(action)) {
            // A program to keep running is back by now as well (resumeProgram,
            // above), and nothing is being installed for it either.
            if (remoteWanted || LinuxHeadless.wanted(this) && !provisioning.get()) {
                goForeground(getString(R.string.ln_label));
            } else {
                idleStopQueued();
            }
            return stickiness();
        } else if (ACTION_REMOTE_OFF.equals(action)) {
            // Only the notification's Turn off clears the marker here: it has
            // no code of ours in front of it to do that. Every other caller
            // went through remoteOff, which already did — and clearing it
            // again would undo an On that was tapped while this Off queued.
            if (intent.getBooleanExtra(EXTRA_FROM_NOTIFICATION, false)) {
                LinuxRemote.setEnabled(this, false);
            }
            // Again, now that the notification's Off has landed — unless an On
            // overtook it.
            syncSlowdown();
            if (LinuxRemote.tunnelOn(this)) {
                // Remote desktop still needs the tunnel: only Linux's part
                // goes (sshd, the desktop), at the host's next tick.
                remote.start();
                return stickiness();
            }
            remote.stop();
            // stop() is asynchronous; idle once it has had its moment.
            mainHandler.postDelayed(this::idleStopQueued, 5000);
            return stickiness();
        } else if (ACTION_REMOTE_PAIR.equals(action)) {
            String code = intent.getStringExtra(EXTRA_CODE);
            if (code != null && LinuxRemote.available(this)) {
                remote.start();
                remote.pair(code);
                goForeground(getString(R.string.ln_label));
            }
            return stickiness();
        } else if (ACTION_REMOTE_PAIR_CANCEL.equals(action)) {
            remote.cancelPair();
            if (!remoteWanted) idleStopQueued();
            return stickiness();
        } else if (ACTION_STREAM.equals(action)) {
            // Nothing to do but be here: LinuxStream listens for as long as
            // the service lives. A computer that never connects leaves it to
            // idle out like any other start with nothing to keep it.
            // "Linux" rather than the placeholder every start begins with,
            // unless an install is what is really going on.
            if (!provisioning.get()) goForeground(getString(R.string.ln_label));
            mainHandler.postDelayed(this::idleStopQueued, 30_000);
            return stickiness();
        }
        if (headless != null && guestStart(action)) return stickiness();
        if (ACTION_WIN_RUN.equals(action)) {
            final String cmd = intent.getStringExtra(EXTRA_CMD);
            final int w = intent.getIntExtra(EXTRA_W, 1920);
            final int h = intent.getIntExtra(EXTRA_H, 1080);
            final int dpi = intent.getIntExtra(EXTRA_DPI, 96);
            io.execute(() -> winRun(cmd, w, h, dpi));
            return stickiness();
        } else if (ACTION_WIN_STOP.equals(action)) {
            io.execute(() -> {
                stopWin();
                idleStop();
            });
            return stickiness();
        }
        if (ACTION_SHUTDOWN.equals(action)) {
            if (headless != null) {
                // At once, and not on io: an install may hold that for minutes
                // ("Add a desktop" beside a terminal), and by then this would
                // end what the user has opened since. It waits for the guest to
                // go, so it has a thread of its own.
                LinuxHeadless.setWanted(this, false);
                new Thread(headless::shutDown, "linux-shut-down").start();
            }
            io.execute(() -> {
                boolean desktop = runtimeUp;
                stopRuntime();
                if (desktop) Linux.scanShared(this); // as STOP does, below; see guestChanged for the rest
                idleStop();
            });
        } else if (ACTION_START.equals(action)) {
            final int w = intent.getIntExtra(EXTRA_W, 1280);
            final int h = intent.getIntExtra(EXTRA_H, 800);
            io.execute(() -> startRuntime(w, h, true));
        } else if (ACTION_BOOT_START.equals(action)) {
            // "Linux", not the "Installing…" every first start begins with:
            // nothing is being installed. The window that opens later sends
            // its own START, which finds this desktop up, brings the sound on
            // and has the guest take the window's size (the viewer asks).
            if (!provisioning.get()) goForeground(getString(R.string.ln_label));
            io.execute(() -> {
                // This start may have been for the program alone (LinuxBoot.whyNot).
                String why = LinuxBoot.noDesktop(this);
                if (why == null) {
                    int[] size = lastGeometry();
                    DexLog.step("linux", "starting the desktop with the phone at "
                            + size[0] + "x" + size[1]);
                    startRuntime(size[0], size[1], false);
                } else {
                    DexLog.step("linux", "no desktop with the phone: " + why);
                }
                // Nothing started (not ready after all, or the spawn failed):
                // nothing else would take the service down.
                idleStop();
            });
        } else if (ACTION_STOP.equals(action) || ACTION_WINDOW_GONE.equals(action)) {
            final boolean goesOn = ACTION_WINDOW_GONE.equals(action);
            io.execute(() -> {
                if (goesOn && runtimeUp && runtimeAlive()) {
                    LinuxAudio.stop(LinuxAudio.DESKTOP);
                    DexLog.step("linux", "the window is gone, and the desktop goes on without it");
                    return;
                }
                stopRuntime();
                // Hand the session's output to MediaStore before this process
                // goes away. Android's Files index and the whole USB/MTP object
                // list come from that database, not from the filesystem, so
                // anything the guest wrote is invisible over a cable until it is
                // scanned. Linux.scanShared blocks precisely because an async
                // scan started here would be cut off: :linux has no other
                // component and is reaped the moment stopSelf lands.
                Linux.scanShared(this);
                // idleStop, not stopSelf: closing the desktop window ends the
                // DESKTOP. Remote access, if it is on, is the reason this
                // service is still wanted, and someone may be logged in over
                // SSH right now.
                idleStop();
            });
        } else if (ACTION_RESET.equals(action)) {
            queueWipe(false);
        } else if (ACTION_UNINSTALL.equals(action)) {
            queueWipe(true);
        } else if (ACTION_RERUN.equals(action)) {
            // NOT on io: io is the thread blocked in runSetup on the very run
            // this replaces. The flag goes up before the kill, so provision()
            // reads it as that run ends and goes straight into the next one.
            if (provisioning.get()) {
                rerun.set(true);
                final File dir = Linux.root(this);
                new Thread(() -> stopSetup(dir), "linux-setup-stop").start();
            } else {
                io.execute(this::provision);
            }
        } else { // PROVISION (default)
            io.execute(this::provision);
        }
        return stickiness();
    }

    /**
     * Queue a wipe: a reset, which installs a fresh container after it, or an
     * uninstall, which leaves the storage free. An install in flight is
     * stopped first rather than waited out (see {@link #wipesQueued}); the
     * next run, if there is one, repairs whatever dpkg was in the middle of,
     * and here there is nothing left for it to repair.
     */
    private void queueWipe(boolean remove) {
        // One removal on its way is enough: the window's own STOP can land
        // around the uninstall, and every start finishes a removal it finds.
        if (remove && !removalQueued.compareAndSet(false, true)) return;
        wipesQueued.incrementAndGet();
        if (remove) goForeground(getString(R.string.hm_removing_title));
        if (provisioning.get()) {
            DexLog.step("linux", "stopping the install in flight for "
                    + (remove ? "an uninstall" : "a reinstall"));
            final File dir = Linux.root(this);
            // Off io, which is the thread blocked in runSetup on that very run.
            new Thread(() -> stopSetup(dir), "linux-setup-stop").start();
        }
        io.execute(() -> {
            boolean build = false;
            try {
                if (remove) uninstall(); else build = reset();
            } finally {
                if (remove) removalQueued.set(false);
                wipesQueued.decrementAndGet();
            }
            if (build) {
                provision();
            } else {
                idleStop(); // nothing left to be foreground for
            }
        });
    }

    /** An uninstall is queued and not yet done; see {@link #queueWipe}. */
    private final AtomicBoolean removalQueued = new AtomicBoolean(false);

    /**
     * An install was on its way when this app's processes last went: Android took
     * them for memory. A window that shows it asks for it again, but only while
     * no {@code :linux} process is alive (InstallWatch), and one is now, for the
     * program, a terminal or remote access. So whatever start brought it up goes
     * on with the install as well.
     *
     * <p>As often in a row as a run that was killed by itself (SetupEnd), and
     * after that it has failed, with Retry: one the phone has no memory for
     * takes the program down with it every time. One that got further since is
     * not such a one, and is counted anew. Never while Linux is being
     * uninstalled, which this start finishes first.
     */
    private void resumeCutOff() {
        if (provisioning.get() || Linux.isRemoving(this) || !Linux.installInterrupted(this)) return;
        int times = 1;
        int far = Linux.readStatus(this).pct;
        try {
            String[] last = Linux.readFile(cutOffs()).trim().split(" ");
            int before = Integer.parseInt(last[1]);
            if (far <= before) {
                times += Integer.parseInt(last[0]);
                far = before;
            }
        } catch (RuntimeException theFirst) {
        }
        if (times > SetupEnd.AGAIN_MAX) {
            DexLog.step("linux", "the install was cut off " + times + " times at " + far + "%; showing Retry");
            cutOffs().delete();
            writeError("provision-failed");
            PhoneLinkHook.setupEnded(this);
            return;
        }
        DexLog.step("linux", "the install was cut off; going on with it");
        writeFile(cutOffs(), times + " " + far + "\n");
        io.execute(this::provision);
    }

    /**
     * How many runs in a row were taken with their process, and the percent
     * none of them got past. Beside state.env, which says where the last one was.
     */
    private File cutOffs() {
        return new File(Linux.root(this), ".cut-off");
    }

    /**
     * Sticky only while remote access is on. A container the user is looking
     * at is theirs to restart; one they asked to keep reachable has to come
     * back by itself if Android reclaims the process, or "reachable from
     * anywhere" would quietly stop being true the first time memory ran low.
     * So does a program they asked to keep running, and "Open in a browser".
     */
    private int stickiness() {
        return LinuxRemote.tunnelOn(this) || browser(this).isOn() || LinuxHeadless.wanted(this)
                || PhoneLinkHook.sticky(this) ? START_STICKY : START_NOT_STICKY;
    }

    // ── a Linux without a desktop ──

    /**
     * The starts that are about {@link LinuxHeadless}, and the desktop's two
     * where there is no desktop to start.
     *
     * @return false for every other action, and where the desktop is to start as well
     */
    private boolean guestStart(String action) {
        boolean bare = Linux.builtWithoutDesktop(this);
        if (ACTION_BOOT_START.equals(action)) {
            if (LinuxHeadless.hasProgram(this)) headless.startProgram();
            if (!bare) {
                syncSlowdown();
                return false; // the desktop that was added to it, or that it always had
            }
        } else if (ACTION_PROGRAM_START.equals(action)) {
            headless.startProgram();
        } else if (ACTION_PROGRAM_STOP.equals(action)) {
            headless.stopProgram();
        } else if (ACTION_PROGRAM_RESTART.equals(action)) {
            headless.restartProgram();
        } else if (ACTION_GUEST.equals(action)) {
            headless.awakeChanged();
        } else if (!(bare && ACTION_START.equals(action))) {
            return false;
        }
        syncSlowdown();
        if (!provisioning.get()) goForeground(getString(R.string.ln_label));
        if (!headless.on()) idleStopQueued(); // nothing came of it
        return true;
    }

    /** Something of the guest ran since the shared folder was last scanned. Main thread. */
    private boolean guestRan;

    /** Something of the guest started or ended. Main thread. */
    private void guestChanged() {
        if (destroyed) return;
        syncSlowdown();
        refreshForeground();
        if (headless.on()) {
            guestRan = true;
            return;
        }
        if (guestRan) {
            // Its last process is gone: what it left in the shared folder can be
            // seen over a cable from now on, as after a desktop (ACTION_STOP).
            guestRan = false;
            io.execute(() -> Linux.scanShared(this));
        }
        idleStopQueued();
    }

    /** Samsung's slowdown of apps in the background: off while a computer may reach Linux, or a program is kept running. */
    private void syncSlowdown() {
        SamsungSlowdown.sync(this, LinuxRemote.tunnelOn(this) && LinuxRemote.available(this)
                || LinuxHeadless.wanted(this) || PhoneLinkHook.unattended(this));
    }

    /** What of the guest runs, for the notification; null when nothing does. */
    private String guestLine() {
        if (headless == null || provisioning.get() || !headless.on()) return null;
        switch (LinuxHeadless.now(this).program) {
            case LinuxKeeper.RUNNING: return getString(R.string.te_note_program);
            case LinuxKeeper.WAITING: return getString(R.string.te_note_retry);
            default: return getString(R.string.hm_running_title);
        }
    }

    /**
     * An install begins or ends in a guest whose terminals or program go on
     * through it ("Add a desktop"), so the notification is up already and
     * speaks of those: have it say what is new, and then go back. The same when
     * a desktop ends beside them, for where a tap leads ({@link #openWindow}).
     */
    private void renote() {
        if (headless == null || !headless.on()) return;
        mainHandler.post(() -> {
            if (!destroyed) goForeground(getString(provisioning.get() ? R.string.ln_installing : R.string.ln_label));
        });
    }

    private PendingIntent shutDownIntent() {
        return PendingIntent.getForegroundService(this, 9,
                new Intent(this, LinuxService.class).setAction(ACTION_SHUTDOWN),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }

    // ── "Open in a browser" ──

    private final Object browserLock = new Object();
    /** Listening, while the switch is on. Under {@link #browserLock}. */
    private LinuxBrowserServer browserServer;
    private boolean browserStarting;
    private volatile boolean destroyed;
    private final Map<String, byte[]> browserAssets = new java.util.concurrent.ConcurrentHashMap<>();

    /**
     * Linux's files for a browser's Files: the rootfs as it is on this
     * phone's storage, with proot's binds where linux-rt.sh puts them, read
     * and written by this process directly, so Linux need not be running. A
     * transfer keeps the CPU awake as a stream does (streamAwake): a phone in
     * a pocket with its screen off would otherwise doze half way through a
     * folder.
     */
    private final LinuxFiles browserFiles = new LinuxFiles(new LinuxFiles.Layout() {
        @Override
        public File rootfs() {
            if (Linux.isRemoving(LinuxService.this)) return null;
            File rootfs = new File(Linux.root(LinuxService.this), "rootfs");
            if (!new File(rootfs, "root").isDirectory()) return null;
            // Still being unpacked: half a tree, and the installer's to write.
            String phase = Linux.readStatus(LinuxService.this).phase;
            if ("pushing".equals(phase) || "extracting".equals(phase)) return null;
            return rootfs;
        }

        @Override
        public String state() {
            if (Linux.isRemoving(LinuxService.this)) return "missing";
            if (Linux.isInstallPhase(Linux.readStatus(LinuxService.this).phase)) return "installing";
            return new File(new File(Linux.root(LinuxService.this), "rootfs"), "root").isDirectory() ? "ready" : "missing";
        }

        @Override
        public java.util.List<LinuxFiles.Mount> mounts() {
            // As linux-rt.sh binds them: /tmp, the app's storage at ~/storage,
            // and the shared folder in ~/Desktop where this build has it.
            java.util.List<LinuxFiles.Mount> m = new java.util.ArrayList<>();
            File tmp = new File(Linux.root(LinuxService.this), "tmp");
            if (tmp.isDirectory()) m.add(new LinuxFiles.Mount("/tmp", tmp, ""));
            File storage = getExternalFilesDir(null);
            if (storage != null && storage.canRead()) m.add(new LinuxFiles.Mount("/root/storage", storage, ""));
            if (Linux.sharedFolderOffered(LinuxService.this) && Linux.hasAllFiles()) {
                File shared = Linux.sharedDir();
                if (shared.isDirectory() && shared.canWrite()) {
                    m.add(new LinuxFiles.Mount("/root/Desktop/" + Linux.SHARED_NAME, shared, "shared"));
                }
            }
            return m;
        }
    }, new LinuxFilesThumbs(), on -> streamAwake(on));

    /**
     * The phone's own files, for Remote desktop's Files in a browser (the
     * door's /pfs/): its shared storage, read and written by this process
     * with "All files access", the way LinuxFiles reads Linux's. A build
     * without that permission (Google Play's), or Android 10 and older, where
     * the app has no way to it, has none to give ("unavailable": the page
     * shows no Files); one where it is not allowed yet says so ("noaccess"),
     * and Remote desktop's card in Settings has the way to allow it.
     */
    private final LinuxFiles phoneFiles = new LinuxFiles(new LinuxFiles.Layout() {
        @Override
        public File rootfs() {
            return "ready".equals(state()) ? android.os.Environment.getExternalStorageDirectory() : null;
        }

        @Override
        public String state() {
            if (!WebFiles.phoneFilesOffered(LinuxService.this)) return "unavailable";
            if (!WebFiles.phoneFilesAllowed(LinuxService.this)) return "noaccess";
            File storage = android.os.Environment.getExternalStorageDirectory();
            return storage != null && storage.isDirectory() && storage.canRead() ? "ready" : "noaccess";
        }

        @Override
        public java.util.List<LinuxFiles.Mount> mounts() {
            return java.util.Collections.emptyList();
        }
    }, new LinuxFilesThumbs(LinuxService.this), on -> streamAwake(on), LinuxFiles.Kind.PHONE);

    /** Remote desktop's stream on its socket, or null when nothing listens there. */
    private static android.net.LocalSocket connectPhone(Context c) {
        android.net.LocalSocket s = new android.net.LocalSocket();
        try {
            s.connect(new android.net.LocalSocketAddress(PhoneRemote.socketName(c)));
            return s;
        } catch (java.io.IOException e) {
            try {
                s.close();
            } catch (java.io.IOException ignored) {
            }
            return null;
        }
    }

    /** Whether this APK has Remote desktop (PhoneRemote.offered); the manifest does not change under a running process. */
    private volatile Boolean phoneOffered;

    private boolean phoneOffered() {
        Boolean known = phoneOffered;
        if (known == null) phoneOffered = known = PhoneRemote.offered(this);
        return known;
    }

    private final LinuxBrowserServer.Host browserHost = new LinuxBrowserServer.Host() {
        @Override
        public boolean stream(LinuxStreamSocket ws, String hello, java.io.Closeable sock, String who,
                              LinuxBrowserServer.Gate gate, Runnable ended) {
            try {
                return LinuxStream.serve(ws, new org.json.JSONObject(hello), sock, who, gate, ended);
            } catch (org.json.JSONException e) {
                return false;
            }
        }

        @Override
        public String phoneName() {
            return LinuxRemote.phoneName(LinuxService.this);
        }

        @Override
        public boolean linuxOn() {
            return linuxDoorWanted();
        }

        @Override
        public LinuxBrowserServer.PhoneLine phoneLine() throws java.io.IOException {
            Context c = LinuxService.this;
            if (!PhoneRemote.offered(c) || !PhoneRemote.isEnabled(c)) return null;
            android.net.LocalSocket line = connectPhone(c);
            if (line == null) {
                // Nothing listening (the app's process was stopped since this
                // service last asked): asked for once more, given two seconds.
                PhoneListenService.ensure(c);
                for (int i = 0; i < 20 && line == null; i++) {
                    android.os.SystemClock.sleep(100);
                    line = connectPhone(c);
                }
                if (line == null) throw new java.io.IOException("nothing listens on @" + PhoneRemote.socketName(c));
            }
            final android.net.LocalSocket s = line;
            return new LinuxBrowserServer.PhoneLine() {
                @Override
                public InputStream in() throws java.io.IOException {
                    return s.getInputStream();
                }

                @Override
                public java.io.OutputStream out() throws java.io.IOException {
                    return s.getOutputStream();
                }

                @Override
                public void close() throws java.io.IOException {
                    // Both ways shut first: a thread blocked reading wakes now.
                    try {
                        s.shutdownInput();
                    } catch (java.io.IOException ignored) {
                    }
                    try {
                        s.shutdownOutput();
                    } catch (java.io.IOException ignored) {
                    }
                    s.close();
                }
            };
        }

        @Override
        public byte[] asset(String name) {
            byte[] b = browserAssets.get(name);
            if (b != null) return b;
            try (InputStream in = getAssets().open(BROWSER_ASSETS + name)) {
                java.io.ByteArrayOutputStream out = new java.io.ByteArrayOutputStream();
                byte[] buf = new byte[16 * 1024];
                for (int n; (n = in.read(buf)) > 0; ) out.write(buf, 0, n);
                b = out.toByteArray();
                browserAssets.put(name, b);
                return b;
            } catch (java.io.IOException e) {
                return null;
            }
        }

        @Override
        public void changed() {
            mainHandler.post(LinuxService.this::refreshForeground);
        }

        @Override
        public LinuxFiles files() {
            return browserFiles;
        }

        @Override
        public LinuxFiles phoneFiles() {
            // As the phone's screen: only while Remote desktop is on, in the APK that has it.
            // Asked at every request, and by the door's reaper while a transfer runs.
            return phoneOffered() && PhoneRemote.isEnabled(LinuxService.this) ? phoneFiles : null;
        }
    };

    /**
     * Listen, on a thread of its own: the first start makes a key and a
     * certificate, which is no work for the main thread, and the io thread
     * may be an hour into an install.
     */
    private void startBrowserServer() {
        synchronized (browserLock) {
            if (browserServer != null || browserStarting || destroyed) return;
            browserStarting = true;
        }
        new Thread(() -> {
            LinuxBrowser store = browser(this);
            LinuxBrowserServer s = null;
            try {
                LinuxBrowserCert cert = LinuxBrowserCert.loadOrMake(store.dir(), LinuxBrowserServer.ips(),
                        System.currentTimeMillis());
                s = LinuxBrowserServer.start(store, cert, browserHost, new LinuxBrowserPeek(), LinuxBrowser.PORT);
            } catch (LinuxBrowserServer.PortTaken e) {
                // Said by the server ("failed port 7443"), for the card's own words.
                DexLog.warn("browser", "cannot listen for browsers: " + e.getMessage());
            } catch (Exception e) {
                DexLog.warn("browser", "cannot listen for browsers", e);
                store.setState("failed " + e.getMessage());
            }
            boolean keep;
            synchronized (browserLock) {
                browserStarting = false;
                // Both switches went off, or the service away, while this
                // started. Either switch keeps it: the door is Remote
                // desktop's too (for the phone's own screen), and with only
                // that one on it gives nothing of Linux's.
                keep = s != null && (store.isOn() || PhoneRemote.isEnabled(this)) && !destroyed;
                if (keep) browserServer = s;
            }
            if (s != null && !keep) s.stop();
            mainHandler.post(this::refreshForeground);
        }, "linux-browser-start").start();
    }

    /**
     * A browser's picture ends, told why. Never at Linux's expense: this runs
     * in :linux, beside the desktop, and an exception thrown out of
     * onStartCommand takes the process and every Linux app with it (seen on
     * the S25 when it wrote to the network from the main thread).
     */
    private static void endBrowserSafely(String why) {
        try {
            LinuxStream.endBrowser(why);
        } catch (RuntimeException e) {
            DexLog.warn("browser", "ending the browser's session (" + why + "): " + e);
        }
    }

    /** Linux is offered in a browser: its switch is on, and Linux is not being removed. */
    private boolean linuxDoorWanted() {
        return browser(this).isOn() && !Linux.isRemoving(this);
    }

    /**
     * Linux's part of the door ends while the door stays up for Remote
     * desktop: a browser's picture of Linux, told the switch went off, and
     * Linux's file transfers. What a browser asks of Linux after this is
     * refused (Host#linuxOn).
     */
    private void linuxDoorClosed() {
        LinuxBrowserServer s;
        synchronized (browserLock) {
            s = browserServer;
        }
        endBrowserSafely("off");
        if (s != null) s.dropLinux();
    }

    /** Stop listening, and end a browser's picture if one is watching: the switch is off. */
    private void stopBrowserServer() {
        LinuxBrowserServer s;
        synchronized (browserLock) {
            s = browserServer;
            browserServer = null;
        }
        if (s == null) {
            // It never listened (the port was another app's): switched on
            // again, the card starts from nothing, not from that failure.
            LinuxBrowser store = browser(this);
            if (store.state().startsWith("failed")) store.setState("off");
            return;
        }
        // Closed first: every connection not yet a stream goes, none of them
        // to finish a request now, and a browser being let in this moment is
        // turned away as it takes the desktop (its Gate sees the server
        // stopped). Then the browser watching, told the switch went off. The
        // other way round, one let in between the two would watch on.
        s.stop();
        endBrowserSafely("off");
        DexLog.step("browser", "stopped listening");
        // Not from onDestroy: a notification posted there outlives the service.
        if (!destroyed) refreshForeground();
    }

    /**
     * Where a browser opens Linux now, as a person types it ("" with no
     * network to offer), or null while nothing is listening.
     */
    private String browserUrl() {
        LinuxBrowserServer s;
        synchronized (browserLock) {
            s = browserServer;
        }
        if (s == null) return null;
        java.util.List<LinuxBrowser.Address> where = LinuxBrowser.addresses();
        return where.isEmpty() ? "" : where.get(0).typed(s.port());
    }

    @Override
    public void onDestroy() {
        super.onDestroy();
        destroyed = true;
        stopBrowserServer();
        // Its stdin is this process's: closed, the session ends, and proot takes
        // the apps with it.
        closeWinInput();
        LinuxStream.stop();
        io.shutdownNow();
        // The host is the process's, not this instance's: stopped (in order,
        // ahead of whatever start a next instance sends it) and told to stop
        // reporting to a service that is gone.
        remote.stop();
        remote.setListener(null);
        if (headless != null) headless.setService(null);
        // The pumps are daemon threads, so the process usually takes them with
        // it. This is for the case where the service goes and the process does not.
        LinuxAudio.stopAll();
        // Unbound, the apps process's service goes, and every app it runs.
        appsProcess.release();
        LinuxGpu.stopVirgl(this);
    }

    /**
     * Neither Linux session is running any more: the VirGL server, if one was
     * started for them (LinuxGpu.startVirgl), goes too, so it is not a child
     * process held for nothing. Any thread.
     */
    private void virglIfIdle() {
        Process rt = liveRuntime;
        Process win = liveWin;
        if ((rt == null || !rt.isAlive()) && (win == null || !win.isAlive())) LinuxGpu.stopVirgl(this);
    }

    // ── provisioning ──

    private void provision() {
        // A reset or an uninstall is queued behind this: it goes first, and a
        // reset's own provision follows it. Nothing to idle out either: that
        // work is still to come (idleStop says the same).
        if (wipesQueued.get() > 0) {
            DexLog.step("linux", "a wipe is queued; not provisioning ahead of it");
            return;
        }
        // Re-checked HERE and not only in the static provision(): that one
        // decides on its own thread and then sends an intent, so an uninstall
        // landing in between would be undone by a decision taken before it.
        // The window is small and the cost of losing it is a 1.5 GB download
        // the user just asked to be rid of.
        if (Linux.isUninstalled(this)) {
            DexLog.step("linux", "uninstalled — not provisioning");
            idleStop();
            return;
        }
        // The chooser has to be answered before anything is built. Checked
        // here as well as in the static provision(), for the same reason the
        // uninstall marker is: that one decides on its own thread and then
        // sends an intent, and RESET reaches this method without going through
        // it at all — a reinstall asked for before the first container exists
        // must land on the chooser, not on a download of everything.
        if (Linux.needsAppChoice(this)) {
            DexLog.step("linux", "waiting for the app choice before installing");
            idleStop();
            return;
        }
        // ONE test, and it is Linux.needsProvision's — the same one the caller
        // used to decide to send this intent. A second, hand-rolled copy of it
        // lived here and had drifted: it knew about the payload version and the
        // feature level but not about the VS Code stamp, so an unsettled VS
        // Code brought the intent all the way here and was then answered with
        // "already provisioned". Its documented retry-on-the-next-launch never
        // ran once. The app selection would have gone the same way.
        if (!Linux.needsProvision(this)) {
            DexLog.step("linux", "already provisioned (v" + Linux.PAYLOAD_VERSION
                    + " f" + Linux.FEATURE_LEVEL + ") — " + Linux.installedApps(this));
            idleStop();
            return;
        }
        if (!Linux.abiSupported(this)) {
            writeError("unsupported-abi");
            idleStop();
            return;
        }
        if (!provisioning.compareAndSet(false, true)) {
            DexLog.step("linux", "provisioning already in flight");
            return; // stay foreground; the in-flight run owns the lifecycle
        }
        renote();
        boolean small = Linux.builtSmall(this);
        try {
            if (PhoneLinkHook.setupWaits(this)) return;
            File dir = Linux.root(this);
            dir.mkdirs();
            // A run taking over from one that was stopped — Skip, Restart, or an
            // install picking itself back up — keeps the bar where it was:
            // "preparing" at 0 % would read as the whole install starting over,
            // when the stamps carry it straight back to the step it was on.
            Linux.Status before = Linux.readStatus(this);
            if (Linux.isInstallPhase(before.phase) && before.pct > 0) {
                writeState(before.phase, before.pct, "resuming");
            } else {
                writeState("pushing", 0, "preparing");
            }
            copyAsset("linux/linux-setup.sh", Linux.setupScript(this));
            copyAsset("linux/linux-rt.sh", Linux.rtScript(this));
            LinuxDistro distro = LinuxDistro.selected(this);
            if (distro == LinuxDistro.ALPINE || distro == LinuxDistro.VOID) {
                String script = "linux-" + distro.id + ".sh";
                copyAsset("linux/" + script, new File(dir, script));
            }
            // The image is only for unpacking. A Linux without a desktop does
            // not keep it, and must not fetch it again to add an app.
            if (Linux.needsExtraction(dir) && !ensureRootfs()) {
                // Stopped for a wipe is not a failed download: the container
                // this would describe is about to be deleted. Nor is one cut
                // off because this service is going (onDestroy interrupts io):
                // its phase stays on the way, as a killed process leaves it,
                // and RemoteResumeReceiver picks it up again.
                if (wipesQueued.get() == 0 && !Thread.currentThread().isInterrupted()) {
                    writeError("download-failed");
                }
                return;
            }
            if (wipesQueued.get() > 0) return;
            if (distro == LinuxDistro.VOID && Linux.needsExtraction(dir)) {
                writeState("extracting", 15, "extract-rootfs");
                if (!unpackXz(dir)) return;
            }
            int rc = runSetup(); // blocks here until the script exits
            // Ended on its own, neither stopped for Skip or Restart (rerun goes
            // up before that kill) nor for a wipe: had it a verdict? SetupEnd.
            if (wipesQueued.get() == 0 && !rerun.get()) {
                Linux.Status after = Linux.readStatus(this);
                switch (setupEnd.after(Linux.isInstallPhase(after.phase))) {
                    case AGAIN:
                        DexLog.step("linux", "setup ended (" + rc + ") at " + after.phase + " "
                                + after.pct + "% with no verdict: killed from outside; picking it back up");
                        stopLeftovers(dir);
                        rerun.set(true);
                        break;
                    case FAILED:
                        DexLog.step("linux", "setup ended (" + rc + ") at " + after.phase + " "
                                + after.pct + "% with no verdict, " + (SetupEnd.AGAIN_MAX + 1)
                                + " runs in a row; showing Retry");
                        stopLeftovers(dir);
                        writeError("provision-failed");
                        break;
                    default:
                        break;
                }
            }
        } catch (Exception e) {
            DexLog.step("linux", "provision error: " + e);
            if (wipesQueued.get() == 0) writeError("provision-failed");
        } finally {
            provisioning.set(false);
            renote();
            if (!Linux.isInstallPhase(Linux.readStatus(this).phase)) cutOffs().delete(); // its own end
            boolean again = rerun.getAndSet(false);
            if (wipesQueued.get() > 0) {
                // A wipe stopped this run, or arrived during it. It is next on
                // io, so nothing is queued and nothing is idled out here: a
                // rerun would build what the wipe is about to delete, and an
                // idleStop could take the service, and the wipe, with it.
                DexLog.step("linux", "install stopped for a wipe");
            } else if (again) {
                // Skip or Restart stopped the run above so a fresh one could take
                // over: straight into it, and not by way of idleStop, which could
                // stop the service in between the two.
                try {
                    io.execute(this::provision);
                } catch (java.util.concurrent.RejectedExecutionException destroyed) {
                    // onDestroy has run; the next start provisions instead.
                }
            } else {
                PhoneLinkHook.setupEnded(this);
                if (small && !Linux.builtSmall(this)) showAddedDesktop();
                idleStop();
            }
        }
    }

    /**
     * A small Linux has just been given its desktop, while the session in it goes on as
     * it was: one program, alone on the screen. A new session shows the desktop, with that
     * program on it. Where none runs, the next start does that anyway. The size and the
     * sound are as for a computer: a window that is open sees to both.
     */
    private void showAddedDesktop() {
        if (!runtimeUp || !runtimeAlive()) return;
        int[] size = lastGeometry();
        DexLog.step("linux", "the desktop is in: a new session, to show it");
        startsAnew = true;
        try {
            stopRuntime();
            startRuntime(size[0], size[1], false);
        } finally {
            startsAnew = false;
        }
    }

    /** Between two sessions of {@link #showAddedDesktop}: a computer's window waits, and does not say that Linux is closed. */
    private volatile boolean startsAnew;

    /**
     * Delete the container outright: the rootfs, every phase stamp, the state
     * file and the downloaded tarball. The caller follows this with a
     * provision when it says so, so the next thing the user sees is a fresh
     * install running.
     *
     * @return false when the old container is still where it was: an error
     *         says so, and no install may follow
     */
    private boolean reset() {
        DexLog.step("linux", "reset — wiping the container");
        TreeDelete.Result left = wipe(false);
        if (Linux.root(this).exists()) {
            // Not even moved aside (wipe() deletes nothing in place for a
            // reset): building on it would be building on the old guest.
            // It is whole, and Retry runs the reset again.
            DexLog.step("linux", "reset — the container could not be moved aside: " + left);
            writeError("reset-failed");
            return false;
        }
        Linux.root(this).mkdirs();
        writeState("pushing", 0, "resetting");
        // What an earlier container left is in the trash, apart from the new
        // one, and the next wipe tries it again. Nothing of it is built on.
        DexLog.step("linux", "reset — container removed" + (left.clean() ? "" : "; " + left));
        return true;
    }

    /**
     * The same wipe, and then nothing.
     *
     * Everything that separates this from {@link #reset} is what does NOT
     * happen after it: no mkdirs, no state file, no provision behind it. That
     * is the whole point — reset is for a container that is broken, uninstall
     * is for someone who wants the storage back, and finishing an uninstall by
     * downloading 1.5 GB again would answer the wrong one.
     *
     * With no state.env, readStatus reports phase "none", which the UI already
     * renders as "nothing here" — so the tile needs no new state of its own.
     * The marker is what stops provision-on-launch putting it all back.
     *
     * The shared folder is deliberately untouched. It sits at the top of
     * external storage precisely so it belongs to the user rather than to the
     * container; deleting someone's documents is not what "uninstall" means.
     */
    private void uninstall() {
        DexLog.step("linux", "uninstall — wiping the container");
        // This attempt's own verdict replaces the last one's: until it has
        // one, the screens say Removing, not "could not remove".
        Linux.clearRemoveFailure(this);
        cancelRemoveFailedNote();
        PhoneLinkHook.removing(this);
        // Remote access is SSH into this container, so it goes off with it —
        // otherwise a tunnel would keep the phone awake and online to answer
        // "Linux is not installed" for ever. The paired computers are KEPT
        // (files/linux-remote is outside the container): reinstalling and
        // switching remote access back on brings every one of them back.
        LinuxRemote.setEnabled(this, false);
        // Remote desktop (the phone's own screen) is not in the container:
        // its tunnel stays up, and from now on offers nothing of Linux's
        // (RemoteHost#evaluate stops sshd and says "off").
        boolean tunnel = LinuxRemote.tunnelOn(this) && LinuxRemote.available(this);
        syncSlowdown();
        if (!tunnel) remote.stop();
        // "Open in a browser" likewise: a page answering "not installed" to
        // the network for ever is no use to anyone. The browsers let in stay
        // (files/browser is outside the container), as computers do above.
        // The door itself stays for Remote desktop, Linux's part of it closed.
        browser(this).setOn(false);
        mainHandler.post(() -> {
            if (PhoneRemote.isEnabled(this)) {
                linuxDoorClosed();
            } else {
                stopBrowserServer();
            }
        });
        TreeDelete.Result left = wipe(true);
        // Uninstalled whether or not every file went: what is left is not a
        // container any more, and nothing is ever built on it (wipe()).
        Linux.setUninstalled(this, true);
        if (!left.clean()) {
            // NOT done, so not said to be: the removing marker stays down,
            // which keeps the screens on this removal (with what it left and
            // a Try again), holds provisioning off, and has the next start of
            // this service, for anything at all, try again.
            Linux.setRemoveFailure(this, left.bytesLeft, left.left, left.firstError);
            DexLog.step("linux", "uninstall — NOT finished: " + left);
            noteRemoveFailed(left.bytesLeft);
            return;
        }
        // Last, after the uninstall marker: between the two, a reader would
        // see neither and take the container for one waiting to be installed.
        // A small Linux is nobody's choice: who opens Linux after this is asked,
        // like anyone whose phone never had one.
        if ((Linux.hasHomeScreen(this) || Linux.small(this)) && !Linux.clearSelection(this)) {
            Linux.setRemoveFailure(this, 0, 1, "linux-apps");
            return;
        }
        Linux.setRemoving(this, false);
        DexLog.step("linux", "uninstall — container removed, nothing left, provisioning off");
        PhoneLinkHook.removed(this);
    }

    /** Folders a container is moved into to be deleted: linux-deleting, and linux-deleting-&lt;time&gt;. */
    private static final String TRASH = "linux-deleting";

    /**
     * Stop the runtime and delete the container tree, and everything an
     * earlier wipe could not.
     *
     * The runtime is stopped FIRST and the directory is moved out of the way
     * before it is walked: a live guest writing into a tree being deleted
     * underneath it leaves a half-rootfs behind, and a half-rootfs looks
     * provisioned to the setup script's stamps. It is moved to a name no
     * earlier wipe can have used, because a rename onto a folder that still
     * has something in it fails, and the old code then deleted the live tree
     * in place. Here nothing is ever deleted in place for a reset (it is left
     * whole, and reset() says so); for an uninstall, which builds nothing
     * after it, in place is what is left.
     *
     * @param leaveNothing an uninstall: delete in place when the move fails
     * @return what is left, in the container and in the trash; empty when nothing is
     */
    private TreeDelete.Result wipe(boolean leaveNothing) {
        // The terminals and the program, which run in proots of their own.
        if (headless != null) headless.shutDown();
        stopRuntime();
        // The window session's apps run in this same rootfs.
        stopWin();
        // sshd runs in a proot of its own over the same rootfs, and a wipe
        // under a live one is the half-deleted tree this method exists to
        // avoid. Held stopped for the whole wipe, not just stopped: deleting a
        // leftover tree first can take a while, and the live guest still reads
        // as ready until the rename, so sshd would be started again on it.
        // Remote access itself stays on through a reinstall; it reports
        // "installing" until the new guest has an sshd again.
        remote.holdSsh();
        try {
            File dir = Linux.root(this);
            File files = dir.getParentFile();
            TreeDelete.Result left = new TreeDelete.Result();
            if (dir.exists()) {
                long stamp = System.currentTimeMillis();
                File trash = new File(files, TRASH + "-" + stamp);
                while (trash.exists()) trash = new File(files, TRASH + "-" + (++stamp));
                if (!dir.renameTo(trash)) {
                    DexLog.step("linux", "wipe — the container could not be moved aside");
                    if (leaveNothing) {
                        left.add(deleteAll(dir));
                    } else {
                        left.add(TreeDelete.measure(dir));
                        left.note(dir, "could not be moved aside");
                    }
                }
            }
            File[] trash = files.listFiles((d, name) -> name.equals(TRASH) || name.startsWith(TRASH + "-"));
            if (trash != null) for (File t : trash) left.add(deleteAll(t));
            return left;
        } finally {
            remote.releaseSsh();
        }
    }

    /**
     * {@link TreeDelete}, and toybox's rm after it for whatever that left: rm
     * walks relative to each directory (openat), so it reaches paths longer
     * than the 4096 bytes an absolute path may have. It follows no links
     * either. What both leave is the answer.
     */
    private static TreeDelete.Result deleteAll(File t) {
        TreeDelete.Result left = TreeDelete.delete(t);
        if (left.clean() || !new File("/system/bin/rm").exists()) return left;
        try {
            new ProcessBuilder("/system/bin/rm", "-rf", t.getAbsolutePath())
                    .redirectErrorStream(true).start().waitFor();
        } catch (Exception e) {
            DexLog.step("linux", "rm -rf error: " + e);
        }
        TreeDelete.Result after = TreeDelete.measure(t);
        after.firstError = after.clean() ? null : left.firstError;
        return after;
    }

    private static final int NOTE_REMOVE_FAILED = 0x1F;

    /**
     * "Linux was not fully removed": the one word from an uninstall that did
     * not finish, wherever the user is. The desktop has no screen watching the
     * removal (its menu toasts that it began), and the home screen may be
     * closed. Tapping it, or its Try again, runs the removal again.
     */
    private void noteRemoveFailed(long bytes) {
        try {
            NotificationManager nm = getSystemService(NotificationManager.class);
            if (nm == null) return;
            if (nm.getNotificationChannel(CHANNEL) == null) {
                NotificationChannel ch = new NotificationChannel(
                        CHANNEL, getString(R.string.ln_label), NotificationManager.IMPORTANCE_LOW);
                ch.setShowBadge(false);
                nm.createNotificationChannel(ch);
            }
            PendingIntent again = PendingIntent.getForegroundService(this, 4,
                    new Intent(this, LinuxService.class).setAction(ACTION_UNINSTALL),
                    PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
            String text = getString(R.string.ln_remove_failed_sub,
                    android.text.format.Formatter.formatShortFileSize(this, bytes));
            Notification n = new Notification.Builder(this, CHANNEL)
                    .setSmallIcon(android.R.drawable.ic_menu_manage)
                    .setContentTitle(getString(R.string.ln_remove_failed_title))
                    .setContentText(text)
                    .setStyle(new Notification.BigTextStyle().bigText(text))
                    .setContentIntent(again)
                    .addAction(new Notification.Action.Builder(null,
                            getString(R.string.ln_remove_again), again).build())
                    .setAutoCancel(true)
                    .build();
            nm.notify(NOTE_REMOVE_FAILED, n);
        } catch (Exception e) {
            DexLog.warn("linux", "cannot post the removal failure", e);
        }
    }

    private void cancelRemoveFailedNote() {
        try {
            NotificationManager nm = getSystemService(NotificationManager.class);
            if (nm != null) nm.cancel(NOTE_REMOVE_FAILED);
        } catch (Exception ignored) {
        }
    }

    /**
     * Download + verify the rootfs tarball unless a good copy is already here.
     *
     * The network is read on a thread of the download's own, and io only
     * waits for it, a quarter second at a time, looking for a wipe in between.
     * A read blocks for as long as the network gives nothing, up to the 60 s
     * read timeout (plus the 30 s connect timeout before it), and a wipe is
     * queued on io behind this: when the read was on io, a reset or an
     * uninstall sent during a stalled download waited all of that out. Now it
     * waits a quarter second. The abandoned download is cut off (its
     * connection disconnected, its file closed) and touches nothing after
     * that: the .part file was opened here, before the thread started, so all
     * it can ever write is the file it was given.
     */
    private boolean ensureRootfs() {
        File out = Linux.rootfsTarball(this);
        LinuxDistro.Image image = LinuxDistro.selected(this).image(Linux.primaryAbi());
        if (image == null) return false;
        String want = image.sha256;
        if (out.exists() && want != null && want.equalsIgnoreCase(sha256(out))) {
            return true; // already have it, verified
        }
        String url = image.url;
        writeState("pushing", 0, "downloading-rootfs");
        File part = new File(out.getAbsolutePath() + ".part");
        Download d;
        try {
            d = new Download(url, new FileOutputStream(part).getChannel());
        } catch (Exception e) {
            DexLog.step("linux", "rootfs download error: " + e);
            return false;
        }
        Thread t = new Thread(d, "linux-rootfs-download");
        t.setDaemon(true);
        t.start();
        int lastPct = -1;
        try {
            while (!d.finished.await(250, java.util.concurrent.TimeUnit.MILLISECONDS)) {
                // A reset or an uninstall is waiting: this download is for a
                // container that is about to go. See wipesQueued.
                if (wipesQueued.get() > 0) {
                    d.abandon();
                    DexLog.step("linux", "rootfs download abandoned for a wipe at " + d.seen + " bytes");
                    return false;
                }
                long total = d.total;
                if (total > 0) {
                    int pct = (int) (d.seen * 25 / total); // download spans 0..25%
                    if (pct != lastPct) {
                        lastPct = pct;
                        writeState("pushing", pct, "downloading-rootfs");
                    }
                }
            }
        } catch (InterruptedException e) {
            // onDestroy's shutdownNow: nobody is left to wait for it.
            d.abandon();
            Thread.currentThread().interrupt();
            return false;
        }
        if (d.error != null) {
            DexLog.step("linux", "rootfs download error: " + d.error);
            part.delete();
            return false;
        }
        if (!want.equalsIgnoreCase(d.sha)) {
            DexLog.step("linux", "rootfs sha mismatch");
            part.delete();
            return false;
        }
        out.delete();
        return part.renameTo(out);
    }

    /** Only the verified archive reaches the decoder. Never hand a partial tar to setup. */
    private boolean unpackXz(File dir) throws java.io.IOException {
        File tar = new File(dir, "linux-rootfs.tar");
        boolean complete = false;
        try (InputStream file = new java.io.BufferedInputStream(
                     new java.io.FileInputStream(Linux.rootfsTarball(this)));
             // Void uses a 64 MiB dictionary. XZ also charges decoder overhead (KiB).
             InputStream in = new org.tukaani.xz.XZInputStream(file, 72 * 1024);
             FileOutputStream out = new FileOutputStream(tar)) {
            byte[] buf = new byte[65536];
            int n;
            while ((n = in.read(buf)) != -1) {
                if (wipesQueued.get() > 0 || Thread.currentThread().isInterrupted()) return false;
                out.write(buf, 0, n);
            }
            complete = true;
            return true;
        } catch (OutOfMemoryError oom) {
            throw new java.io.IOException("Not enough memory to unpack Void Linux", oom);
        } finally {
            if (!complete) tar.delete();
        }
    }

    /** One rootfs download, run on a thread of its own; see {@link #ensureRootfs}. */
    private static final class Download implements Runnable {
        private final String url;
        /**
         * A channel and not a stream, because abandon() closes it from another
         * thread: a channel's close waits for a write in progress to leave the
         * descriptor first, where a stream's can close it under one, and the
         * write lands in whatever file is opened on that number next.
         */
        private final java.nio.channels.FileChannel file;
        final java.util.concurrent.CountDownLatch finished = new java.util.concurrent.CountDownLatch(1);
        volatile long total = -1;
        volatile long seen;
        /** SHA-256 of what was read, when all of it was. */
        volatile String sha;
        volatile Exception error;
        private volatile boolean abandoned;
        private volatile HttpURLConnection conn;

        Download(String url, java.nio.channels.FileChannel file) {
            this.url = url;
            this.file = file;
        }

        @Override
        public void run() {
            HttpURLConnection c = null;
            try {
                c = (HttpURLConnection) new URL(url).openConnection();
                conn = c;
                // abandon() reads conn: one side or the other sees the other.
                if (abandoned) return;
                c.setInstanceFollowRedirects(true);
                c.setConnectTimeout(30000);
                c.setReadTimeout(60000);
                int code = c.getResponseCode();
                if (code / 100 != 2) throw new java.io.IOException("http " + code);
                total = c.getContentLengthLong();
                MessageDigest md = MessageDigest.getInstance("SHA-256");
                try (InputStream in = c.getInputStream()) {
                    byte[] buf = new byte[1 << 16];
                    int n;
                    while ((n = in.read(buf)) > 0) {
                        if (abandoned) return;
                        java.nio.ByteBuffer chunk = java.nio.ByteBuffer.wrap(buf, 0, n);
                        while (chunk.hasRemaining()) file.write(chunk);
                        md.update(buf, 0, n);
                        seen += n;
                    }
                }
                if (!abandoned) sha = hex(md.digest());
            } catch (Exception e) {
                if (!abandoned) error = e;
            } finally {
                try {
                    file.close();
                } catch (Exception ignored) {
                }
                if (c != null) {
                    try {
                        c.disconnect();
                    } catch (Throwable ignored) {
                    }
                }
                finished.countDown();
            }
        }

        /**
         * Stop waiting for this download and cut it off. The file is closed
         * here (a local close, so a phone can delete it and Windows, in the
         * tests, can too); the connection on a thread of its own, because
         * closing a TLS socket writes to the network, which Android refuses
         * on the main thread, and some HTTP stacks hold a disconnect back
         * behind the read it is meant to end.
         */
        void abandon() {
            abandoned = true;
            try {
                file.close();
            } catch (Exception ignored) {
            }
            final HttpURLConnection c = conn;
            if (c == null) return;
            Thread cut = new Thread(() -> {
                try {
                    c.disconnect();
                } catch (Throwable ignored) {
                }
            }, "linux-rootfs-cut");
            cut.setDaemon(true);
            cut.start();
        }
    }

    /**
     * Run linux-setup.sh to completion, its output tee'd to setup.log.
     *
     * @return the script's exit status
     */
    private int runSetup() throws Exception {
        File dir = Linux.root(this);
        // A pid left behind by a run that died with its process names nothing
        // any more, and stopSetup must never group-kill whatever has that
        // number now. The run below writes its own.
        new File(dir, "setup.pid").delete();
        ProcessBuilder pb = new ProcessBuilder(
                "/system/bin/sh",
                Linux.setupScript(this).getAbsolutePath(),
                String.valueOf(Linux.PAYLOAD_VERSION),
                String.valueOf(Linux.FEATURE_LEVEL));
        pb.directory(dir);
        pb.environment().putAll(Linux.scriptEnv(this));
        pb.redirectErrorStream(true);
        pb.redirectOutput(new File(dir, "setup.log"));
        DexLog.step("linux", "running setup (v" + Linux.PAYLOAD_VERSION
                + " f" + Linux.FEATURE_LEVEL + ")");
        // The CPU stays up for the length of a run. Leaving the desktop no
        // longer ends an install — RemoteResumeReceiver picks it straight back
        // up — so a run goes on with nobody watching and, soon, the screen off,
        // where a phone holding no wake lock sleeps and the download sleeps
        // with it. Doze disables partial wake locks only for apps below
        // foreground-service state, which this service never is while it runs.
        android.os.PowerManager.WakeLock wake = null;
        int rc;
        try {
            wake = setupWake();
            Process p = pb.start();
            setupProc = p;
            // A wipe that arrived after provision() last looked, and before
            // the line above, found no run to stop: stopSetup reads setupProc.
            // Looked at again from this side, after setupProc is set, so one
            // side or the other always sees the other.
            if (wipesQueued.get() > 0) stopSetup(dir);
            rc = p.waitFor();
        } finally {
            setupProc = null;
            if (wake != null && wake.isHeld()) wake.release();
        }
        DexLog.step("linux", "setup exited " + rc + " — " + Linux.installedApps(this));
        return rc;
    }

    /**
     * A partial wake lock for one setup run, or null when the platform will
     * not give one — the run goes ahead either way. Timed, as the backstop
     * for a run that hangs: three hours is a whole install on a slow line.
     */
    private android.os.PowerManager.WakeLock setupWake() {
        try {
            android.os.PowerManager pm = getSystemService(android.os.PowerManager.class);
            if (pm == null) return null;
            android.os.PowerManager.WakeLock w = pm.newWakeLock(
                    android.os.PowerManager.PARTIAL_WAKE_LOCK, "OpenDeX:linux-setup");
            w.setReferenceCounted(false);
            w.acquire(3 * 60 * 60 * 1000L);
            return w;
        } catch (Exception e) {
            DexLog.warn("linux", "setup wake lock", e);
            return null;
        }
    }

    /**
     * Stop the setup run in flight: the script, proot, and every guest process
     * under it, in one call. linux-setup.sh makes itself a session leader for
     * exactly this — its pid, in setup.pid, is also its process group's id —
     * so this is stopRuntime's group kill. destroyForcibly is the belt for a
     * script that could not setsid: it takes the script, and the run that
     * replaces this one repairs whatever dpkg was in the middle of.
     *
     * Only while this process's own run is alive: setup.pid by itself could be
     * a leftover naming nothing, or, recycled, something else of ours.
     */
    static void stopSetup(File dir) {
        Process p = setupProc;
        if (p == null || !p.isAlive()) return;
        String script = "P=$(cat " + q(dir) + "/setup.pid 2>/dev/null); "
                + "if [ -n \"$P\" ]; then /system/bin/kill -9 -\"$P\" 2>/dev/null; fi; true";
        try {
            new ProcessBuilder("/system/bin/sh", "-c", script)
                    .redirectErrorStream(true).start().waitFor();
        } catch (Exception e) {
            DexLog.step("linux", "setup stop error: " + e);
        }
        try {
            p.destroyForcibly();
        } catch (Throwable ignored) {
        }
        DexLog.step("linux", "setup run stopped");
    }

    /**
     * What a setup script killed from outside left running: proot and the
     * guest's commands under it carry on as orphans in the script's process
     * group, and an apt still at work would hold dpkg's lock against the run
     * that takes over. stopSetup's group kill, for a script that is gone
     * already: called the moment it exited, while the members still alive
     * keep the group's id from naming anything else.
     */
    private static void stopLeftovers(File dir) {
        String script = "P=$(cat " + q(dir) + "/setup.pid 2>/dev/null); "
                + "if [ -n \"$P\" ]; then /system/bin/kill -9 -\"$P\" 2>/dev/null; fi; true";
        try {
            new ProcessBuilder("/system/bin/sh", "-c", script)
                    .redirectErrorStream(true).start().waitFor();
        } catch (Exception e) {
            DexLog.step("linux", "setup leftovers stop error: " + e);
        }
    }

    // ── runtime ──

    /**
     * A computer opened the desktop through remote access, and it was not
     * running. Never a restart: a session that is up, or was spawned moments
     * ago and has not written its pid yet — the Linux window's own start, a
     * beat ahead — is left alone, and the computer gets it at its size.
     */
    private void startRuntimeForComputer(int w, int h) {
        long sinceSpawn = android.os.SystemClock.elapsedRealtime() - runtimeSpawnedAt;
        if (runtimeUp && sinceSpawn < 15_000) return;
        startRuntime(w, h, false);
    }

    /**
     * The size the desktop was last started at, from the geometry file
     * startRuntime writes; 1280x800, START's own default, when there is none
     * or it does not read. Only a first guess: the viewer that connects asks
     * the guest for its own size.
     */
    private int[] lastGeometry() {
        String g = Linux.readFile(new File(Linux.root(this), "geometry")).trim();
        int x = g.indexOf('x');
        if (x > 0) {
            try {
                int w = Integer.parseInt(g.substring(0, x));
                int h = Integer.parseInt(g.substring(x + 1));
                if (w > 0 && h > 0) return new int[]{w, h};
            } catch (NumberFormatException ignored) {
                // the default, below
            }
        }
        return new int[]{1280, 800};
    }

    /**
     * @param withSound the guest's speakers come on with it. True for the
     *     Linux window, false for a computer: the phone may be in a bag in
     *     another room, and a video playing on a laptop must not come out of
     *     it. The window opening later brings the sound on then.
     */
    private void startRuntime(int w, int h, boolean withSound) {
        try {
            Linux.Status st = Linux.readStatus(this);
            if (!"ready".equals(st.phase)) return; // nothing to start yet
            if (Linux.builtWithoutDesktop(this)) {
                DexLog.step("linux", "this Linux has no desktop to start");
                return;
            }
            // Whoever asks: a window that opens, a computer, the phone's own start.
            if (Linux.nothingToShow(this)) {
                DexLog.step("linux", "this small Linux has lost the program it showed: no session");
                return;
            }
            // runtimeAlive() too, not the flag and the pid file alone: both
            // outlive a runtime that was killed rather than ended (see
            // watchRuntime), and with only them this answered "already up" to
            // every start of a desktop that was gone.
            // And a runtime spawned moments ago counts as up before its
            // rt.pid is written. Two starts land inside that gap as soon as
            // a stopped desktop can be started again: a computer's "Start it"
            // spawns one, and the Linux window, still open on its "Android
            // closed Linux" card, sees no runtime and no verdict and sends a
            // start of its own. Measured on the S25: the second came 100 ms
            // after the first, killed it, and spawned again.
            long sinceSpawn = android.os.SystemClock.elapsedRealtime() - runtimeSpawnedAt;
            if (runtimeUp && runtimeAlive() && (st.running || sinceSpawn < 15_000)) {
                if (withSound) soundOn(LinuxAudio.DESKTOP);
                goForeground(getString(R.string.ln_label));
                return; // already up — do NOT spawn a second one
            }
            // Clear any half-dead or orphaned runtime (a previous session's
            // Xvnc/websockify still holding the ports) so the fresh one owns
            // them cleanly. Safe: it only touches this app's own processes.
            stopRuntime();
            File dir = Linux.root(this);
            // Our viewer page, refreshed into the guest on every real spawn.
            // Here rather than in provision(), which early-returns for a guest
            // that is already set up: staging there would mean bumping
            // FEATURE_LEVEL — and re-running the whole setup script — every
            // time a line of the page changed.
            try {
                stageViewer();
            } catch (Exception e) {
                // The stock noVNC pages are still on disk and still work. A
                // page that failed to copy is a viewer that 404s, which the
                // window turns into its normal error-with-Retry; it is never a
                // reason to abandon the container.
                DexLog.step("linux", "viewer stage failed: " + e);
            }
            // The runtime script as well, for the same reason. provision()
            // copies it only on its way to running setup, so a guest that was
            // already set up kept the script it was built with until a
            // FEATURE_LEVEL bump re-ran the whole setup for everyone — and a
            // change to how the desktop STARTS never reached it. startWin does
            // the same for linux-win.sh. The script guards everything it needs
            // from the guest, so it is safe on one built by an older setup.
            try {
                copyAsset("linux/linux-rt.sh", Linux.rtScript(this));
            } catch (Exception e) {
                // The copy the last provision left still starts the desktop.
                DexLog.step("linux", "runtime script refresh failed: " + e);
            }
            // The apps the desktop starts run in an Android process of their
            // own (LinuxAppsService): its guest half in place, and the process
            // bound before XFCE can start anything. A small Linux starts none,
            // and does without that process. The guest half it gets as well:
            // by it a program that is started from here reaches the session's
            // bus (PhoneLinkHook), and it is there when the desktop is added.
            appsProcess.stage();
            if (!Linux.builtSmall(this)) appsProcess.hold();
            PhoneLinkHook.sessionStarting(this, LinuxAppsLink.DESKTOP);
            // The ceiling is the daemon's too: a computer's screen may ask for
            // a desktop, and every pixel of it is drawn by this phone's CPU.
            // The floor only keeps out nonsense. Every window floors its own
            // size (LinuxGuestSize: 720 across on the phone, 800x600 on the
            // desktop display; a computer's viewer resizes to its window as it
            // connects), and a floor of its own here would start a desktop the
            // viewer then asks to change: a phone 320 CSS px wide wants 720
            // across, and 800 is what it got.
            writeFile(new File(dir, "geometry"),
                    Math.min(Math.max(w, 320), 3840) + "x" + Math.min(Math.max(h, 200), 2400));
            ProcessBuilder pb = new ProcessBuilder(
                    "/system/bin/sh", Linux.rtScript(this).getAbsolutePath());
            pb.directory(dir);
            pb.environment().putAll(Linux.scriptEnv(this));
            // The phone's GPU for the session's GL apps, on an Adreno or an
            // Xclipse phone; the guest probes it before using it. Anywhere
            // else nothing is added and they draw on the CPU as before.
            gpu(pb.environment());
            pb.redirectErrorStream(true);
            pb.redirectOutput(new File(dir, "rt.log"));
            // NOT waited and NOT setsid'd: it stays a child of this app so a
            // force-stop (DeX session end) tears the whole container down; the
            // service staying foreground is what keeps it alive until then.
            String cores = coreGroupForLinux("the desktop");
            // The runtime's lock, taken before the spawn and held until the
            // runtime has exited: what any other process asks to know whether
            // a desktop is up (RuntimeLock). rt.pid outlives a runtime killed
            // with this process; the kernel drops the lock with it.
            if (!RuntimeLock.beforeSpawn(Linux.rtLock(this))) {
                DexLog.step("linux", "runtime lock not taken; the home screen will not see this desktop");
            }
            runtimeUp = true;
            runtimeSpawnedAt = android.os.SystemClock.elapsedRealtime();
            try {
                runtimeProc = pb.start();
            } catch (Exception e) {
                RuntimeLock.spawnFailed();
                throw e;
            }
            RuntimeLock.spawned(runtimeProc);
            liveRuntime = runtimeProc;
            watchRuntime(runtimeProc);
            LinuxGpu.reportVerdict(pb.environment(), new File(dir, "rt.log"));
            // The guest has no audio device: it plays into a null sink and this
            // drains that sink's monitor into an AudioTrack. Started here rather
            // than when the window opens, because the container is what produces
            // the sound — a session put in the background with "keep running" is
            // still allowed to make noise. It retries while the guest boots.
            if (withSound) soundOn(LinuxAudio.DESKTOP);
            goForeground(getString(R.string.ln_label));
            DexLog.step("linux", "runtime started " + w + "x" + h + " in " + cores);
        } catch (Exception e) {
            runtimeUp = false;
            DexLog.step("linux", "runtime start error: " + e);
            // Bound before the spawn that failed: with no session, let it go.
            appsIdle();
            PhoneLinkHook.sessionEnded(this, LinuxAppsLink.DESKTOP, false);
        }
    }

    /**
     * The phone's GPU for a session that is about to start, where there is
     * something in it that can use one. Not in a small Linux: its one program
     * draws nothing in 3D, and a helper beside it (LinuxGpu.startVirgl) would
     * hold memory for nobody.
     */
    private void gpu(java.util.Map<String, String> env) {
        if (!Linux.builtSmall(this)) LinuxGpu.env(this, env);
    }

    /**
     * What a session plays, on the phone's speakers. A small Linux has no sound
     * server, and the pump would knock at its door for minutes.
     */
    private void soundOn(int port) {
        if (!Linux.builtSmall(this)) LinuxAudio.start(port);
    }

    /**
     * Take the whole container down — proot and every guest process with it.
     *
     * The kill that actually does the work is the PROCESS GROUP one:
     * linux-rt.sh makes itself a session leader, so its pid doubles as a
     * process-group id and {@code kill -9 -<pid>} reaches the tracer and every
     * tracee in a single call. That indirection exists because none of the
     * obvious mechanisms survive the app uid: an app cannot browse /proc, so
     * the old identity check ({@code grep rootfs /proc/$P/cmdline}) could never
     * pass and simply skipped the kill, and the {@code pkill -f} belts behind it
     * match on cmdlines they equally cannot read. kill(2) needs no /proc at all.
     *
     * The belts are kept anyway, for anything that daemonised out of the group
     * on an older payload, and Process#destroyForcibly covers the case where
     * setsid was unavailable and the script is still our direct child. TOYBOX
     * LAW: `pkill -9 -f` kills the CALLER — only `pkill -l KILL -f` is safe,
     * and the bracket keeps each pattern from matching this command line.
     */
    private void stopRuntime() {
        // Before the kill, so the pump's socket dies with the guest that feeds
        // it rather than a second later, on a read of a container that is gone.
        LinuxAudio.stop(LinuxAudio.DESKTOP);
        // The desktop's apps run in the apps process, not under its proot, so
        // the group kill below does not reach them: they are closed there.
        appsProcess.stopDisplay(LinuxAppsLink.DESKTOP);
        File dir = Linux.root(this);
        // /system/bin/kill, not the builtin: toybox sh's own kill rejects a
        // negative pid outright ("arguments must be jobs or process IDs"), so
        // the group kill has to go to the real binary. Measured on device.
        // The window session (linux-win.sh) runs Linux apps beside this
        // desktop, xfce4-terminal and Thunar among them, and a PulseAudio of
        // its own: the belts that match by name stay narrow enough to miss
        // them. The group kill above them is exact either way.
        boolean win = winAlive();
        String script =
                "P=$(cat " + q(dir) + "/rt.pid 2>/dev/null); "
                        + "if [ -n \"$P\" ]; then "
                        + "/system/bin/kill -9 -\"$P\" 2>/dev/null; "
                        + "/system/bin/kill -9 \"$P\" 2>/dev/null; fi; "
                        + "rm -f " + q(dir) + "/rt.pid " + q(dir) + "/rt.exit " + q(dir) + "/rt.limit; "
                        + "pkill -l KILL -f '[X]vnc :1' 2>/dev/null; "
                        + "pkill -l KILL -f '[w]ebsockify --web' 2>/dev/null; "
                        + "pkill -l KILL -f '[p]ulseaudio -n --file=/etc/pulse/dex.pa' 2>/dev/null; "
                        + "pkill -l KILL -f '[d]ex-session-bus' 2>/dev/null; "
                        + (win ? "pkill -l KILL -f '[x]fce4-session' 2>/dev/null; "
                                + "pkill -l KILL -f '[x]fce4-panel' 2>/dev/null; "
                                + "pkill -l KILL -f '[x]fwm4' 2>/dev/null; "
                                + "pkill -l KILL -f '[x]fdesktop' 2>/dev/null; "
                        : "pkill -l KILL -f '[x]fce' 2>/dev/null; ")
                        + "true";
        try {
            new ProcessBuilder("/system/bin/sh", "-c", script)
                    .redirectErrorStream(true).start().waitFor();
        } catch (Exception e) {
            DexLog.step("linux", "runtime stop error: " + e);
        }
        Process p = runtimeProc;
        if (p != null) {
            try {
                p.destroyForcibly();
            } catch (Throwable ignored) {
            }
        }
        runtimeProc = null;
        liveRuntime = null;
        runtimeUp = false;
        // Again, now that it is dead: an app it asked for between the first
        // stop and the kill would have counted as newer.
        appsProcess.stopDisplay(LinuxAppsLink.DESKTOP);
        appsIdle();
        PhoneLinkHook.sessionEnded(this, LinuxAppsLink.DESKTOP, true);
        renote();
        DexLog.step("linux", "runtime stopped");
        virglIfIdle();
    }

    /** Neither a desktop nor a window session left: the apps process can go. */
    private void appsIdle() {
        if (!runtimeUp && !winAlive()) appsProcess.release();
    }

    /**
     * Wait on the runtime just spawned, on a thread of its own, and settle what
     * it leaves behind if it ends without being asked to ({@link #runtimeEnded}).
     */
    private void watchRuntime(Process p) {
        Thread t = new Thread(() -> {
            int code;
            try {
                code = p.waitFor();
            } catch (InterruptedException e) {
                // Not seen to exit, so the lock stays: a desktop that might be
                // up is never reported as down. This thread is never interrupted.
                return;
            }
            // Gone, however it went (ended, stopped, killed): the lock goes
            // with it, here rather than in runtimeEnded, which a stop skips.
            RuntimeLock.exited(p);
            try {
                io.execute(() -> runtimeEnded(p, code));
            } catch (java.util.concurrent.RejectedExecutionException destroyed) {
                // onDestroy has run. The next instance's first start runs
                // stopRuntime, which clears up the same leftovers.
            }
        }, "linux-rt-watch");
        t.setDaemon(true);
        t.start();
    }

    /**
     * The runtime ended, and not through {@link #stopRuntime}. io thread, so a
     * start or a stop is never half done under it.
     *
     * <p>linux-rt.sh clears rt.pid and leaves its verdict in rt.exit when the
     * session ends under it: a logout, a crash, proot killed. When the script
     * ITSELF is killed, neither happens, and that is exactly what Android's
     * child-process limit does (ChildProcessLimit): it kills an app's OLDEST
     * processes first, and the script is among the oldest. The stale rt.pid,
     * with runtimeUp still set, then read as a desktop still up: every start
     * was answered "already up", the Linux window sat on "Connecting" and a
     * computer's "Start it" did nothing, until the app was restarted.
     *
     * <p>So: whatever of the script's group outlived it goes too (proot, when
     * the kill stopped short of it, would keep a desktop up that nothing
     * watches any more), and the verdict the script would have written is
     * written for it. The verdict goes first: rt.pid gone with no rt.exit
     * beside it reads as stopped from this side ({@link #stoppedWhy}).
     */
    private void runtimeEnded(Process p, int code) {
        if (runtimeProc != p) return; // stopRuntime got here first, or a newer runtime replaced it
        runtimeProc = null;
        if (liveRuntime == p) liveRuntime = null;
        runtimeUp = false;
        // The sound pump is the desktop's; it would retry against a guest that is gone.
        LinuxAudio.stop(LinuxAudio.DESKTOP);
        // And its apps, in the apps process: under one proot, they always went with it.
        appsProcess.stopDisplay(LinuxAppsLink.DESKTOP);
        appsIdle();
        renote();
        File dir = Linux.root(this);
        File pidFile = new File(dir, "rt.pid");
        String pid = Linux.readFile(pidFile).trim();
        boolean scriptKilled = pid.matches("\\d+");
        // The session's verdict: the script's own, or this exit code when the
        // script itself was what got killed.
        String verdict = Linux.readFile(Linux.rtExit(this)).trim();
        if (verdict.isEmpty() && scriptKilled) verdict = String.valueOf(code);
        boolean killed = String.valueOf(ChildProcessLimit.KILLED_EXIT).equals(verdict);
        ChildProcessLimit.State limit = killed ? ChildProcessLimit.state(this) : null;
        // Ahead of the verdict, which is what the windows wait on.
        if (killed) writeFile(ChildProcessLimit.killMarker(this), limit.name());
        if (scriptKilled) {
            try {
                new ProcessBuilder("/system/bin/sh", "-c",
                        "/system/bin/kill -9 -" + pid + " 2>/dev/null; true")
                        .redirectErrorStream(true).start().waitFor();
            } catch (Exception e) {
                DexLog.step("linux", "runtime leftovers kill error: " + e);
            }
            if (!Linux.rtExit(this).exists()) writeFile(Linux.rtExit(this), verdict);
            pidFile.delete();
        }
        DexLog.step("linux", "runtime ended by itself: script exit " + code + ", session exit "
                + (verdict.isEmpty() ? "none" : verdict)
                + (scriptKilled ? ", script killed before it could clean up" : "")
                + (killed ? " (SIGKILL: Android's child-process limit is " + limit + ")" : ""));
        // 0 is a logout and nothing else is (linux-rt.sh). A small Linux has nothing to log
        // out with: there something from outside has ended what keeps its screen.
        PhoneLinkHook.sessionEnded(this, LinuxAppsLink.DESKTOP, "0".equals(verdict) && !Linux.builtSmall(this));
        virglIfIdle();
        idleStop();
    }

    /**
     * For a computer's window: why the desktop stopped, when Android killed it
     * ({@link ChildProcessLimit}), and null for anything else. Waits up to
     * {@code waitMs} for the verdict, because Xvnc's socket closes the moment
     * the guest goes, a beat before the script that ran it is settled. Any
     * thread.
     */
    String stoppedWhy(long waitMs) {
        long until = android.os.SystemClock.elapsedRealtime() + waitMs;
        boolean twice = false;
        while (true) {
            Linux.Status st = Linux.readStatus(this);
            if (st.sessionEnded) {
                return ChildProcessLimit.killedByLimit(this, st)
                        ? ChildProcessLimit.explain(this, true) : null;
            }
            // Neither a pid nor a verdict: stopped from this side, since
            // stopRuntime removes both. Read twice, though: the script itself
            // removes rt.pid a moment before it writes rt.exit.
            if (!st.running) {
                if (twice) return null;
                twice = true;
            }
            if (android.os.SystemClock.elapsedRealtime() >= until) return null;
            try {
                Thread.sleep(twice ? 50 : 100);
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
                return null;
            }
        }
    }

    // ── the window session: Linux apps as windows of their own ──

    /** linux-win.sh, while it runs; static for the same reason {@link #liveRuntime} is. */
    private static volatile Process liveWin;
    /** Its stdin, where each app to start is one line. io thread. */
    private java.io.OutputStream winInput;

    static boolean winAlive() {
        Process p = liveWin;
        return p != null && p.isAlive();
    }

    /** io thread. */
    private void winRun(String command, int w, int h, int dpi) {
        if (command == null || command.trim().isEmpty()) return;
        // A session this instance holds no stdin of cannot be handed anything:
        // start one that it does.
        if ((!winAlive() || winInput == null) && !startWin(w, h, dpi)) return;
        try {
            String b64 = android.util.Base64.encodeToString(
                    command.getBytes(java.nio.charset.StandardCharsets.UTF_8), android.util.Base64.NO_WRAP);
            winInput.write(("run " + b64 + "\n").getBytes(java.nio.charset.StandardCharsets.US_ASCII));
            winInput.flush();
        } catch (Exception e) {
            DexLog.warn("linux", "could not hand the window session an app: " + e);
        }
    }

    /**
     * Start linux-win.sh: the second X display, at the desktop display's size,
     * with a cookie of its own (the launcher reads it from the same file to
     * connect), and sound of its own. io thread.
     *
     * <p>Its own sound, always, and not the desktop's when that is up: either
     * session can end while the other runs on, and the one that owned a shared
     * daemon would take everyone's sound with it. Nor can this side tell
     * reliably that the desktop is up — rt.pid outlives a runtime that was
     * killed rather than ended (an app update, a force-stop), and trusting it
     * left Linux windows silent beside a desktop that was not there.
     */
    private boolean startWin(int w, int h, int dpi) {
        try {
            Linux.Status st = Linux.readStatus(this);
            if (!"ready".equals(st.phase)) {
                DexLog.step("linux", "window session: Linux is not ready (" + st.phase + ")");
                return false;
            }
            stopWin();
            File dir = Linux.root(this);
            copyAsset("linux/linux-win.sh", Linux.winScript(this));
            // Its apps run in the apps process too, as the desktop's do.
            appsProcess.stage();
            appsProcess.hold();
            PhoneLinkHook.sessionStarting(this, LinuxAppsLink.WINDOWS);
            writeFile(new File(dir, "win-geometry"),
                    Math.min(Math.max(w, 640), 7680) + "x" + Math.min(Math.max(h, 400), 4320));
            writeFile(new File(dir, "win-dpi"), String.valueOf(Math.min(Math.max(dpi, 48), 384)));
            byte[] cookie = new byte[16];
            new java.security.SecureRandom().nextBytes(cookie);
            File tmp = new File(dir, "tmp");
            tmp.mkdirs();
            writeBytes(new File(tmp, ".oadx-win.xauth"), X11.xauthority("2", cookie));
            ProcessBuilder pb = new ProcessBuilder("/system/bin/sh", Linux.winScript(this).getAbsolutePath());
            pb.directory(dir);
            pb.environment().putAll(Linux.scriptEnv(this));
            gpu(pb.environment());
            pb.redirectErrorStream(true);
            pb.redirectOutput(new File(dir, "win.log"));
            String cores = coreGroupForLinux("the window session");
            Process p = pb.start();
            winInput = p.getOutputStream();
            liveWin = p;
            watchWin(p);
            LinuxGpu.reportVerdict(pb.environment(), new File(dir, "win.log"));
            soundOn(LinuxAudio.WINDOWS);
            goForeground(getString(R.string.ln_label));
            DexLog.step("linux", "window session started " + w + "x" + h + " at " + dpi + " dpi in " + cores);
            return true;
        } catch (Exception e) {
            DexLog.step("linux", "window session start error: " + e);
            // Bound before the spawn that failed: with no session, let it go.
            appsIdle();
            PhoneLinkHook.sessionEnded(this, LinuxAppsLink.WINDOWS, false);
            return false;
        }
    }

    /**
     * Wait on the window session just spawned, on a thread of its own, and
     * settle what it leaves behind if it ends without being asked to
     * ({@link #winEnded}) -- as {@link #watchRuntime} does for the desktop.
     */
    private void watchWin(Process p) {
        Thread t = new Thread(() -> {
            try {
                p.waitFor();
            } catch (InterruptedException e) {
                return; // never interrupted
            }
            try {
                io.execute(() -> winEnded(p));
            } catch (java.util.concurrent.RejectedExecutionException destroyed) {
                // onDestroy has run, and closed everything already.
            }
        }, "linux-win-watch");
        t.setDaemon(true);
        t.start();
    }

    /**
     * The window session ended, and not through {@link #stopWin}: Xvnc :2
     * died, proot was killed, the script was. Its apps run in the apps process,
     * out of reach of anything that happened to it, and they went with it as
     * long as they shared its proot: so they are closed now, its sound pump
     * stops retrying, what of its group outlived it goes, and with no desktop
     * either, the apps process is let go. That is stopWin from its first line,
     * on a session already gone. io thread.
     */
    private void winEnded(Process p) {
        if (liveWin != p) return; // stopWin got here first, or a newer session replaced it
        int code;
        try {
            code = p.exitValue();
        } catch (IllegalThreadStateException e) {
            code = -1;
        }
        DexLog.step("linux", "window session ended by itself, exit " + code);
        stopWin();
    }

    /** End the window session: asked first, then the group kill — linux-rt.sh's rule. io thread. */
    private void stopWin() {
        // First, as stopRuntime does: the pump's socket goes with the session.
        // Ahead of the test below too, because a session that ended by itself
        // leaves its pump retrying.
        LinuxAudio.stop(LinuxAudio.WINDOWS);
        // Its apps are in the apps process, out of reach of the group kill below.
        appsProcess.stopDisplay(LinuxAppsLink.WINDOWS);
        Process p = liveWin;
        File dir = Linux.root(this);
        if (p == null && !new File(dir, "win.pid").exists()) {
            appsIdle();
            return;
        }
        try {
            if (winInput != null) {
                winInput.write("quit\n".getBytes(java.nio.charset.StandardCharsets.US_ASCII));
                winInput.flush();
            }
        } catch (Exception ignored) {
        }
        closeWinInput();
        try {
            if (p != null) p.waitFor(1, java.util.concurrent.TimeUnit.SECONDS);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
        String script =
                "P=$(cat " + q(dir) + "/win.pid 2>/dev/null); "
                        + "if [ -n \"$P\" ]; then "
                        + "/system/bin/kill -9 -\"$P\" 2>/dev/null; "
                        + "/system/bin/kill -9 \"$P\" 2>/dev/null; fi; "
                        + "rm -f " + q(dir) + "/win.pid; "
                        + "pkill -l KILL -f '[X]vnc :2' 2>/dev/null; "
                        + "pkill -l KILL -f '[d]ex-win-bus' 2>/dev/null; "
                        + "pkill -l KILL -f '[o]adx-win.pa' 2>/dev/null; true";
        try {
            new ProcessBuilder("/system/bin/sh", "-c", script).redirectErrorStream(true).start().waitFor();
        } catch (Exception e) {
            DexLog.step("linux", "window session stop error: " + e);
        }
        if (p != null) {
            try {
                p.destroyForcibly();
            } catch (Throwable ignored) {
            }
        }
        liveWin = null;
        // Again, now that it is dead: see stopRuntime.
        appsProcess.stopDisplay(LinuxAppsLink.WINDOWS);
        appsIdle();
        PhoneLinkHook.sessionEnded(this, LinuxAppsLink.WINDOWS, true);
        DexLog.step("linux", "window session stopped");
        virglIfIdle();
    }

    private void closeWinInput() {
        java.io.OutputStream in = winInput;
        winInput = null;
        if (in == null) return;
        try {
            in.close();
        } catch (Exception ignored) {
        }
    }

    /**
     * Held while a computer on the cable is watching the desktop
     * (LinuxStream). Counted: a session replaced by the next one ends after
     * the new one has begun.
     */
    private android.os.PowerManager.WakeLock streamWake;
    private int streamSessions;

    private synchronized void streamAwake(boolean on) {
        streamSessions = Math.max(0, streamSessions + (on ? 1 : -1));
        try {
            if (streamWake == null) {
                android.os.PowerManager pm = getSystemService(android.os.PowerManager.class);
                if (pm == null) return;
                streamWake = pm.newWakeLock(android.os.PowerManager.PARTIAL_WAKE_LOCK, "OpenDeX:linux-stream");
                streamWake.setReferenceCounted(false);
            }
            if (streamSessions > 0 && !streamWake.isHeld()) streamWake.acquire();
            else if (streamSessions == 0 && streamWake.isHeld()) streamWake.release();
        } catch (Exception e) {
            DexLog.warn("stream", "wake lock", e);
        }
    }

    /**
     * The Android core group this process is in and how many of the phone's
     * cores it may use, with a warning when that is half of them or fewer. Call
     * it just before starting a Linux session: every process started from here
     * is born into this group and stays in it for life, because Android moves
     * this process between groups, never its children.
     *
     * Counted rather than named, because the names differ by phone. On a Galaxy
     * S24 (One UI 7) "/background" and Samsung's "/moderate" are both cores 0-3
     * of ten, the small ones, and Linux there ran 5–6x slower than on
     * "/foreground", 0-8 (2026-11-12). A restricted launcher stays in
     * "/background": Android refuses it startForeground without throwing
     * (logcat: "not allowed due to bg restriction"), so goForeground has
     * nothing to report — and the desktop app's exit used to leave it so.
     *
     * An unrestricted one is in "/moderate" about 12 s after its last window
     * leaves the screen, so a desktop a computer starts is born on the small
     * cores all the same. That is Samsung's Device Health (com.sec.android
     * .sdhms): it flags an app whose processes are at best running a foreground
     * service (ActivityManager.setFGSFilter, system-only), and a flagged app's
     * foreground-service processes get scheduling group 5, CPUSET_SP_MODERATE:
     * those four cores, an energy-saving profile, low disk priority. Read from
     * the S24's services.jar and SDHMS, 2026-11-13. Nothing this app may do
     * lifts it. A foreground broadcast does not: the process is still only a
     * foreground service while it handles one. Nor does another of our
     * processes ending a foreground service: Samsung's adjuster clears the flag
     * then, but Android 15's never tells it the state before. Both were tried
     * on the S24. Exempt are apps holding audio focus or playing sound, system
     * uids, a list Samsung sends, and every app while the phone-wide
     * Settings.Global "fgservice_filter_disabled" is 1 — which SamsungSlowdown
     * sets while remote access is on.
     */
    private String coreGroupForLinux(String what) {
        String group = firstLine("/proc/self/cpuset");
        String allowed = "";
        try (java.io.BufferedReader r = new java.io.BufferedReader(
                new java.io.FileReader("/proc/self/status"))) {
            for (String line; (line = r.readLine()) != null; ) {
                if (line.startsWith("Cpus_allowed_list:")) {
                    allowed = line.substring("Cpus_allowed_list:".length()).trim();
                    break;
                }
            }
        } catch (Exception ignored) {
            // Nothing to count; nothing to say then.
        }
        int mine = cpuCount(allowed);
        int all = cpuCount(firstLine("/sys/devices/system/cpu/present"));
        String where = (group.isEmpty() ? "an unknown core group" : group)
                + (mine > 0 && all > 0 ? ", " + mine + " of " + all + " cores" : "");
        if (mine > 0 && all > 0 && mine * 2 <= all) {
            boolean restricted = false;
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                try {
                    restricted = getSystemService(android.app.ActivityManager.class).isBackgroundRestricted();
                } catch (Exception ignored) {
                }
            }
            DexLog.warn("linux", what + " starts on " + mine + " of the phone's " + all + " cores ("
                    + group + ")" + (restricted ? " because the launcher's background use is restricted" : "")
                    + " — it stays on them until it is restarted");
        }
        return where;
    }

    /** The first line of a small file, trimmed, or "" when it cannot be read. */
    private static String firstLine(String path) {
        try (java.io.BufferedReader r = new java.io.BufferedReader(new java.io.FileReader(path))) {
            String line = r.readLine();
            return line != null ? line.trim() : "";
        } catch (Exception e) {
            return "";
        }
    }

    /** How many CPUs a kernel list such as "0-3,6" names; 0 when it is not one. */
    static int cpuCount(String list) {
        int n = 0;
        for (String part : list.split(",")) {
            part = part.trim();
            if (part.isEmpty()) continue;
            int dash = part.indexOf('-');
            try {
                int from = Integer.parseInt(dash < 0 ? part : part.substring(0, dash));
                int to = dash < 0 ? from : Integer.parseInt(part.substring(dash + 1));
                if (to < from) return 0;
                n += to - from + 1;
            } catch (NumberFormatException e) {
                return 0;
            }
        }
        return n;
    }

    // ── foreground plumbing ──

    /** Repost the notification with what remote access says now. Main thread. */
    private void refreshForeground() {
        if (foregroundText != null) goForeground(foregroundText);
    }

    private void goForeground(String text) {
        foregroundText = text;
        try {
            NotificationManager nm = getSystemService(NotificationManager.class);
            if (nm.getNotificationChannel(CHANNEL) == null) {
                NotificationChannel ch = new NotificationChannel(
                        CHANNEL, getString(R.string.ln_label), NotificationManager.IMPORTANCE_LOW);
                ch.setShowBadge(false);
                nm.createNotificationChannel(ch);
            }
            // While remote access is on it is what this notification is FOR —
            // the one sign on the phone that a door is open — so its line wins
            // over the install/runtime text, and the way to close the door is
            // right there on it.
            String remoteLine = remote != null ? remote.summary() : null;
            // "Open in a browser" is a door too, and says where it is: the
            // address a person types on the computer. With remote access on as
            // well, both doors are named, and each keeps a way to its switch.
            String url = browserUrl();
            String browserLine = null;
            if (url != null) {
                browserLine = LinuxStream.browserWatching() ? getString(R.string.bw_note_watching)
                        : url.isEmpty() ? getString(R.string.bw_note_no_network)
                        : getString(R.string.bw_note_listening, url);
            }
            String guestLine = guestLine();
            String line = remoteLine != null ? remoteLine : browserLine != null ? browserLine
                    : guestLine != null ? guestLine : text;
            Notification.Builder b = new Notification.Builder(this, CHANNEL)
                    .setSmallIcon(android.R.drawable.ic_menu_manage)
                    .setContentTitle(getString(R.string.ln_label))
                    .setContentText(line)
                    .setContentIntent(openWindow())
                    .setOngoing(true);
            if (remoteLine != null && browserLine != null) {
                b.setStyle(new Notification.BigTextStyle().bigText(remoteLine + "\n" + browserLine));
            }
            if (remoteLine != null) {
                b.addAction(new Notification.Action.Builder(null,
                        getString(R.string.rm_note_settings), openRemote()).build());
                b.addAction(new Notification.Action.Builder(null,
                        getString(R.string.rm_note_turn_off), remoteOffIntent()).build());
                // The browser's switch is on the page this opens.
                if (browserLine != null) {
                    b.addAction(new Notification.Action.Builder(null,
                            getString(R.string.bw_note_code), openBrowserSettings()).build());
                }
            } else if (browserLine != null) {
                b.addAction(new Notification.Action.Builder(null,
                        getString(R.string.bw_note_code), openBrowserSettings()).build());
                b.addAction(new Notification.Action.Builder(null,
                        getString(R.string.rm_note_turn_off), browserOffIntent()).build());
            } else if (guestLine != null) {
                b.addAction(new Notification.Action.Builder(null,
                        getString(R.string.ln_close_shutdown), shutDownIntent()).build());
            }
            Notification n = b.build();
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                startForeground(NOTIF_ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE);
            } else {
                startForeground(NOTIF_ID, n);
            }
        } catch (Exception e) {
            DexLog.warn("linux", "could not enter the foreground", e);
        }
    }

    /**
     * Tapping the ongoing notification opens the Linux window.
     *
     * It matters on the phone, where this notification is the one thing on
     * screen that says a container is running and the only handle on a session
     * put aside with "keep running" — and it costs nothing on the desktop,
     * where there is usually no notification to tap: the PC never grants
     * POST_NOTIFICATIONS and the app asks for it only in the phone's window
     * (see LinuxActivity.askForNotifications).
     *
     * Through {@link LinuxAppActivity} rather than straight at the window: that
     * is the same entry the app icon uses, so the "already open on the desktop"
     * answer is given once, in one place. IMMUTABLE because nothing may rewrite
     * this intent, and required from Android 12 in any case.
     */
    private PendingIntent openWindow() {
        if (Linux.builtWithoutDesktop(this) || !runtimeUp && headless != null && headless.on()) {
            // Its terminals, when any are open, or the home screen, which has
            // the program and what it last said. The same where a desktop was
            // added and is not running: the window below would start it.
            boolean terminals = headless != null && !headless.sessions().isEmpty();
            return PendingIntent.getActivity(this, 0,
                    terminals ? LinuxTerminalActivity.intent(this)
                            : new Intent(this, LinuxHomeActivity.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                    PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        }
        return PendingIntent.getActivity(this, 0,
                new Intent(this, LinuxAppActivity.class)
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }

    private PendingIntent openRemote() {
        return PendingIntent.getActivity(this, 1,
                new Intent(this, LinuxRemoteActivity.class)
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }

    /**
     * The notification's "Turn off". Straight to the service, which is why the
     * REMOTE_OFF handler clears the enabled marker itself: a PendingIntent has
     * no code of ours in front of it to do that.
     */
    private PendingIntent remoteOffIntent() {
        return PendingIntent.getForegroundService(this, 2,
                new Intent(this, LinuxService.class).setAction(ACTION_REMOTE_OFF)
                        .putExtra(EXTRA_FROM_NOTIFICATION, true),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }

    /** "Open in a browser"'s Turn off, as remote access's: the handler clears the switch. */
    private PendingIntent browserOffIntent() {
        return PendingIntent.getForegroundService(this, 7,
                new Intent(this, LinuxService.class).setAction(ACTION_BROWSER_OFF)
                        .putExtra(EXTRA_FROM_NOTIFICATION, true),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }

    /** Settings, where the address and the code are. */
    private PendingIntent openBrowserSettings() {
        return PendingIntent.getActivity(this, 8,
                new Intent(this, LinuxSettingsActivity.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }

    /**
     * Drop foreground + stop when neither provisioning nor a runtime is up.
     *
     * Through stopSelfResult, and only dropping the notification once it says
     * the service really is going: a plain stopSelf() ignores starts that
     * arrived while this was deciding, so it could leave the service alive but
     * OUT of the foreground with a start still counting down against it — the
     * exact contract breach that kills the process.
     */
    private void idleStop() {
        // Read before every check below. A start that arrives after this read
        // makes the id old, and stopSelfResult refuses an old id.
        final int startId = lastStartId;
        if (provisioning.get()) return;
        // A wipe still queued behind whatever called this: stopping now would
        // take it with the service (onDestroy shuts io down), and an uninstall
        // or a reinstall the user confirmed would simply never happen.
        if (wipesQueued.get() > 0) return;
        // A desktop start in flight: runtimeUp goes true before linux-rt.sh has
        // written the rt.pid that readStatus looks for. Only for a moment after
        // the spawn, though — a session that has since ended by itself leaves
        // runtimeUp set, and must not keep the service up for ever. Asked again
        // once the moment has passed: had the start died in it, nothing else
        // would ask.
        long sinceSpawn = android.os.SystemClock.elapsedRealtime() - runtimeSpawnedAt;
        if (runtimeUp && sinceSpawn < 15_000) {
            mainHandler.postDelayed(this::idleStopQueued, 15_000 - sinceSpawn + 500);
            return;
        }
        if (Linux.readStatus(this).running) return;
        // Linux apps open as windows of their own: their session is a runtime too.
        if (winAlive()) return;
        // A terminal, the program, or something one of them left running. And
        // the program's marker, for the same reason as remote access's below.
        if (headless != null && (headless.on() || LinuxHeadless.wanted(this))) return;
        // Remote access is a reason to be running all by itself: no window, no
        // desktop session, just a phone that can be reached. The marker, not
        // only running(): it is written before the intent that starts the host
        // is even sent, so a provisioning run finishing in the instant before
        // the host's thread gets going cannot idle the service out from under it.
        if (remote != null && remote.running()) return;
        if (LinuxRemote.tunnelOn(this) && LinuxRemote.available(this)) return;
        // A computer on the cable is watching the desktop, or about to.
        if (LinuxStream.active()) return;
        // "Open in a browser" is on: listening is the reason to be up, as with
        // remote access. The marker, for the same reason as remote access's.
        if (browser(this).isOn() && !Linux.isRemoving(this)) return;
        // A start that startId already counts may not have done its work yet:
        // it is still in onStartCommand, or its work waits on io behind this.
        // Its id is the newest, so stopSelfResult would say yes, and the work
        // would then run in a service that is going away. Seen when the first
        // desktop's START came while an install was finishing: the service
        // stopped, the desktop started anyway, and with nothing in the
        // foreground Android froze the process and the desktop with it. So ask
        // again once that work is through: main runs this after the start in
        // progress, and io queues it behind the work.
        if (startsInProgress.get() > 0 || workQueued()) {
            mainHandler.post(this::idleStopQueued);
            return;
        }
        if (stopSelfResult(startId)) {
            stopForeground(STOP_FOREGROUND_REMOVE);
            appsProcess.release();
        }
    }

    /** Work waiting on io behind the current task, other than idleStop itself. */
    private boolean workQueued() {
        for (Runnable queued : io.getQueue()) {
            if (queued != idleStopTask) return true;
        }
        return false;
    }

    /**
     * idleStop, queued on the io thread behind whatever it is doing. The
     * remote-access starts decide on the main thread, and an idleStop run
     * there could land between a desktop start's spawn and its rt.pid and stop
     * the service under it; every other caller already runs on io, after its
     * own work.
     */
    private void idleStopQueued() {
        try {
            io.execute(idleStopTask);
        } catch (java.util.concurrent.RejectedExecutionException destroyed) {
            // onDestroy has run; there is nothing left to stop.
        }
    }

    // ── small helpers ──

    private void writeState(String phase, int pct, String msg) {
        writeFile(new File(Linux.root(this), "state.env"),
                "VERSION=" + Linux.PAYLOAD_VERSION
                        + "\nFEATURES=" + Linux.FEATURE_LEVEL + "\nPHASE=" + phase
                        + "\nPCT=" + pct + "\nMSG=" + msg + "\n");
    }

    private void writeError(String msg) {
        writeState("error", 0, msg);
    }

    /** Atomic write of bytes, as {@link #writeFile}: the cookie is read by another process. */
    private static void writeBytes(File f, byte[] content) throws java.io.IOException {
        File tmp = new File(f.getAbsolutePath() + ".tmp");
        try (FileOutputStream out = new FileOutputStream(tmp)) {
            out.write(content);
        }
        if (!tmp.renameTo(f)) throw new java.io.IOException("cannot write " + f);
    }

    /** Atomic file write (tmp + rename) so a reader never sees half of it. */
    private static void writeFile(File f, String content) {
        File tmp = new File(f.getAbsolutePath() + ".tmp");
        try (FileOutputStream out = new FileOutputStream(tmp)) {
            out.write(content.getBytes(java.nio.charset.StandardCharsets.UTF_8));
        } catch (Exception e) {
            return;
        }
        tmp.renameTo(f);
    }

    /**
     * Put the viewer page into the guest's noVNC web root, beside Ubuntu's own
     * pages rather than over them.
     *
     * It has to be served from in there: the page imports noVNC's ES modules
     * from /core/, websockify sends no CORS headers, and same origin is the
     * only way that resolves. websockify's --web is a plain static root, so a
     * file appearing in the directory is served with no configuration at all.
     *
     * Copied on every spawn, so an APK update ships a new page without
     * reprovisioning — and the runtime pid the window puts in the URL is then
     * exactly the version of what is on disk.
     */
    private void stageViewer() throws Exception {
        File rootfs = new File(Linux.root(this), "rootfs");
        if (!rootfs.isDirectory()) return;            // nothing provisioned yet
        File dst = new File(rootfs, "usr/share/novnc");
        dst.mkdirs();                                 // copyAsset does not
        String[] names = getAssets().list("linux/novnc");
        if (names == null) return;
        for (String n : names) copyAsset("linux/novnc/" + n, new File(dst, n));
        DexLog.step("linux", "viewer staged (" + names.length + " files)");
    }

    /**
     * An asset onto disk whole, or not at all: written beside the target and
     * renamed over it, as {@link #writeFile} does. Opening the target itself
     * truncated it first, so a write that failed part way — a full phone, and
     * a container can fill one — left an empty or cut-off file where a working
     * one had been. linux-rt.sh is copied on every start and run on the next
     * line: empty, it starts nothing; cut inside its session string, it writes
     * rt.pid and stops, and the window connects to a desktop that never comes.
     * A failed copy now leaves the last one in place, as startRuntime expects.
     */
    private void copyAsset(String name, File dest) throws Exception {
        File tmp = new File(dest.getAbsolutePath() + ".tmp");
        try (InputStream in = getAssets().open(name);
             OutputStream out = new FileOutputStream(tmp)) {
            byte[] buf = new byte[1 << 14];
            int n;
            while ((n = in.read(buf)) > 0) out.write(buf, 0, n);
        } catch (Exception e) {
            tmp.delete();
            throw e;
        }
        if (!tmp.renameTo(dest)) {
            tmp.delete();
            throw new java.io.IOException("cannot replace " + dest);
        }
    }

    private static String q(File f) {
        return "'" + f.getAbsolutePath() + "'";
    }

    private static String sha256(File f) {
        try (InputStream in = new java.io.FileInputStream(f)) {
            MessageDigest md = MessageDigest.getInstance("SHA-256");
            byte[] buf = new byte[1 << 16];
            int n;
            while ((n = in.read(buf)) > 0) md.update(buf, 0, n);
            return hex(md.digest());
        } catch (Exception e) {
            return "";
        }
    }

    private static String hex(byte[] b) {
        StringBuilder sb = new StringBuilder(b.length * 2);
        for (byte x : b) sb.append(Character.forDigit((x >> 4) & 0xF, 16))
                .append(Character.forDigit(x & 0xF, 16));
        return sb.toString();
    }
}
