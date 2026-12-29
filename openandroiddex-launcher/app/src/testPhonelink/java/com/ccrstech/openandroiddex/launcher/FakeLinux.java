package com.ccrstech.openandroiddex.launcher;

import static org.robolectric.Shadows.shadowOf;

import android.app.ActivityManager;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.os.Build;

import org.robolectric.shadows.ShadowStatFs;
import org.robolectric.util.ReflectionHelpers;

import java.io.Closeable;
import java.io.File;
import java.io.IOException;
import java.io.RandomAccessFile;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/**
 * A phone and the Linux on it, for tests without either: the files the setup and
 * the runtime leave behind, and the starts of the service that would write them.
 */
public final class FakeLinux implements Closeable {

    private final Context ctx;
    public final File root;
    private RandomAccessFile lock;

    /** A 64-bit phone with a SIM and ten gigabytes free. */
    public FakeLinux(Context ctx) {
        this.ctx = ctx;
        root = Linux.root(ctx);
        ReflectionHelpers.setStaticField(Build.class, "SUPPORTED_ABIS", new String[]{"arm64-v8a"});
        shadowOf(ctx.getPackageManager()).setSystemFeature(PackageManager.FEATURE_TELEPHONY, true);
        freeMb(10_000);
    }

    public void freeMb(int mb) {
        int blocks = (int) (mb * 1_000_000L / ShadowStatFs.BLOCK_SIZE) + 1;
        ShadowStatFs.reset();
        ShadowStatFs.registerStats(ctx.getFilesDir(), blocks * 2, blocks, blocks);
    }

    /** Chosen in the chooser on the phone. */
    public void chosen(String distro, boolean desktop) {
        write(new File(ctx.getFilesDir(), "linux-apps"), "none\n" + distro + (desktop ? "" : "\nnodesktop"));
    }

    /** Chosen by "Turn on" on a phone that had none. */
    public void chosenSmall() {
        write(new File(ctx.getFilesDir(), "linux-apps"), "none\nvoid\nsmall");
    }

    /** The texts switched on or off, as far as the rest of the app can see it. */
    public void texts(boolean on) {
        File f = new File(ctx.getFilesDir(), "phonelink/on");
        if (on) write(f, "{}");
        else f.delete();
    }

    /** "Add a desktop", on the phone. */
    public void addDesktop() {
        if (!Linux.addDesktop(ctx)) throw new AssertionError("refused");
    }

    public boolean isSmall() {
        return Linux.builtSmall(ctx);
    }

    /** Remote access: computers of this person's may reach Linux. */
    public void remoteAccess(boolean on) {
        LinuxRemote.setEnabled(ctx, on);
    }

    /** A file in Linux, by its path from "/" on. */
    public File in(String path) {
        return new File(root, "rootfs/" + path);
    }

    public File wrote(String path, String words) {
        write(in(path), words);
        return in(path);
    }

    /** A program was installed or removed: Void writes its list of them anew. */
    public void packages(String words) {
        File list = wrote("var/db/xbps/pkgdb-0.38.plist", words);
        // Two of these in one tick of the clock are still two.
        if (!list.setLastModified(list.lastModified() + words.length() * 1000L)) throw new AssertionError(list);
    }

    public String choice() {
        return Linux.selection(ctx);
    }

    public boolean isChosen() {
        return !Linux.needsAppChoice(ctx);
    }

    /** The setup's own word on where it is. */
    public void phase(String phase, int pct, String msg) {
        phase(phase, pct, msg, -1);
    }

    /** ...with how far it is in the packages it counts. */
    public void phase(String phase, int pct, String msg, int packages) {
        write(new File(root, "state.env"), "VERSION=" + Linux.PAYLOAD_VERSION + "\nFEATURES=" + Linux.FEATURE_LEVEL
                + "\nPHASE=" + phase + "\nPCT=" + pct + "\nMSG=" + msg + "\nSTEP=1/2\nSTEPPCT=" + packages + "\n");
    }

    /** A run of the setup stopped at one of the steps it has a name for. */
    public void failedAt(String step, int pct) {
        write(new File(root, "state.env"), "VERSION=" + Linux.PAYLOAD_VERSION + "\nFEATURES=" + Linux.FEATURE_LEVEL
                + "\nPHASE=error\nPCT=" + pct + "\nMSG=provision-failed\nSTEP=" + step + "\nSTEPPCT=-1\n");
    }

    public void unpacked() {
        write(new File(root, ".stamp-rootfs"), "");
        write(new File(root, ".stamp-version"), Linux.PAYLOAD_VERSION + "\n");
        new File(root, "rootfs/usr/bin").mkdirs();
        new File(root, "rootfs/etc/xdg/xfce4/panel").mkdirs();
    }

    /** Set up to the end, with what was chosen. */
    public void ready() {
        unpacked();
        write(new File(root, ".stamp-desktop"), "");
        write(new File(root, "apps.done"), Linux.apps(ctx) + "\n");
        if (Linux.small(ctx)) write(new File(root, ".small"), "");
        else new File(root, ".small").delete();
        phase("ready", 100, "ready");
    }

    /** ...by a build of the app older than this one. */
    public void readyBefore() {
        ready();
        write(new File(root, "state.env"), "VERSION=" + Linux.PAYLOAD_VERSION + "\nFEATURES=" + (Linux.FEATURE_LEVEL - 1)
                + "\nPHASE=ready\nPCT=100\nMSG=ready\nSTEP=1/2\nSTEPPCT=-1\n");
    }

    public void log(String words) {
        write(new File(root, "setup.log"), words);
    }

    /** The service that sets Linux up and runs it was started and lives, or does not. */
    public void atWork(boolean yes) {
        process(yes);
        List<ActivityManager.RunningServiceInfo> all = new ArrayList<>();
        if (yes) {
            ActivityManager.RunningServiceInfo s = new ActivityManager.RunningServiceInfo();
            s.service = new ComponentName(ctx, LinuxService.class);
            s.process = ctx.getPackageName() + ":linux";
            s.pid = 4711;
            s.started = true;
            all.add(s);
        }
        shadowOf(ctx.getSystemService(ActivityManager.class)).setServices(all);
    }

    /** This process is ":linux" from now on, or the app's own again. */
    public void inItsProcess(boolean yes) {
        ReflectionHelpers.setStaticField(PhoneLinkHost.class, "process", ctx.getPackageName() + (yes ? ":linux" : ""));
    }

    /** Nothing that the setup's run writes has moved for this long. */
    public void quietFor(long ms) {
        long then = System.currentTimeMillis() - ms;
        File tmp = new File(root, "tmp");
        List<File> all = new ArrayList<>(List.of(new File(root, "setup.log")));
        for (File dir : new File[]{tmp, new File(tmp, ".oadx-xbps-cache")}) {
            File[] in = dir.listFiles();
            if (in != null) Collections.addAll(all, in);
        }
        for (File f : all) if (!f.setLastModified(then)) throw new AssertionError(f.getName());
    }

    /** ":linux" is among the app's processes, or is not: other parts of the app start it too. */
    public void process(boolean yes) {
        List<ActivityManager.RunningAppProcessInfo> all = new ArrayList<>();
        if (yes) {
            ActivityManager.RunningAppProcessInfo p = new ActivityManager.RunningAppProcessInfo();
            p.processName = ctx.getPackageName() + ":linux";
            p.pid = 4711;
            all.add(p);
        }
        shadowOf(ctx.getSystemService(ActivityManager.class)).setProcesses(all);
    }

    /** The desktop runs: its pid, and the lock ":linux" holds for as long. */
    public void desktopUp() throws IOException {
        write(new File(root, "rt.pid"), "4712\n");
        lock = new RandomAccessFile(Linux.rtLock(ctx), "rw");
        lock.getChannel().lock();
    }

    public void uninstalled(boolean yes) {
        Linux.setUninstalled(ctx, yes);
    }

    public boolean isUninstalled() {
        return Linux.isUninstalled(ctx);
    }

    public boolean isRemoving() {
        return Linux.isRemoving(ctx);
    }

    /** A person has asked for the uninstall, and the service has not got to it yet. */
    public void removing() {
        Linux.setRemoving(ctx, true);
    }

    /** What the service does with an uninstall, to the end of it. */
    public void wiped() {
        delete(root);
        Linux.setUninstalled(ctx, true);
        Linux.setRemoving(ctx, false);
    }

    /** What the service was asked for since the last look, by the last word of each action. */
    public List<String> asked() {
        List<String> all = new ArrayList<>();
        for (Intent i; (i = shadowOf((android.app.Application) ctx).getNextStartedService()) != null; ) {
            if (i.getComponent() != null && i.getComponent().getClassName().equals(LinuxService.class.getName())) {
                all.add(i.getAction().substring(i.getAction().lastIndexOf('.') + 1));
            }
        }
        return all;
    }

    public static final String SET_UP = last(LinuxService.ACTION_PROVISION);
    public static final String UNINSTALL = last(LinuxService.ACTION_UNINSTALL);
    public static final String DESKTOP = last(LinuxService.ACTION_BOOT_START);
    public static final String STOP = last(LinuxService.ACTION_STOP);

    private static String last(String action) {
        return action.substring(action.lastIndexOf('.') + 1);
    }

    private static void write(File f, String words) {
        try {
            f.getParentFile().mkdirs();
            Files.write(f.toPath(), words.getBytes(StandardCharsets.UTF_8));
        } catch (IOException e) {
            throw new AssertionError(e);
        }
    }

    private static void delete(File f) {
        File[] in = f.listFiles();
        for (File each : in == null ? new File[0] : in) delete(each);
        f.delete();
    }

    @Override
    public void close() throws IOException {
        if (lock != null) lock.close();
        lock = null;
    }

    /** Nothing at all was asked of the service. */
    public static final List<String> NOTHING = Collections.emptyList();
}
