package com.ccrstech.openandroiddex.launcher;

import android.app.Activity;
import android.app.ActivityManager;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.ConnectivityManager;
import android.net.LinkProperties;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.RouteInfo;
import android.net.wifi.WifiInfo;
import android.os.Build;
import android.os.PowerManager;
import android.os.StatFs;
import android.provider.Settings;
import android.telephony.TelephonyManager;

import com.ccrstech.openandroiddex.launcher.phonelink.LinkPort;

import java.io.BufferedReader;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.net.Inet4Address;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.net.SocketTimeoutException;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.MessageDigest;
import java.util.Collections;
import java.util.List;
import java.util.Map;
import java.util.TreeSet;

/**
 * What the texts in Linux ({@code launcher.phonelink}) use of the rest of the
 * launcher, in one place: its Linux, its service and its helper on the phone.
 *
 * <p>Those classes keep to their own package, and most of them are LinuxOnDroid's
 * as well (see {@link PhoneLinkHook}). So nothing of them was opened for the
 * texts; this class stands beside them and passes on what is asked for. It adds
 * nothing they do not know, except what the texts alone need of the helper:
 * a connection that then carries the texts' own lines, and pairing with no one
 * typing a code.
 */
public final class PhoneLinkHost {

    /** The X display of the Linux desktop, and of the session for single windows. */
    public static final String DESKTOP = LinuxAppsLink.DESKTOP;
    public static final String WINDOWS = LinuxAppsLink.WINDOWS;

    /**
     * The distributions the texts are made for, by their ids: this list alone says
     * so. The program in Linux is built for glibc and GTK 3 as Void's desktop has
     * them, and has been tried nowhere else. The first one is what a phone without
     * a Linux gets.
     */
    public static final List<String> DISTROS = Collections.singletonList(LinuxDistro.VOID.id);

    /** What a start of the helper came to, as {@link PhoneHelperStart} says it. */
    public static final String HERE = PhoneHelperStart.READY;
    public static final String NOT_PAIRED = PhoneHelperStart.SETUP;
    public static final String PAIRING_FORGOTTEN = PhoneHelperStart.UNPAIRED;
    public static final String DEBUGGING_OFF = PhoneHelperStart.DEV_OFF;
    public static final String CANNOT_SWITCH = PhoneHelperStart.WIRELESS_OFF;
    public static final String NO_WIFI = PhoneHelperStart.WIFI;
    public static final String PHONE_ASKS = PhoneHelperStart.ASK;
    public static final String TOO_OLD = PhoneHelperStart.PC;
    public static final String FAILED = PhoneHelperStart.FAILED;

    private PhoneLinkHost() {
    }

    // ── the log ──

    public static void step(String words) {
        DexLog.step("link", words);
    }

    public static void warn(String words) {
        DexLog.warn("link", words);
    }

    public static void warn(String words, Throwable t) {
        DexLog.warn("link", words, t);
    }

    // ── the phone ──

    /** This is a phone, or a tablet with one in it: it has a place for a SIM. */
    public static boolean hasPhone(Context ctx) {
        return ctx.getPackageManager().hasSystemFeature(PackageManager.FEATURE_TELEPHONY);
    }

    /** The app runs with a 64-bit processor's code: what this launcher's Linux needs. */
    public static boolean processorFits(Context ctx) {
        return Linux.abiSupported(ctx);
    }

    /** The processor this app runs on, as Linux calls it: what our program for Linux is built for, one each. */
    public static String processor() {
        switch (Linux.primaryAbi()) {
            case "arm64-v8a": return "aarch64";
            case "x86_64": return "x86_64";
            default: return "armv7l";
        }
    }

    /** SIM cards that are in and work, or are waiting for their PIN; -1 when the phone does not say. */
    @SuppressWarnings("deprecation")
    public static int sims(Context ctx) {
        TelephonyManager tm = ctx.getSystemService(TelephonyManager.class);
        if (tm == null) return 0;
        try {
            int slots = Build.VERSION.SDK_INT >= 30 ? tm.getActiveModemCount() : tm.getPhoneCount();
            int n = 0;
            for (int i = 0; i < slots; i++) {
                int s = tm.getSimState(i);
                if (s != TelephonyManager.SIM_STATE_ABSENT && s != TelephonyManager.SIM_STATE_UNKNOWN) n++;
            }
            return n;
        } catch (RuntimeException e) {
            return -1;
        }
    }

    /** The phone is on a network, whatever comes through there. */
    public static boolean onANetwork(Context ctx) {
        ConnectivityManager cm = ctx.getSystemService(ConnectivityManager.class);
        try {
            return cm == null || cm.getActiveNetwork() != null;
        } catch (RuntimeException e) {
            return true;
        }
    }

    /** The phone reaches the internet, as Android's own check found. */
    public static boolean online(Context ctx) {
        ConnectivityManager cm = ctx.getSystemService(ConnectivityManager.class);
        if (cm == null) return true;
        try {
            Network n = cm.getActiveNetwork();
            NetworkCapabilities c = n == null ? null : cm.getNetworkCapabilities(n);
            return c != null && c.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                    && c.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED);
        } catch (RuntimeException e) {
            return true;
        }
    }

    /**
     * All the phone has now is a network that costs by the megabyte, or has only so
     * many: mobile data, or a Wi-Fi that says the same of itself, like another phone's.
     */
    public static boolean metered(Context ctx) {
        ConnectivityManager cm = ctx.getSystemService(ConnectivityManager.class);
        try {
            return cm != null && cm.getActiveNetwork() != null && cm.isActiveNetworkMetered();
        } catch (RuntimeException e) {
            return false;
        }
    }

    /**
     * Android may start this app by itself, after a restart or when it was closed.
     * Xiaomi's phones have a switch for that, and it is off until a person turns it on.
     */
    public static boolean autostart(Context ctx) {
        return !Boolean.FALSE.equals(PhoneRemote.xiaomiAutostart(ctx));
    }

    // ── its Linux ──

    /** What is on the phone of a Linux now, from its files: cheap, for a computer that asks every second. */
    public static final class LinuxNow {
        /** The distribution chosen, by its id; null while none is. */
        public String distro;
        /** Chosen without a desktop: there is no place in it for a window of ours. */
        public boolean headless;
        /**
         * It is to be a small one, with Messages alone on its screen, or would be if it were
         * set up now. A Linux with a desktop that is there already is not, and stays as it is.
         */
        public boolean small;
        /** A desktop is wanted in a small one that is there: a person has asked for it on the phone. */
        public boolean growing;
        /** It is being uninstalled, or an uninstall was cut off. */
        public boolean removing;
        /** A person took it off this phone, and nothing brings it back by itself. */
        public boolean uninstalled;
        /** state.env: none, ready, error, or one of the setup's phases ({@link #settingUp}). */
        public String phase;
        public String msg;
        public String step;
        public int pct;
        /** The phase is one of a setup on its way, whether or not a process is at it. */
        public boolean settingUp;
        /** The service that sets Linux up and runs it is there, in its process. */
        public boolean atWork;
        /** The distribution's files have been unpacked: from here on there is something of value in it. */
        public boolean unpacked;
        /** The packages of its screen are in, those of the desktop or the few of a small one: most of what a setup brings. */
        public boolean desktopIn;
        /** The desktop is up. */
        public boolean desktopUp;
        /** Room on the phone, in bytes. */
        public long freeBytes;
        /** What a setup of Void still has to fetch from the internet, in MB. */
        public int loadMb;

        public boolean ready() {
            return "ready".equals(phase);
        }

        /** One the texts are made for. */
        public boolean suits() {
            return distro != null && DISTROS.contains(distro) && !headless;
        }

        /**
         * The room a setup needs from here on, in bytes, when it has come to
         * {@code pct}, with what Android itself wants free. With a desktop, as
         * measured on a DOOGEE N55 on 2026-12-26: 1,870 MB at its fullest, when the
         * packages it has fetched lie there beside what came out of them, and
         * 1,540 MB in the end. A small one is at its fullest while the image is
         * unpacked. What comes after that is about 110 MB, and 56 MB of packages
         * beside it.
         */
        public long need(int pct) {
            long spare = Linux.HEADROOM_MB * 1_000_000L;
            if (desktopIn) return spare;
            if (!unpacked) return spare + (small ? Linux.SMALL_PEAK_MB : 1_870) * 1_000_000L;
            long screen = (small ? 180 : 1_500) * 1_000_000L;
            return spare + screen * (DESKTOP_IN - Math.max(DESKTOP_FROM, Math.min(DESKTOP_IN, pct))) / (DESKTOP_IN - DESKTOP_FROM);
        }
    }

    /** Where the setup's own bar stands while Void is brought up to date, while the packages of its screen come in, and after that. */
    private static final int UPDATE_FROM = 35;
    private static final int DESKTOP_FROM = 45;
    private static final int DESKTOP_IN = 85;

    /**
     * The bar for the computer. The setup's own stands at one number for most of
     * its time, while hundreds of packages are fetched, unpacked and set up, and
     * counts them beside it. That count moves ours on to where the other one goes next.
     */
    private static int bar(Linux.Status st) {
        int next = st.pct == UPDATE_FROM ? DESKTOP_FROM : st.pct == DESKTOP_FROM ? DESKTOP_IN : st.pct;
        return st.pct + (next - st.pct) * Math.max(0, Math.min(100, st.stepPct)) / 100;
    }

    /** What there is to fetch, in MB, as it was on 2026-12-26: the image, what brings it up to date, and the desktop. */
    private static final int IMAGE_MB = 46;
    private static final int UPDATE_MB = 62;
    private static final int DESKTOP_MB = 248;
    /** ...or, for a small Linux: the list of packages with the program that fetches them, and the few its screen needs. */
    private static final int LIST_MB = 14;
    private static final int SCREEN_MB = 43;
    /** All of it for a phone that has no Linux yet. */
    public static final int SMALL_LOAD_MB = IMAGE_MB + LIST_MB + SCREEN_MB;

    /** What is still to be fetched, in MB. Of the count above a third is the fetching. */
    private static int loadMb(Linux.Status st, boolean unpacked, boolean small) {
        int fetched = Math.max(0, Math.min(100, st.stepPct * 3));
        int update = small ? LIST_MB : UPDATE_MB;
        int screen = small ? SCREEN_MB : DESKTOP_MB;
        if (!unpacked) {
            int image = "pushing".equals(st.phase) ? Math.min(IMAGE_MB, IMAGE_MB * Math.max(0, st.pct) / 25) : 0;
            return IMAGE_MB - image + update + screen;
        }
        if (st.pct < DESKTOP_FROM) return screen + update - (st.pct == UPDATE_FROM ? update * fetched / 100 : 0);
        return st.pct > DESKTOP_FROM ? 0 : screen - screen * fetched / 100;
    }

    public static LinuxNow linux(Context ctx) {
        LinuxNow n = new LinuxNow();
        n.removing = Linux.isRemoving(ctx);
        n.uninstalled = Linux.isUninstalled(ctx);
        LinuxDistro d = Linux.needsAppChoice(ctx) || n.uninstalled ? null : LinuxDistro.selected(ctx);
        n.distro = d == null ? null : d.id;
        n.headless = d != null && Linux.headless(ctx);
        n.small = d == null || Linux.small(ctx);
        n.growing = d != null && Linux.builtSmall(ctx) && !n.small;
        Linux.Status st = Linux.readStatus(ctx);
        n.phase = st.phase;
        n.msg = st.msg;
        n.step = st.step;
        n.pct = bar(st);
        n.settingUp = Linux.isInstallPhase(st.phase);
        n.atWork = serviceRuns(ctx);
        n.unpacked = d != null && !Linux.needsExtraction(Linux.root(ctx));
        n.desktopIn = n.unpacked && new File(Linux.root(ctx), ".stamp-desktop").exists() && !n.growing;
        // ":linux" knows its own; everyone else asks the lock it holds, which is
        // what tells a running desktop from what a killed one left behind.
        n.desktopUp = inLinuxProcess() ? LinuxService.runtimeAlive()
                : Boolean.TRUE.equals(Linux.desktopRunning(ctx, st));
        n.freeBytes = new StatFs(ctx.getFilesDir().getPath()).getAvailableBytes();
        n.loadMb = n.ready() || n.desktopIn || d != null && !n.suits() ? 0 : loadMb(st, n.unpacked, n.small);
        return n;
    }

    /**
     * LinuxService was started and is there. Its process alone does not say so: a
     * helper that hands over its key starts that one too (PhoneHelperDoor), and so
     * does our job, and then nobody in it is at any setup.
     */
    @SuppressWarnings("deprecation") // gone for the services of others only
    private static boolean serviceRuns(Context ctx) {
        ActivityManager am = ctx.getSystemService(ActivityManager.class);
        if (am == null) return false;
        for (ActivityManager.RunningServiceInfo s : am.getRunningServices(Integer.MAX_VALUE)) {
            if (LinuxService.class.getName().equals(s.service.getClassName())) {
                return s.started && s.pid != 0 && s.restarting == 0;
            }
        }
        return false;
    }

    /** This process is ":linux", which sets Linux up, runs it, and is where the texts pass through. */
    public static boolean inLinuxProcess() {
        return processName().endsWith(":linux");
    }

    private static volatile String process;

    private static String processName() {
        String p = process;
        if (p != null) return p;
        if (Build.VERSION.SDK_INT >= 28) {
            p = String.valueOf(android.app.Application.getProcessName());
        } else {
            // Android 8 tells it to those who read it for themselves.
            p = Linux.readFile(new File("/proc/self/cmdline")).split("\0", 2)[0].trim();
        }
        process = p;
        return p;
    }

    public static File root(Context ctx) {
        return Linux.root(ctx);
    }

    /**
     * Linux is there as a small one: what starts in it is Messages, alone on its
     * screen, and no desktop. Asked of what the last setup left, as the script that
     * starts the session does, and not of what is wanted now.
     */
    public static boolean small(Context ctx) {
        return Linux.builtSmall(ctx);
    }

    /** The setup's own transcript, read for why it failed. */
    public static File setupLog(Context ctx) {
        return new File(Linux.root(ctx), "setup.log");
    }

    /** An uninstall that was asked for goes on, if it was cut off. False when Android refused. */
    public static boolean finishRemoval(Context ctx) {
        return LinuxService.finishRemoval(ctx);
    }

    /** The mark of an uninstall goes: a new Linux has been asked for. */
    public static void forgetUninstall(Context ctx) {
        Linux.clearSelection(ctx);
        Linux.setUninstalled(ctx, false);
    }

    /** ...and is put back, for a phone that is to be as it was found. */
    public static void markUninstalled(Context ctx) {
        Linux.setUninstalled(ctx, true);
    }

    /**
     * A small Void, if nothing has been chosen on this phone: its screen is for
     * Messages alone. Whoever wants more of it adds the desktop later, on the phone.
     */
    public static boolean chooseVoid(Context ctx) {
        return Linux.needsAppChoice(ctx) && Linux.selectSmall(ctx);
    }

    /** There is a setup run to make: a first one, one that did not finish, or one a new build brings. */
    public static boolean needsSetup(Context ctx) {
        return Linux.needsProvision(ctx);
    }

    /** Starts the setup, or goes on with it. False when Android refused the start of the service. */
    public static boolean setUp(Context ctx) {
        return LinuxService.resumeInstall(ctx);
    }

    /**
     * Ends the run of the setup that this process has at work, with everything it
     * runs. LinuxService takes that for a run killed from outside, and begins the
     * next one where this one was.
     */
    public static void endSetupRun(Context ctx) {
        LinuxService.stopSetup(Linux.root(ctx));
    }

    /** Linux is reached from computers of this person's (Remote access): it is there for more than Messages. */
    public static boolean reachedFromOutside(Context ctx) {
        return LinuxRemote.isEnabled(ctx);
    }

    /** Takes Linux off the phone. */
    public static void uninstall(Context ctx) {
        LinuxService.uninstall(ctx);
    }

    /** The desktop, at the size it last had, with no window and no sound. False when Android refused. */
    public static boolean startDesktop(Context ctx) {
        return LinuxService.bootStart(ctx);
    }

    /**
     * ...and its end, with everything on it. It counts as a person's wish: nothing
     * brings it back. Only in ":linux", where the service that is told runs already:
     * Android refuses that to nobody, while a start as an app nobody looks at makes
     * one, which is what {@code LinuxService.stop} is, may be refused.
     */
    public static void stopDesktop(Context ctx) {
        try {
            ctx.startService(new Intent(ctx, LinuxService.class).setAction(LinuxService.ACTION_STOP));
        } catch (RuntimeException e) {
            warn("the empty screen of Linux could not be closed", e);
        }
    }

    /** The window that shows Linux on the phone, and starts it when it does not run. */
    public static Intent linuxWindow(Context ctx) {
        return new Intent(ctx, LinuxAppActivity.class);
    }

    /** The language a person has chosen for this app, for a window of ours. */
    public static Context inItsLanguage(Context base) {
        return DexLocale.wrap(base);
    }

    /** That window now, for an icon on the phone. When it cannot be opened, the phone says why. */
    public static void showLinux(Activity from) {
        LinuxAppActivity.openWindow(from, null, null);
    }

    /** Why there is no desktop to start now, for the log; null when there is one. */
    public static String noDesktop(Context ctx) {
        return LinuxBoot.noDesktop(ctx);
    }

    /**
     * Samsung's slowdown of apps in the background, as the app wants it now: off
     * while Linux is kept running with no window ({@link SamsungSlowdown}).
     */
    public static void syncSlowdown(Context ctx) {
        SamsungSlowdown.sync(ctx, LinuxRemote.tunnelOn(ctx) && LinuxRemote.available(ctx)
                || LinuxHeadless.wanted(ctx) || PhoneLinkHook.unattended(ctx));
    }

    // ── one program more in a session that runs ──

    /** Where linux-app.sh looks for what it is to run. */
    public static File requests(Context ctx) {
        return LinuxAppsService.requests(ctx);
    }

    /**
     * linux-app.sh, which runs one program in a proot of its own, put in place
     * and started for the request {@code id} ({@code id.run} in {@link #requests}).
     */
    public static Process runInGuest(Context ctx, String id, File log) throws IOException {
        File script = Linux.appScript(ctx);
        File tmp = new File(script.getPath() + ".tmp");
        try (InputStream in = ctx.getAssets().open("linux/linux-app.sh"); OutputStream out = new FileOutputStream(tmp)) {
            byte[] buf = new byte[1 << 14];
            int n;
            while ((n = in.read(buf)) > 0) out.write(buf, 0, n);
        }
        if (!tmp.setExecutable(true, true) || !tmp.renameTo(script)) throw new IOException("cannot replace " + script.getName());
        ProcessBuilder pb = new ProcessBuilder("/system/bin/sh", script.getAbsolutePath(), id);
        pb.directory(Linux.root(ctx));
        Map<String, String> env = pb.environment();
        env.putAll(Linux.scriptEnv(ctx));
        pb.redirectErrorStream(true);
        pb.redirectOutput(ProcessBuilder.Redirect.appendTo(log));
        return pb.start();
    }

    // ── the helper on the phone ──

    /** The file its port and key are in; written anew by every helper that starts by itself. */
    public static File helperKey(Context ctx) {
        return PhoneHelperLink.keyFile(ctx);
    }

    /** A helper answers now. A few milliseconds; not on the main thread. */
    public static boolean helperHere(Context ctx) {
        return PhoneHelperLink.present(ctx);
    }

    /** One question and its answer; null when no helper is there or it said nothing in time. */
    public static String ask(Context ctx, String line, long ms) {
        String said = PhoneHelperLink.askOnce(ctx, line, ms);
        return PhoneHelperLink.NO_ANSWER.equals(said) ? null : said;
    }

    /**
     * A connection to the helper that carries lines of the caller's from here on:
     * the handshake both sides prove their key in, and nothing said yet. null
     * when no helper of this app answers.
     *
     * <p>The reader of the handshake is thrown away. Nothing can be lost in it:
     * the helper says nothing after its "ok" until it is asked.
     */
    public static Socket connect(Context ctx) {
        String[] k = PhoneHelperLink.key(ctx);
        // A phone that has just started, or is short of everything, may keep the helper from
        // answering in time. That is no reason yet to say that there is none.
        for (int tries = 0; k != null && tries < 3; tries++) {
            Socket s = new Socket();
            try {
                s.connect(new InetSocketAddress(InetAddress.getLoopbackAddress(), Integer.parseInt(k[0])), 1000);
                s.setTcpNoDelay(true);
                BufferedReader in = new BufferedReader(new InputStreamReader(s.getInputStream(), StandardCharsets.UTF_8));
                String[] ok = PhoneHelperLink.handshake(s, in, k[1].getBytes(StandardCharsets.UTF_8));
                if (String.valueOf(PhoneHelper.PROTOCOL).equals(ok[2])) return s;
                // One from another build of the app, which an update leaves running: today's takes its place.
                quit(s);
                return null;
            } catch (SocketTimeoutException slow) {
                close(s);
            } catch (IOException | RuntimeException nobodyThere) {
                close(s);
                return null;
            }
        }
        return null;
    }

    /**
     * When this version of the app came, if the helper that runs is older: it is no
     * process of the app's, so an update leaves it running with what it could do
     * then. 0 when it is today's, or when there is no telling. It has given its key
     * to the app as it started, and that file is as old as it is.
     */
    public static long helperOlderThan(Context ctx) {
        try {
            long updated = ctx.getPackageManager().getPackageInfo(ctx.getPackageName(), 0).lastUpdateTime;
            long key = helperKey(ctx).lastModified();
            return key != 0 && key < updated ? updated : 0;
        } catch (PackageManager.NameNotFoundException never) {
            return 0;
        }
    }

    /** Ends the helper, if one is there, and throws away the key to it. */
    public static void sendHelperAway(Context ctx) {
        File key = helperKey(ctx);
        long from = key.lastModified();
        Socket s = connect(ctx);
        if (s == null) return;
        quit(s);
        // Not the key of a new one, which a computer may have started just now.
        if (key.lastModified() == from) key.delete();
    }

    /** Tells the helper on this connection to go, and lets go of it. */
    public static void quit(Socket s) {
        try {
            s.getOutputStream().write("quit\n".getBytes(StandardCharsets.UTF_8));
            s.getOutputStream().flush();
        } catch (IOException ignored) {
            // gone by itself
        }
        close(s);
    }

    public static void close(Socket s) {
        try {
            s.close();
        } catch (IOException ignored) {
            // nothing left to close
        }
    }

    /** The phone can start its helper by itself: Android 11 and newer, and paired. */
    public static boolean paired(Context ctx) {
        return PhoneHelperStart.supported() && PhoneHelperStart.paired(ctx);
    }

    public static boolean canPair() {
        return PhoneHelperStart.supported();
    }

    /** ...and Wireless debugging is on when it has to: by this app, or because it always is. */
    public static boolean canStartHelper(Context ctx) {
        return paired(ctx) && (PhoneHelperStart.canSwitch(ctx) || wirelessOn(ctx));
    }

    /** This app may switch Wireless debugging: its helper gives it that right, and a computer may take it back. */
    public static boolean canSwitch(Context ctx) {
        return PhoneHelperStart.canSwitch(ctx);
    }

    public static boolean onWifi(Context ctx) {
        return PhoneHelperStart.wifiNetwork(ctx) >= 0;
    }

    /** Wireless debugging is switched on now, by whomever; false where Android does not say. */
    public static boolean wirelessOn(Context ctx) {
        return Boolean.TRUE.equals(PhoneHelperStart.wirelessOn(ctx));
    }

    /** PhoneHelperStart's own files for a switch-off that is due: the mark that the app switched it on, and the time. */
    private static final String SWITCHED_ON = "switched-on";
    private static final String SWITCH_OFF_AT = "switch-off-at";
    private static final String WIRELESS = "adb_wifi_enabled";
    /** A start or a pairing is done by then. */
    private static final long MOMENT_MS = 2 * 60_000;
    /**
     * Never off again sooner than this after it was switched on. A computer that
     * knows this phone connects by itself as soon as it hears of it, and one of
     * those has lost its whole adb, and with it every window it had open, when it
     * was cut off in the middle of that (adb 37.0.3 on Windows, 2026-12-26).
     */
    private static final long LEAST_MS = 30_000;
    /** Android's question may stand on the screen for days; this long the switch waits for its answer. PhoneHelperStart takes no more than ten minutes. */
    private static final long ANSWER_MS = 9 * 60_000;

    /**
     * Wireless debugging is about to be switched on for this app, by the helper,
     * which may not live to switch it off again; nor may this process. So it is
     * written down first that it is to be off in two minutes, where
     * PhoneHelperStart keeps that about its own starts: it sets an alarm for it, and
     * looks again when the app comes back from a forced stop, an update or a restart.
     * Also where this app may not switch it itself: then the next helper is asked to
     * ({@link #wirelessOffByHelper}). False when it is on already: then it is somebody
     * else's, and stays.
     */
    public static boolean wirelessForAMoment(Context ctx) {
        if (wirelessOn(ctx)) return false;
        // One from the last time, which nobody has cleared away yet, would say that it is on since then.
        new File(PhoneHelperStart.dir(ctx), SWITCHED_ON).delete();
        wirelessUntil(ctx, MOMENT_MS);
        return true;
    }

    /** Wireless debugging is on because this app wanted it on, and nobody has switched it off yet. */
    public static boolean wirelessOnLoan(Context ctx) {
        return new File(PhoneHelperStart.dir(ctx), SWITCHED_ON).isFile();
    }

    /**
     * ...and it is on at this moment: for the phone itself, and not for a computer.
     * One that was paired with this phone over Wi-Fi before finds it there all the
     * same, and is to leave it alone.
     */
    public static boolean wirelessForUsAlone(Context ctx) {
        return wirelessOnLoan(ctx) && !Boolean.FALSE.equals(PhoneHelperStart.wirelessOn(ctx));
    }

    /**
     * That moment is over: off, if the helper has not done it, and nothing to
     * remember any more. Soon and not now while it has been on for less than
     * {@link #LEAST_MS}: PhoneHelperStart does it then, as it does its own.
     */
    public static void wirelessOff(Context ctx) {
        long left = leastLeft(ctx);
        if (wirelessOn(ctx) && left > 0) {
            wirelessUntil(ctx, left);
            awakeUntilOff(ctx, left + 5_000);
        } else {
            wirelessOffNow(ctx);
        }
    }

    private static PowerManager.WakeLock untilOff;

    /**
     * Nothing of that switch-off wakes a phone that has gone to sleep, and it would
     * stay on until something else does. So the phone does not sleep before it is off:
     * half a minute, a few times a week.
     */
    private static synchronized void awakeUntilOff(Context ctx, long ms) {
        PowerManager power = ctx.getSystemService(PowerManager.class);
        if (power == null) return;
        if (untilOff != null && untilOff.isHeld()) untilOff.release();
        // Kept here: Android lets go of one that nobody holds on to.
        untilOff = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "OpenAndroidDeX:texts-off");
        untilOff.setReferenceCounted(false);
        untilOff.acquire(ms);
    }

    /** How much of {@link #LEAST_MS} is still to go, in ms; not above 0 when it is over. */
    private static long leastLeft(Context ctx) {
        long since = System.currentTimeMillis() - new File(PhoneHelperStart.dir(ctx), SWITCHED_ON).lastModified();
        // On since a time to come: the clock was set back.
        return since < 0 ? 0 : LEAST_MS - since;
    }

    /**
     * The same by the helper's hand, where this app may no longer do it: a computer
     * that leaves takes back the right it had given for that. False when it is still
     * on, or has not been on for long enough.
     */
    public static boolean wirelessOffByHelper(Context ctx) {
        if (!wirelessOnLoan(ctx)) return true;
        if (wirelessOn(ctx) && !PhoneHelperStart.canSwitch(ctx) && leastLeft(ctx) <= 0) {
            String said = ask(ctx, "wireless-off", 5000);
            step("Wireless debugging off, by the helper: " + (said == null ? "no answer" : said.startsWith("error unknown") ? "it does not know how" : said));
        }
        if (wirelessOn(ctx)) return false;
        new File(PhoneHelperStart.dir(ctx), SWITCHED_ON).delete();
        return true;
    }

    /**
     * Android waits for a person's answer, so Wireless debugging does not run,
     * whatever its switch says, and nobody is on it. Its question comes only when
     * that is switched on, so it goes off first.
     */
    public static void letAndroidAskAgain(Context ctx) {
        wirelessOffNow(ctx);
        sleep(1000);
    }

    private static void wirelessOffNow(Context ctx) {
        try {
            if (wirelessOn(ctx) && canSwitch(ctx)) Settings.Global.putInt(ctx.getContentResolver(), WIRELESS, 0);
        } catch (SecurityException e) {
            warn("Wireless debugging was not switched off again: " + e.getMessage());
        }
        // Still on for whatever reason: the alarm tries it again.
        if (!wirelessOn(ctx)) new File(PhoneHelperStart.dir(ctx), SWITCHED_ON).delete();
    }

    /**
     * Switched on by this app, for an answer to come or for a start that is made:
     * off {@code ms} from now, whatever becomes of this process.
     */
    private static void wirelessUntil(Context ctx, long ms) {
        File dir = PhoneHelperStart.dir(ctx);
        long now = System.currentTimeMillis();
        try {
            write(new File(dir, SWITCH_OFF_AT), now + ms);
            // How old this one is says since when it is on.
            if (!new File(dir, SWITCHED_ON).isFile()) write(new File(dir, SWITCHED_ON), now);
        } catch (IOException e) {
            warn("the switch-off of Wireless debugging could not be written down: " + e.getMessage());
        }
        PhoneHelperStart.resume(ctx);
    }

    private static void write(File f, long number) throws IOException {
        // On a phone that never paired, the folder is not there yet.
        f.getParentFile().mkdirs();
        try (OutputStream out = new FileOutputStream(f)) {
            out.write(String.valueOf(number).getBytes(StandardCharsets.UTF_8));
        }
    }

    /** When this app was paired with the phone last (the wall clock, ms). */
    public static long pairedAt(Context ctx) {
        return new File(PhoneHelperStart.dir(ctx), "paired").lastModified();
    }

    /** How long Android keeps a key on its list after that, in ms; 0 for ever. A switch in the developer options says so. */
    public static long keyLives(Context ctx) {
        long week = 7 * 24 * 60 * 60_000L;
        try {
            return Settings.Global.getLong(ctx.getContentResolver(), "adb_allowed_connection_time", week);
        } catch (SecurityException notTold) {
            return week;
        }
    }

    /**
     * The developer options are on, and USB debugging with them, or Wireless
     * debugging by the person's own hand. With neither, adb would run for as long as
     * Wireless debugging is on for a start, which is two minutes, and the helper
     * would go with it.
     */
    public static boolean debuggingOn(Context ctx) {
        try {
            return PhoneHelperStart.devOptionsOn(ctx)
                    && (Settings.Global.getInt(ctx.getContentResolver(), Settings.Global.ADB_ENABLED, 0) != 0
                    || wirelessOn(ctx));
        } catch (SecurityException notTold) {
            return true;
        }
    }

    /** Where Wireless debugging listens on this phone; the tests have no Wi-Fi to look in. */
    interface Port {
        /** 0: nowhere, for {@code ms}. */
        int find(Context ctx, long ms);
    }

    static Port port = LinkPort::find;
    /** As long as this it is looked for after a switch-on; it takes a second when all is well. */
    private static final long FIND_MS = 20_000;
    private static final long FIND_AGAIN_MS = 4_000;

    /** The Wi-Fi the phone is on, as far as an app can tell it from others. */
    public static final class Wifi {
        /** The network, by what it says of itself. */
        public final String network;
        /**
         * The channel, in MHz, on which the phone talks to one of its access points.
         * It is the most that an app hears of which one that is. 0 up to Android 11.
         */
        public final int channel;

        public Wifi(String network, int channel) {
            this.network = network;
            this.channel = channel;
        }
    }

    /**
     * That Wi-Fi; null with none. Its name is Android's to know: an app hears it only
     * with the right to know where the phone is. Two networks that look the same
     * count as one, and what that costs is a question of Android's at a wrong time.
     */
    public static Wifi wifi(Context ctx) {
        ConnectivityManager cm = ctx.getSystemService(ConnectivityManager.class);
        if (cm == null) return null;
        try {
            for (Network n : cm.getAllNetworks()) {
                NetworkCapabilities c = cm.getNetworkCapabilities(n);
                // A VPN over Wi-Fi counts as Wi-Fi too, and looks the same in every one of them.
                if (c == null || !c.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)
                        || c.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) continue;
                TreeSet<String> all = new TreeSet<>();
                LinkProperties p = cm.getLinkProperties(n);
                if (p != null) {
                    all.add("domains " + p.getDomains());
                    for (RouteInfo r : p.getRoutes()) {
                        // The newer kind of address is told later than the older one, so it would change the answer.
                        if (r.isDefaultRoute() && r.getGateway() instanceof Inet4Address) all.add(r.getGateway().getHostAddress());
                    }
                }
                byte[] sum = MessageDigest.getInstance("SHA-256").digest(all.toString().getBytes(StandardCharsets.UTF_8));
                Object info = Build.VERSION.SDK_INT < 29 ? null : c.getTransportInfo();
                return new Wifi(String.format("%016x", ByteBuffer.wrap(sum).getLong()),
                        info instanceof WifiInfo ? ((WifiInfo) info).getFrequency() : 0);
            }
        } catch (GeneralSecurityException | RuntimeException e) {
            warn("which Wi-Fi this is: " + e);
        }
        return null;
    }

    /**
     * Wireless debugging really runs. The switch says so up to Android 16. After
     * that it may be on while Android still waits for an answer about this Wi-Fi,
     * and off when the answer came late, so there it is looked for.
     */
    public static boolean wirelessRuns(Context ctx) {
        return Build.VERSION.SDK_INT < 36 ? wirelessOn(ctx) : port.find(ctx, FIND_AGAIN_MS) > 0;
    }

    /** A person has said yes to Android's question, and it was for this app that it was put: off again in a moment. */
    public static void wirelessIsOurs(Context ctx) {
        if (!PhoneHelperStart.canSwitch(ctx)) return;
        // It runs since that yes at the earliest, and not since the question.
        new File(PhoneHelperStart.dir(ctx), SWITCHED_ON).delete();
        wirelessUntil(ctx, MOMENT_MS);
        // A late yes runs with the switch still off on the newest Android, and then switching it off would do nothing.
        if (!wirelessOn(ctx)) Settings.Global.putInt(ctx.getContentResolver(), WIRELESS, 1);
    }

    /** Wireless debugging's switch on, for a start: null, or one of the words above. */
    private static String switchOn(Context ctx) {
        if (!PhoneHelperStart.devOptionsOn(ctx)) return DEBUGGING_OFF;
        if (!PhoneHelperStart.canSwitch(ctx)) return CANNOT_SWITCH;
        if (!onWifi(ctx)) return NO_WIFI;
        wirelessForAMoment(ctx);
        try {
            Settings.Global.putInt(ctx.getContentResolver(), WIRELESS, 1);
        } catch (SecurityException e) {
            return CANNOT_SWITCH;
        }
        step("switched Wireless debugging on for the phone's helper");
        return null;
    }

    /**
     * The switch is on, by us ({@code byUs}: {@code justNow} or since an earlier try)
     * or by the person: null once Wireless debugging runs, and the port it runs at is
     * written down where PhoneHelperStart looks first. Else one of the words above.
     */
    private static String found(Context ctx, boolean byUs, boolean justNow) {
        long until = System.currentTimeMillis() + FIND_MS;
        for (boolean first = true; first || System.currentTimeMillis() < until; first = false) {
            int at = port.find(ctx, FIND_AGAIN_MS / 2);
            if (at > 0) {
                try {
                    write(new File(PhoneHelperStart.dir(ctx), "port"), at);
                } catch (IOException e) {
                    warn("Wireless debugging's port could not be written down: " + e.getMessage());
                }
                return null;
            }
            if (Thread.interrupted()) return FAILED;
            if (wirelessOn(ctx)) continue;
            // Up to Android 16 the switch goes back by itself, at once, when Android asks a person first.
            if (justNow && first) return PHONE_ASKS;
            // Later it goes back with the Wi-Fi: gone, or handed on to another access point.
            failure = "Wireless debugging went off again";
            return FAILED;
        }
        // On newer ones the switch stays on while Android asks, and what it is for does not come up.
        if (byUs && Build.VERSION.SDK_INT >= 36) return PHONE_ASKS;
        failure = "Wireless debugging does not answer on this phone";
        return FAILED;
    }

    /** Held while something goes on that must not stand still half way, and let go of by {@link #close}. */
    public interface Awake extends AutoCloseable {
        @Override
        void close();
    }

    /**
     * The phone stays awake, for two minutes at most. A start of the helper has to be
     * through in some seconds: one that falls asleep in the middle with the phone
     * wakes up past all its limits, and has failed.
     */
    public static Awake awake(Context ctx) {
        PowerManager power = ctx.getSystemService(PowerManager.class);
        if (power == null) return () -> { };
        PowerManager.WakeLock lock = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "OpenAndroidDeX:texts");
        lock.setReferenceCounted(false);
        lock.acquire(MOMENT_MS);
        return () -> {
            if (lock.isHeld()) lock.release();
        };
    }

    private static boolean sleep(long ms) {
        try {
            Thread.sleep(ms);
            return true;
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            return false;
        }
    }

    /** What a start of the helper came to. */
    public static final class Start {
        /** One of the words above, HERE when the helper answers. */
        public final String said;
        /** Wireless debugging ran, whatever came of it then: on this Wi-Fi it may. */
        public final boolean ran;
        /** This app had switched it on for this start, and not a person, or an earlier start. */
        public final boolean bySwitch;

        public Start(String said, boolean ran, boolean bySwitch) {
            this.said = said;
            this.ran = ran;
            this.bySwitch = bySwitch;
        }
    }

    /**
     * Has the phone start its helper through its own Wireless debugging and waits
     * for what comes of it, {@code ms} at most once that is on. This may bring
     * Android's question about the Wi-Fi onto the screen (PHONE_ASKS), so the caller
     * has thought about that. Never on the main thread.
     */
    public static Start startHelper(Context ctx, long ms) {
        boolean bySwitch = !wirelessOn(ctx);
        String no = !PhoneHelperStart.supported() ? TOO_OLD : !PhoneHelperStart.paired(ctx) ? NOT_PAIRED
                : helperHere(ctx) ? HERE : wirelessUp(ctx, bySwitch);
        return no != null ? new Start(no, false, bySwitch) : new Start(startOverWireless(ctx, ms), true, bySwitch);
    }

    /** Wireless debugging on, by a switch or as it is, and found: null, or one of the words above. */
    private static String wirelessUp(Context ctx, boolean bySwitch) {
        failure = null;
        boolean byUs = bySwitch || wirelessOnLoan(ctx);
        // Still on since the last try: not off in the middle of this one.
        if (!bySwitch && byUs) wirelessUntil(ctx, MOMENT_MS);
        String no = bySwitch ? switchOn(ctx) : null;
        if (no == null) no = found(ctx, byUs, bySwitch);
        if (PHONE_ASKS.equals(no)) wirelessUntil(ctx, ANSWER_MS);
        return no;
    }

    private static String startOverWireless(Context ctx, long ms) {
        PhoneHelperStart.ensure(ctx, true);
        long until = System.currentTimeMillis() + ms;
        do {
            // A computer on the cable may have started one meanwhile, and that is as good.
            if (helperHere(ctx)) return HERE;
            if (!sleep(250)) return FAILED;
        } while (PhoneHelperStart.STARTING.equals(PhoneHelperStart.state(ctx)) && System.currentTimeMillis() < until);
        if (helperHere(ctx)) return HERE;
        String said = PhoneHelperStart.state(ctx);
        // "Nothing in the way" and still none there: it went again at once.
        return PhoneHelperStart.WAITING.equals(said) || PhoneHelperStart.STARTING.equals(said) ? FAILED : said;
    }

    private static volatile String failure;

    /** What failed, in the system's own words: for the log. */
    public static String startFailure() {
        return failure != null ? failure : PhoneHelperStart.why();
    }

    /**
     * Pairs this app with the phone's own Wireless debugging, which the helper has
     * just opened for {@code name} and {@code password}: null once it is paired,
     * else why not. Where that door is, Android tells the network under
     * {@code name}, as it does for a computer; the shell is not told. The person
     * sees nothing of it but a new name in Wireless debugging's list.
     */
    public static String pair(Context ctx, String name, String password, long ms) {
        if (Build.VERSION.SDK_INT < 30) return "Android is too old";
        try {
            int at = PhoneHelperStart.Mdns.find(ctx, "_adb-tls-pairing._tcp", name, ms);
            if (at <= 0) return "Android's pairing did not show up on this Wi-Fi";
            File dir = PhoneHelperStart.dir(ctx);
            AdbWire.Keys k = AdbWire.Keys.inFile(new File(dir, "adbkey"));
            String guid = AdbWire.pair(at, password, k, keyName(),
                    (s, label, len) -> android.net.ssl.SSLSockets.exportKeyingMaterial(s, label, null, len), 10_000);
            // As PhoneHelperStart keeps it: the name this phone goes by in Wireless debugging.
            File paired = new File(dir, "paired");
            File part = new File(paired.getPath() + ".part");
            try (OutputStream out = new FileOutputStream(part)) {
                out.write((guid.isEmpty() ? "-" : guid).getBytes(StandardCharsets.UTF_8));
            }
            if (!part.renameTo(paired)) return "the pairing could not be kept";
            PhoneHelperStart.forgetOutcome();
            return null;
        } catch (IOException | RuntimeException e) {
            return String.valueOf(e.getMessage());
        }
    }

    /**
     * What {@link #pair} did, undone: this app off the phone's list of paired
     * computers, and its key forgotten. The first half is the helper's to do. With
     * none there both halves stay, so that the list never holds a name nobody has
     * the key to; the next "on" then finds this app paired still.
     */
    public static void unpair(Context ctx) {
        if (!paired(ctx)) return;
        File dir = PhoneHelperStart.dir(ctx);
        File key = new File(dir, "adbkey");
        try {
            String said = ask(ctx, "unpair-key " + print(key), 5000);
            if (!"unpair-key ok".equals(said)) {
                step("this app stays paired with the phone itself: " + (said == null ? "no helper is there" : said));
                return;
            }
        } catch (IOException | GeneralSecurityException e) {
            warn("the pairing with the phone itself", e);
            return;
        }
        new File(dir, "paired").delete();
        key.delete();
        // And where Wireless debugging was found last.
        new File(dir, "port").delete();
        PhoneHelperStart.forgetOutcome();
        step("no longer paired with the phone itself");
    }

    /**
     * Whether the phone still has this app's key on its list, from which a person
     * may take it ("Revoke USB debugging authorizations"): the helper's word, and
     * null when there is none.
     */
    public static Boolean keyKnown(Context ctx) {
        try {
            String said = ask(ctx, "has-key " + print(new File(PhoneHelperStart.dir(ctx), "adbkey")), 2000);
            return "has-key yes".equals(said) ? Boolean.TRUE : "has-key no".equals(said) ? Boolean.FALSE : null;
        } catch (IOException | GeneralSecurityException e) {
            warn("the key for the phone itself", e);
            return null;
        }
    }

    /**
     * Whether Android has nothing to ask when Wireless debugging is switched on at
     * this access point: the helper's word, read off Android's own list. null when
     * there is none.
     */
    public static Boolean wifiTrusted(Context ctx) {
        String said = ask(ctx, "wifi-trusted", 2000);
        return "wifi-trusted yes".equals(said) ? Boolean.TRUE : "wifi-trusted no".equals(said) ? Boolean.FALSE : null;
    }

    /** A key as Android's list has it: the MD5 of its public half in adb's own form. */
    private static String print(File key) throws IOException, GeneralSecurityException {
        byte[] sum = MessageDigest.getInstance("MD5").digest(AdbWire.androidPublicKey(AdbWire.Keys.inFile(key).pub));
        StringBuilder print = new StringBuilder();
        for (byte b : sum) print.append(print.length() == 0 ? "" : ":").append(String.format("%02X", b));
        return print.toString();
    }

    /**
     * How this app is listed in Wireless debugging's "Paired devices": by a name a
     * person knows. The helper takes no other name off that list ({@link #unpair}).
     */
    private static String keyName() {
        return "OpenAndroidDeX@" + Build.MODEL.replaceAll("[^A-Za-z0-9._-]", "");
    }
}
