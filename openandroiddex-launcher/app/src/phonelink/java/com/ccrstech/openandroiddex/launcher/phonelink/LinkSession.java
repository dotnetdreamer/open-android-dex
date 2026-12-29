package com.ccrstech.openandroiddex.launcher.phonelink;

import android.content.Context;
import android.database.ContentObserver;
import android.net.ConnectivityManager;
import android.net.Credentials;
import android.net.LocalServerSocket;
import android.net.LocalSocket;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.NetworkRequest;
import android.os.FileObserver;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.SystemClock;
import android.provider.Settings;
import android.system.ErrnoException;
import android.system.Os;
import android.system.OsConstants;

import com.ccrstech.openandroiddex.launcher.PhoneLinkHost;

import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;

/**
 * The texts while Linux runs, in the process that runs it: the socket our program
 * calls, what stands behind it, and the program itself.
 *
 * <p>The session starts the program like any other of the desktop's
 * (etc/xdg/autostart). This class does it when the texts are switched on under a
 * desktop that runs already, when somebody wants the window and no program is
 * there, and when the program was ended by something other than the desktop: on a
 * phone short of memory Android does that.
 *
 * <p>In a small Linux ({@link PhoneLinkHost#small}) the program is all there is on the
 * screen. The session starts it as well, once, and what is said here of a desktop
 * is meant of that screen too.
 *
 * <p>All of it hangs on two things, the sessions that run and the switch, and is
 * brought in line with them by {@link #look}, on one thread. The switch is a file
 * ({@link LinkFiles}) which the app's other process writes, so its folder is
 * watched while Linux runs.
 */
final class LinkSession {

    /** The socket's name. It is in Android's own list of them, which has no folders, so the app's name goes first. */
    static final String SOCKET = "com.ccrstech.openandroiddex.launcher.phone";

    /** The desktop starts its programs within this, on a slow phone too. */
    private static final long AUTOSTART_MS = 60_000;
    /** A program that was started from here has called by then, or never will. */
    private static final long CALL_MS = 30_000;
    /** A program that is gone may only be making room for its next version, and the whole desktop may be ending. */
    private static final long GONE_MS = 5_000;
    /**
     * One that keeps ending is started again after these, and goes on with the last
     * one: a phone that was short of memory has some again one day, and nobody else
     * would see to it. After it has run for a while they begin anew.
     */
    private static final long[] AGAIN_MS = {GONE_MS, 60_000, 2 * 60_000, 5 * 60_000, 10 * 60_000, 30 * 60_000};
    private static final long RAN_WELL_MS = 10 * 60_000;
    /** The networks that were there before are told of within this. */
    private static final long FIRST_MS = 1_000;
    /** The socket's name is taken: tried again after this, and after twice as long each time. */
    private static final long TAKEN_MS = 2_000;
    private static final long TAKEN_MOST_MS = 5 * 60_000;

    private static LinkSession one;

    static synchronized LinkSession of(Context ctx) {
        if (one == null) one = new LinkSession(ctx.getApplicationContext());
        return one;
    }

    private final Context ctx;
    private final LinkFiles files;
    private final LinkGuest guest;
    private final Handler handler;

    // What runs: said by the service, on its threads.
    private boolean desktop;
    private boolean windows;
    private long desktopSince;
    /** Our files were in Linux before the desktop started, so it starts the program itself. */
    private boolean byItself;

    // The rest is the handler's alone, on Android's clock that also goes on in the phone's sleep.
    private LinkServer server;
    private LinkKeeper keeper;
    private Watch watch;
    private boolean there;
    private long thereSince;
    private long goneSince;
    private int startedAgain;
    private long startedAt;
    private LinkGuest.Started started;
    private int taken;
    /** Switched off under a session that runs, and that has been seen to. */
    private boolean cleared;
    private LinkGuest.Started undocking;

    private LinkSession(Context ctx) {
        this.ctx = ctx;
        this.files = LinkFiles.of(ctx);
        this.guest = new LinkGuest(ctx);
        HandlerThread t = new HandlerThread("phone-link");
        t.start();
        handler = new Handler(t.getLooper());
    }

    // ── what the service says ──

    /** A session is about to start: what it needs of ours is put in place first. */
    void starting(String display) {
        boolean isDesktop = PhoneLinkHost.DESKTOP.equals(display);
        boolean[] in = new boolean[1];
        files.alone(() -> {
            in[0] = files.on() && PhoneLinkHost.linux(ctx).suits() && guest.putInPlace();
            if (isDesktop) guest.dock();
            if (in[0] && PhoneLinkHost.small(ctx)) guest.lookWhose();
        });
        // Left by a window that was there when the app was ended. One that is there now says it again when it shows this desktop.
        if (isDesktop) files.remove(LinkFiles.SCREEN);
        synchronized (this) {
            if (isDesktop) {
                desktop = true;
                desktopSince = SystemClock.elapsedRealtime();
                byItself = in[0];
                // Left in place when the app is killed with the desktop: it is brought back then (LinkSetup.resume).
                if (files.on()) {
                    files.sessionStarts();
                    PhoneLinkJob.watch(ctx, PhoneLinkJob.DESKTOP_MS);
                }
            } else {
                windows = true;
            }
        }
        // After the mark, so that nothing that ends the app in between can lose both.
        if (isDesktop && in[0]) files.alone(guest::hasRun);
        // Before the desktop is there: what Samsung's phones do with an app nobody sees is settled as it starts.
        if (isDesktop) PhoneLinkHost.syncSlowdown(ctx);
        handler.post(this::look);
    }

    /** {@code asked}: by a person, in this app or in Linux's own menu; else it fell over. */
    void ended(String display, boolean asked) {
        boolean isDesktop = PhoneLinkHost.DESKTOP.equals(display);
        synchronized (this) {
            if (isDesktop) {
                // Said before every start as well, when none ran.
                if (!desktop) return;
                desktop = false;
                if (asked) {
                    files.remove(LinkFiles.SESSION);
                    LinkNotice.gone(ctx);
                }
            } else {
                windows = false;
            }
        }
        handler.post(this::look);
        if (!isDesktop) return;
        // Now, and not a while later: Linux's service goes when nothing more is wanted of it.
        if (!asked) new LinkSetup(ctx).back(LinkSetup.FELL);
        PhoneLinkHost.syncSlowdown(ctx);
    }

    /**
     * Now and then, when Android wakes this app by its own clock ({@link PhoneLinkJob}):
     * what waits here waits longer while the phone sleeps.
     */
    static synchronized void lookNow(Context ctx) {
        if (one != null) one.handler.post(one::lookByTheClock);
    }

    /** "Try again", from outside of Linux. */
    static synchronized void retry() {
        if (one != null) one.handler.post(() -> {
            if (one.keeper != null) one.keeper.retry();
        });
    }

    private void lookByTheClock() {
        look();
        if (keeper != null) keeper.nudge();
        guest.cutLog();
        // Nobody can wait for a text while the program that shows it is not there.
        String stands = server == null || !server.hasDesktop() ? LinkNotice.ENDED : files.json(LinkFiles.LINK).optString("state");
        synchronized (this) {
            if (!desktop || !files.on()) return;
        }
        LinkNotice.look(ctx, stands);
    }

    // ── in line with it ──

    /** On the handler's thread, where whatever is thrown would end Linux's whole process. */
    private void look() {
        try {
            bringInLine();
        } catch (RuntimeException e) {
            PhoneLinkHost.warn("the texts while Linux runs", e);
        }
    }

    private void bringInLine() {
        boolean isDesktop, isWindows, autostarts;
        long since;
        synchronized (this) {
            isDesktop = desktop;
            isWindows = windows;
            since = desktopSince;
            autostarts = byItself;
        }
        boolean runs = isDesktop || isWindows;
        if (runs && watch == null) watch = new Watch();
        if (!runs && watch != null) {
            watch.end();
            watch = null;
        }
        boolean on = files.on();
        boolean wanted = runs && on && guest.inPlace();
        if (wanted && server == null) open();
        if (!wanted && server != null) shut();
        if (server != null) server.screen(files.read(LinkFiles.SCREEN));
        if (on || !runs) cleared = false;
        else if (!cleared) clear();
        undock(isDesktop && !on);
        if (!isDesktop) {
            endStarted();
            there = false;
            goneSince = 0;
            startedAgain = 0;
            startedAt = 0;
        } else if (server != null) {
            // Switched on under a desktop that runs: from now on it counts as one to bring back.
            if (!files.has(LinkFiles.SESSION)) {
                files.sessionStarts();
                PhoneLinkJob.watch(ctx, PhoneLinkJob.DESKTOP_MS);
            }
            program(since, autostarts);
        }
    }

    /** The program on the desktop: there, on its way, or started now. */
    private void program(long desktopSince, boolean autostarts) {
        long now = SystemClock.elapsedRealtime();
        boolean open = openWanted();
        if (server.hasDesktop()) {
            if (!there) thereSince = now;
            there = true;
            goneSince = 0;
            if (open && server.show()) files.remove(LinkFiles.OPEN);
            return;
        }
        if (there) {
            there = false;
            goneSince = now;
            if (now - thereSince > RAN_WELL_MS) startedAgain = 0;
        }
        long wait = 0;
        if (startedAt != 0) wait = startedAt + CALL_MS - now;
        else if (goneSince == 0 && autostarts) wait = desktopSince + AUTOSTART_MS - now;
        long pause = open || onlyThingToSee(ctx) ? GONE_MS : pause(startedAgain);
        if (goneSince != 0) wait = Math.max(wait, goneSince + pause - now);
        else if (startedAt != 0) wait = Math.max(wait, startedAt + pause - now);
        if (wait > 0) {
            again(wait);
            return;
        }
        startedAgain++;
        startedAt = now;
        goneSince = 0;
        files.remove(LinkFiles.OPEN);
        endStarted();
        try {
            started = guest.start(!open);
            PhoneLinkHost.step("Messages is started on the desktop that runs");
        } catch (IOException e) {
            PhoneLinkHost.warn("Messages could not be started: " + e.getMessage());
        }
        again(CALL_MS);
    }

    /**
     * Somebody has the screen of a small Linux in front, which is empty without it: that person
     * gets it back at once every time, like one who asks for it.
     */
    static boolean onlyThingToSee(Context ctx) {
        return LinkFiles.of(ctx).has(LinkFiles.SCREEN) && PhoneLinkHost.small(ctx);
    }

    /** How long it stays closed when it has ended, or has not come up, after so many starts from here in a row. */
    static long pause(int starts) {
        return AGAIN_MS[Math.min(starts, AGAIN_MS.length - 1)];
    }

    /** Switched off under a desktop that runs: its dock is to lose our button now, and not only at the next start. */
    private void undock(boolean now) {
        if (!now || !files.has(LinkFiles.UNDOCK)) {
            undocking = null;
        } else if (undocking == null) {
            try {
                undocking = guest.undock();
            } catch (IOException e) {
                PhoneLinkHost.warn("the dock keeps Messages until Linux starts again: " + e.getMessage());
            }
        }
    }

    /** "Open Messages" on the computer, not long ago. */
    private boolean openWanted() {
        if (!files.has(LinkFiles.OPEN)) return false;
        if (System.currentTimeMillis() < files.number(LinkFiles.OPEN)) return true;
        files.remove(LinkFiles.OPEN);
        return false;
    }

    private void again(long ms) {
        handler.removeCallbacks(lookAgain);
        handler.postDelayed(lookAgain, ms);
    }

    private final Runnable lookAgain = this::look;

    // ── the socket ──

    private void open() {
        Door door;
        try {
            door = new Door();
        } catch (IOException e) {
            // Held by a process of ours that is just going, or for good by this app under another of the phone's users.
            if (taken == 0) PhoneLinkHost.warn("no socket for Linux yet: " + e.getMessage());
            again(Math.min(TAKEN_MS << Math.min(taken++, 10), TAKEN_MOST_MS));
            return;
        }
        taken = 0;
        files.remove(LinkFiles.LINK);
        keeper = new LinkKeeper(new LinkPhone(ctx));
        server = new LinkServer(door, keeper, () -> handler.post(this::look));
        keeper.open();
        server.open();
        try {
            guest.socket(SOCKET);
        } catch (IOException e) {
            PhoneLinkHost.warn("the socket's name could not be left in Linux: " + e.getMessage());
        }
        PhoneLinkHost.step("Linux can reach the phone's texts");
    }

    /** Switched off, with Linux running: our program goes, and then the copies of the texts that it keeps there. */
    private void clear() {
        cleared = true;
        PhoneLink.later(() -> {
            guest.endPrograms();
            guest.forgetTexts();
            // A small Linux that stays on the phone has nothing on its screen now, and nothing would
            // come there. One that is taken off it is ended by that.
            if (PhoneLinkHost.small(ctx) && !files.on() && !PhoneLinkHost.linux(ctx).removing) PhoneLinkHost.stopDesktop(ctx);
        });
    }

    private void shut() {
        server.close();
        server = null;
        keeper = null;
        files.remove(LinkFiles.LINK);
        PhoneLinkHost.step("Linux no longer reaches the phone's texts");
    }

    /** The program that was started from here goes with its desktop, if that did not take it along. */
    private void endStarted() {
        if (started != null) started.end();
        started = null;
    }

    private static final class Door implements LinkServer.Door {
        private final LocalServerSocket socket = new LocalServerSocket(SOCKET);

        Door() throws IOException {
        }

        @Override
        public LinkServer.Caller accept() throws IOException {
            LocalSocket s = socket.accept();
            Credentials who = s.getPeerCredentials();
            // Any app on the phone may call a name in that list. Only a program in
            // Linux runs as this app does, and only that one gets an answer.
            if (who == null || who.getUid() != android.os.Process.myUid()) {
                s.close();
                return null;
            }
            return new Caller(s, who.getPid());
        }

        @Override
        public void close() throws IOException {
            try {
                // Closing alone would leave the thread in accept() there for ever.
                Os.shutdown(socket.getFileDescriptor(), OsConstants.SHUT_RDWR);
            } catch (ErrnoException e) {
                PhoneLinkHost.warn("the socket for Linux: " + e.getMessage());
            }
            socket.close();
        }
    }

    /**
     * A program with these variables is on the desktop, and not in a window of its
     * own on Android. Said as ":1" or as ":1.0", which XFCE's session makes of it.
     */
    static boolean isOnDesktop(String environ) {
        for (String e : environ.split("\0")) {
            if (e.startsWith("DISPLAY=")) {
                return PhoneLinkHost.DESKTOP.equals(e.substring("DISPLAY=".length()).replaceFirst("\\.\\d+$", ""));
            }
        }
        return true;
    }

    private static final class Caller implements LinkServer.Caller {
        private final LocalSocket socket;
        private final boolean onDesktop;

        Caller(LocalSocket socket, int pid) {
            this.socket = socket;
            boolean here = true;
            try {
                here = isOnDesktop(new String(Files.readAllBytes(new File("/proc/" + pid + "/environ").toPath()), StandardCharsets.ISO_8859_1));
            } catch (IOException | SecurityException notTold) {
                // the desktop's, mostly
            }
            this.onDesktop = here;
        }

        @Override
        public InputStream in() throws IOException {
            return socket.getInputStream();
        }

        @Override
        public OutputStream out() throws IOException {
            return socket.getOutputStream();
        }

        @Override
        public boolean onDesktop() {
            return onDesktop;
        }

        @Override
        public void close() throws IOException {
            try {
                // Wakes whoever reads or writes here now.
                socket.shutdownInput();
                socket.shutdownOutput();
            } catch (IOException hungUp) {
                // the other side was first
            }
            socket.close();
        }
    }

    // ── what is watched while Linux runs ──

    /** The switch, and all that can bring the helper back. */
    private final class Watch {
        private final FileObserver ours;
        private final FileObserver helper;
        private final ContentObserver debugging;
        private final ContentObserver wireless;
        private final ConnectivityManager net = ctx.getSystemService(ConnectivityManager.class);
        private final ConnectivityManager.NetworkCallback wifi;
        private final long from = SystemClock.elapsedRealtime();

        @SuppressWarnings("deprecation") // the constructor that takes a File is Android 10's
        Watch() {
            files.dir.mkdirs();
            ours = new FileObserver(files.dir.getPath(), FileObserver.MOVED_TO | FileObserver.DELETE) {
                @Override
                public void onEvent(int event, String name) {
                    // The hidden ones are half written.
                    if (name != null && !name.startsWith(".")) handler.post(LinkSession.this::look);
                }
            };
            File key = PhoneLinkHost.helperKey(ctx);
            key.getParentFile().mkdirs();
            helper = new FileObserver(key.getParent(), FileObserver.MOVED_TO | FileObserver.CLOSE_WRITE) {
                @Override
                public void onEvent(int event, String name) {
                    // A new helper has left its key: started by the computer, or by a person's hand. Some time
                    // later it is asked what Android has on its lists, and finishes what the last one could not.
                    if (key.getName().equals(name)) handler.post(() -> {
                        wake();
                        pairLater();
                    });
                }
            };
            debugging = new ContentObserver(handler) {
                @Override
                public void onChange(boolean self) {
                    wake();
                }
            };
            wireless = new ContentObserver(handler) {
                @Override
                public void onChange(boolean self) {
                    // On may be a person's answer to Android's question, or our own doing. Off, it helps nobody,
                    // and that is when an access point that Android does not trust yet can be made good.
                    if (PhoneLinkHost.wirelessOn(ctx)) wake();
                    else pairLater();
                }
            };
            wifi = new ConnectivityManager.NetworkCallback() {
                @Override
                public void onAvailable(Network n) {
                    // Not the one that was there before.
                    boolean anew = SystemClock.elapsedRealtime() - from > FIRST_MS;
                    handler.post(() -> {
                        if (anew) LinkPhone.wifiCame(ctx);
                        if (keeper != null) keeper.wifi();
                    });
                    // A cable had the helper started with no Wi-Fi there, or this is an access point that Android
                    // does not trust yet: now the phone can learn to do it alone here.
                    pairLater();
                }
            };
            ours.startWatching();
            helper.startWatching();
            for (String name : new String[]{Settings.Global.DEVELOPMENT_SETTINGS_ENABLED, Settings.Global.ADB_ENABLED}) {
                ctx.getContentResolver().registerContentObserver(Settings.Global.getUriFor(name), false, debugging);
            }
            ctx.getContentResolver().registerContentObserver(Settings.Global.getUriFor("adb_wifi_enabled"), false, wireless);
            if (net != null) {
                net.registerNetworkCallback(new NetworkRequest.Builder()
                        .addTransportType(NetworkCapabilities.TRANSPORT_WIFI).build(), wifi);
            }
        }

        private void wake() {
            if (keeper != null) keeper.wake();
        }

        /** When it is quiet again: the Wi-Fi may go in its first seconds, and whoever switched something may not be through. */
        private void pairLater() {
            handler.removeCallbacks(pair);
            handler.postDelayed(pair, LinkPhone.SETTLES_MS);
        }

        /** With a helper there, which all of this takes. */
        private final Runnable pair = () -> {
            if (LinkKeeper.READY.equals(files.json(LinkFiles.LINK).optString("state"))) {
                PhoneLink.later(() -> LinkPhone.keepPaired(ctx, false));
            }
        };

        void end() {
            handler.removeCallbacks(pair);
            ours.stopWatching();
            helper.stopWatching();
            ctx.getContentResolver().unregisterContentObserver(debugging);
            ctx.getContentResolver().unregisterContentObserver(wireless);
            if (net != null) net.unregisterNetworkCallback(wifi);
        }
    }
}
