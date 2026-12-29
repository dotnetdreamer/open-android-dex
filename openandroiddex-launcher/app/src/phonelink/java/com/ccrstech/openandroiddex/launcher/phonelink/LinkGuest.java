package com.ccrstech.openandroiddex.launcher.phonelink;

import android.content.Context;
import android.os.SystemClock;
import android.system.ErrnoException;
import android.system.Os;
import android.system.OsConstants;

import com.ccrstech.openandroiddex.launcher.PhoneLinkHost;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;
import java.util.TreeSet;

/**
 * Our program in Linux: put in place, kept up to date, started in a desktop that
 * runs already, and taken out again.
 *
 * <p>The app carries the files as they are to lie in Linux (assets/phonelink/guest,
 * from "/" on) and the program itself once for each processor. {@link #putInPlace}
 * writes only what differs, each file whole or not at all, so it is run whenever
 * Linux starts and costs a few milliseconds when there is nothing new. What it
 * wrote is kept in a list, and {@link #takeAway} goes by that list: nothing else
 * of Linux is touched.
 *
 * <p>Two things belong to the person as soon as they are there: the icon on the
 * desktop and the one in the dock. They are put there once; one that was thrown
 * away does not come back.
 *
 * <p>A small Linux ({@link PhoneLinkHost#small}) has neither desktop nor dock. It
 * gets one program more in their place, which shows Messages on its screen. What is
 * wanted is worked out anew each time, so a small one that has become a full one
 * loses that program, and gets the icon and the button.
 *
 * <p>The callers hold {@link LinkFiles#alone}, except for {@link #start}.
 */
final class LinkGuest {

    private static final String TREE = "phonelink/guest";
    private static final String BIN = "phonelink/bin/";
    private static final String NAME = "oadx-phone";
    /** What keeps the screen of a small Linux: it starts Messages there and lets it fill all of it. Lies beside it. */
    private static final String STAGE = "oadx-stage";

    /** Our folder in Linux; everything in it is ours. */
    private static final String HOME = "usr/local/lib/oadx-phone";
    /** Where the program finds the socket's name ({@link LinkSession}); it watches this file. */
    private static final String SOCKET_NAME = HOME + "/link";
    /** The phone's own fonts, bound here by the scripts that start Linux; empty from outside. */
    private static final String FONTS = HOME + "/fonts";
    static final String ENTRY = "oadx-messages.desktop";
    private static final String MENU = "usr/local/share/applications/" + ENTRY;
    private static final String ON_DESKTOP = "root/Desktop/" + ENTRY;
    private static final String COMMAND = "/usr/local/bin/oadx-messages";
    /** Which program opens which kind of link: Linux has one such file for all programs. */
    private static final String LINKS = "usr/local/etc/xdg/mimeapps.list";
    /** Where the program keeps what is the person's: a copy of the texts, to show them at once. */
    private static final String[] TEXTS = {"root", ".local", "share", "oadx-phone"};
    /** In that folder: switched off by a person, so no copy is to be kept. The program takes it away itself, next time. */
    private static final String OFF = "off";
    private static final long LOG_MOST = 256 << 10;
    /** A program that was asked to go has saved everything within this. */
    private static final long SAVED_MS = 3_000;

    /** What the app carries; the tests have a little of their own. */
    interface Carried {
        InputStream open(String path) throws IOException;

        /** The names in a folder; none for a file, or for what is not there. */
        String[] list(String path) throws IOException;
    }

    private final Context ctx;
    private final LinkFiles files;
    private final Carried app;

    LinkGuest(Context ctx) {
        this(ctx, new Carried() {
            @Override
            public InputStream open(String path) throws IOException {
                return ctx.getAssets().open(path);
            }

            @Override
            public String[] list(String path) throws IOException {
                return ctx.getAssets().list(path);
            }
        });
    }

    LinkGuest(Context ctx, Carried app) {
        this.ctx = ctx;
        this.files = LinkFiles.of(ctx);
        this.app = app;
    }

    private File rootfs() {
        return new File(PhoneLinkHost.root(ctx), "rootfs");
    }

    // ── what the app carries ──

    /** The app has our programs for this phone's processor. */
    boolean fits() {
        for (String name : new String[]{NAME, STAGE}) {
            try (InputStream in = app.open(program(name))) {
                if (in.read() < 0) return false;
            } catch (IOException none) {
                return false;
            }
        }
        return true;
    }

    private static String program(String name) {
        return BIN + PhoneLinkHost.processor() + "/" + name;
    }

    /** The program's version, as its own file has it; "" for a build without one. */
    String version() {
        try {
            return new String(asset(TREE + "/" + HOME + "/version"), StandardCharsets.UTF_8).trim();
        } catch (IOException none) {
            return "";
        }
    }

    private byte[] asset(String path) throws IOException {
        try (InputStream in = app.open(path)) {
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buf = new byte[1 << 14];
            for (int n; (n = in.read(buf)) > 0; ) out.write(buf, 0, n);
            return out.toByteArray();
        }
    }

    /** Every file of ours: where it lies in Linux, and where in the app. */
    private Map<String, String> wanted() throws IOException {
        Map<String, String> all = new TreeMap<>();
        walk(TREE, all);
        all.put(HOME + "/" + NAME, program(NAME));
        if (PhoneLinkHost.small(ctx)) all.put(HOME + "/" + STAGE, program(STAGE));
        return all;
    }

    private void walk(String dir, Map<String, String> into) throws IOException {
        String[] names = app.list(dir);
        if (names == null) return;
        for (String name : names) {
            String path = dir + "/" + name;
            String[] below = app.list(path);
            // Android lists a file as a folder with nothing in it, and keeps no empty folder.
            if (below != null && below.length > 0) walk(path, into);
            else into.put(path.substring(TREE.length() + 1), path);
        }
    }

    // ── what is in Linux ──

    /** The list of what was put into Linux. */
    private static final class Placed {
        final TreeSet<String> files = new TreeSet<>();
        /** All of it is there: no copying was cut off. */
        boolean whole;
        /** That Linux has not run with it yet. */
        boolean first;
        /** The person's own two, put there once. */
        boolean icon;
        boolean dock;
        /** {@link #LINKS} as it was put there: one that reads otherwise is a person's own by now. */
        String links = "";
    }

    private Placed placed() {
        Placed p = new Placed();
        JSONObject o = files.json(LinkFiles.PLACED);
        JSONArray list = o.optJSONArray("files");
        for (int i = 0; list != null && i < list.length(); i++) p.files.add(list.optString(i));
        p.whole = o.optBoolean("whole");
        p.first = o.optBoolean("first");
        p.icon = o.optBoolean("icon");
        p.dock = o.optBoolean("dock");
        p.links = o.optString("links");
        return p;
    }

    private void placed(Placed p) throws IOException {
        try {
            String words = new JSONObject().put("whole", p.whole).put("first", p.first).put("icon", p.icon)
                    .put("dock", p.dock).put("links", p.links).put("files", new JSONArray(p.files)).toString();
            if (!files.write(LinkFiles.PLACED, words)) throw new IOException("the list of our files could not be kept");
        } catch (JSONException never) {
            // names and yes or no
        }
    }

    boolean inPlace() {
        File home = new File(rootfs(), HOME);
        return placed().whole && new File(home, NAME).isFile()
                && (!PhoneLinkHost.small(ctx) || new File(home, STAGE).isFile());
    }

    /**
     * Every file of ours in Linux as this app has it. False when that failed: a
     * full phone, mostly. The list is written first, so that a copying that is cut
     * off leaves nothing "off" would not find.
     */
    boolean putInPlace() {
        File rootfs = rootfs();
        if (!new File(rootfs, "usr").isDirectory()) return false;
        try {
            Map<String, String> wanted = wanted();
            Placed p = placed();
            if (!new File(rootfs, HOME).isDirectory()) {
                // With our folder gone this is another Linux than the one that list is about: the icon
                // and the dock's button are still to come there, and so is its first start.
                p = new Placed();
                p.first = true;
            }
            TreeSet<String> before = new TreeSet<>(p.files);
            String links = wanted.containsKey(LINKS) ? new String(asset(wanted.get(LINKS)), StandardCharsets.UTF_8) : "";
            if (theirs(rootfs, p, links)) {
                wanted.remove(LINKS);
                before.remove(LINKS);
                p.files.remove(LINKS);
                links = "";
            }
            boolean news = !p.whole || !before.equals(wanted.keySet()) || !p.links.equals(links);
            if (news) {
                p.whole = false;
                p.files.addAll(wanted.keySet());
                placed(p);
            }
            for (Map.Entry<String, String> f : wanted.entrySet()) {
                put(rootfs, f.getKey(), asset(f.getValue()));
            }
            before.removeAll(wanted.keySet());
            // What an earlier version of the app brought and this one does not.
            for (String old : before) remove(rootfs, old);
            folder(new File(rootfs, FONTS));
            // The icon on the desktop: once, and after that only a newer one in place of an older.
            // A small Linux gets it on the day it has a desktop.
            boolean icon = p.icon || !PhoneLinkHost.small(ctx);
            if (icon && (!p.icon || new File(rootfs, ON_DESKTOP).isFile())) {
                put(rootfs, ON_DESKTOP, asset(TREE + "/" + MENU));
            }
            if (news || icon != p.icon) {
                p.whole = true;
                p.icon = icon;
                p.links = links;
                p.files.retainAll(wanted.keySet());
                placed(p);
                PhoneLinkHost.step("Messages " + version() + " is in Linux");
            }
            giveBack();
            return true;
        } catch (IOException e) {
            PhoneLinkHost.warn("Messages could not be put into Linux: " + e.getMessage());
            return false;
        }
    }

    /**
     * This Linux has not run since our program came into it, so nobody can have closed it
     * either. Written down with the first of our files: whatever ends the app after that, it
     * is still known.
     */
    boolean isNew() {
        return placed().first;
    }

    /** From now on it is one that has run. */
    void hasRun() {
        Placed p = placed();
        if (!p.first) return;
        p.first = false;
        try {
            placed(p);
        } catch (IOException e) {
            PhoneLinkHost.warn("Linux would count as one that has never run: " + e.getMessage());
        }
    }

    /** Linux has such a file, and it is neither what was put there nor {@code now}, what would be: a person's own. */
    private static boolean theirs(File rootfs, Placed p, String now) throws IOException {
        File f = new File(rootfs, LINKS);
        if (!f.exists()) return false;
        String is = new String(Files.readAllBytes(f.toPath()), StandardCharsets.UTF_8);
        return !is.equals(now) && !is.equals(p.links);
    }

    /**
     * Everything of ours out of Linux. {@code desktopRuns}: its dock is dealt with
     * there ({@link #undock}), and once more before the desktop's next start.
     */
    void takeAway(boolean desktopRuns) {
        Placed p = placed();
        File rootfs = rootfs();
        for (String f : p.files) {
            try {
                if (!f.equals(LINKS) || !theirs(rootfs, p, p.links)) remove(rootfs, f);
            } catch (IOException e) {
                PhoneLinkHost.warn("left in Linux: " + e.getMessage());
            }
        }
        // The socket's name, and the empty folder the fonts were bound to.
        empty(new File(rootfs, HOME));
        prune(rootfs, HOME);
        if (p.icon) new File(rootfs, ON_DESKTOP).delete();
        if (p.dock && desktopRuns) files.write(LinkFiles.UNDOCK, "");
        else if (p.dock) LinkDock.remove(rootfs, ENTRY);
        files.remove(LinkFiles.PLACED);
    }

    /**
     * The dock, right before the desktop starts: the only time it can be changed,
     * since a panel that runs writes down its own idea of itself when it ends.
     */
    void dock() {
        if (PhoneLinkHost.small(ctx)) return;
        File rootfs = rootfs();
        Placed p = placed();
        if (files.has(LinkFiles.UNDOCK)) {
            if (!p.whole) LinkDock.remove(rootfs, ENTRY);
            files.remove(LinkFiles.UNDOCK);
        }
        if (!p.whole) return;
        try {
            byte[] entry = asset(TREE + "/" + MENU);
            if (p.dock) {
                LinkDock.refresh(rootfs, ENTRY, entry);
            } else if (LinkDock.add(rootfs, ENTRY, entry)) {
                p.dock = true;
                placed(p);
            }
        } catch (IOException e) {
            PhoneLinkHost.warn("Messages could not be put into the dock: " + e.getMessage());
        }
    }

    /** Where the phone answers, for the program: written anew each time it does, which is what the program watches for. */
    void socket(String name) throws IOException {
        write(rootfs(), SOCKET_NAME, (name + "\n").getBytes(StandardCharsets.UTF_8));
    }

    // ── the texts that Messages keeps in Linux ──

    /** The program's own folder; null when there is none. A link on the way there may lead out of Linux, and is not followed. */
    private File texts() {
        File d = rootfs();
        for (String name : TEXTS) {
            d = new File(d, name);
            if (!Files.isDirectory(d.toPath(), LinkOption.NOFOLLOW_LINKS)) return null;
        }
        return d;
    }

    /** A person has switched the texts off: a program that still runs sees this, and writes no more of them down. */
    void noMoreTexts() {
        File d = texts();
        if (d == null) return;
        try {
            new FileOutputStream(new File(d, OFF)).close();
        } catch (IOException e) {
            PhoneLinkHost.warn("Messages in Linux could not be told to keep no texts: " + e.getMessage());
        }
    }

    /**
     * The copies of the texts go out of Linux, unless a program is still at them:
     * then whoever ends that one does this afterwards. What is nowhere else stays, for
     * the day they are switched on again: texts on their way out, drafts, and the
     * program's settings. Not what is left of any of them from a program that was ended
     * while it wrote, nor what a program put aside because the disk had damaged it.
     * Nothing without {@link #noMoreTexts}.
     */
    void forgetTexts() {
        files.alone(() -> {
            File d = texts();
            if (files.on() || d == null || !new File(d, OFF).isFile() || !running().isEmpty()) return;
            File[] in = d.listFiles();
            for (File f : in == null ? new File[0] : in) if (!isNowhereElse(f.getName())) empty(f);
        });
    }

    private static boolean isNowhereElse(String name) {
        return name.startsWith("outbox-") && !name.contains(".new-") && !name.endsWith(".damaged")
                || name.equals("drafts.json") || name.equals("settings.json") || name.equals(OFF);
    }

    /**
     * What a person has written in Messages and not sent yet, for as long as there is no
     * Linux for it to lie in. Not beside the other small files of the texts: Android may
     * put those into its nightly backup, once this app is small again without Linux, and a
     * text that was never sent has no business in anybody's cloud. This folder it leaves out.
     */
    static File kept(Context ctx) {
        return new File(ctx.getNoBackupFilesDir(), "unsent-texts");
    }

    /**
     * What is nowhere else goes out of Linux as well, because Linux is about to be taken
     * off the phone: into the app's own folder, until there is a Linux again ({@link
     * #giveBack}). Moved and not copied. So a text on its way out is never in two places
     * that could both send it, a phone that is full has room for it, and when this was cut
     * off the next call goes on with the rest. With nothing there, what was kept before stays.
     */
    void keepTexts() {
        files.alone(() -> {
            File d = texts();
            File[] in = d == null ? null : d.listFiles((dir, name) -> isNowhereElse(name));
            File kept = kept(ctx);
            if (in == null || in.length == 0 || !kept.isDirectory() && !kept.mkdirs()) return;
            try {
                for (File f : in) LinkFiles.replace(f, new File(kept, f.getName()));
                PhoneLinkHost.step("what was not sent yet waits outside of Linux for the texts to be switched on again");
            } catch (IOException e) {
                PhoneLinkHost.warn("what was not sent yet could not be kept: " + e.getMessage());
            }
        });
    }

    /**
     * Back to where the program looks for it, before that program starts. The mark of
     * "off" goes first: with it there, what waited is not sent by itself after so long,
     * and a person says of each text whether it is still to go out. A file that is there
     * already is newer and is left alone, and so is ours beside it, for another time.
     */
    private void giveBack() {
        File kept = kept(ctx);
        File[] all = kept.listFiles();
        if (all == null) return;
        File d = rootfs();
        for (String name : TEXTS) d = new File(d, name);
        d.mkdirs();
        try {
            if (texts() == null) throw new IOException("Messages has no folder in Linux");
            new FileOutputStream(new File(d, OFF)).close();
            for (File f : all) {
                File to = new File(d, f.getName());
                if (!to.exists() || f.getName().equals(OFF)) LinkFiles.replace(f, to);
            }
            if (kept.delete()) PhoneLinkHost.step("what was not sent yet is in Linux again");
        } catch (IOException e) {
            // Messages is worth having without it, and the next start of Linux tries again.
            PhoneLinkHost.warn("what was not sent yet is still outside of Linux: " + e.getMessage());
        }
    }

    // ── whose a small Linux is ──

    /** Where people keep what is theirs, and where programs from elsewhere go. */
    private static final String[] PLACES = {"root", "home", "opt", "srv"};
    /**
     * The files that our setup itself has left in those places, and the list of packages as
     * it has left that. And that a person has put something of their own there, with what
     * kind of thing. All of it is kept beside this very Linux, with the setup's own notes,
     * and not with the texts' files: it goes when that Linux goes.
     */
    private static final String OURS = ".ours";
    private static final String MADE = ".made";
    private static final String THEIRS = ".theirs";
    private static final String PROGRAMS = "programs";
    private static final String FILES = "files";

    private LinkFiles notes() {
        return new LinkFiles(PhoneLinkHost.root(ctx));
    }

    /**
     * Looks whether a person has put something of their own into this Linux, and writes the
     * answer down: a computer asks for it all the time. A small one has no file manager and no
     * terminal of its own, but it can be reached from a computer like any other (Remote access,
     * SSH), and Messages saves a picture where it is told to. So what counts is a file, and a
     * program, more or less than the setup has left. Not what has a dot in front of its name,
     * which is what programs write down for themselves.
     */
    void lookWhose() {
        LinkFiles notes = notes();
        String said = notes.read(THEIRS);
        // Said once of the programs, that holds: the next run of the setup writes the list of them anew.
        String now = said.equals(PROGRAMS) || packagesChanged() ? PROGRAMS : hasFiles() ? FILES : "";
        if (now.isEmpty()) notes.remove(THEIRS);
        else if (!now.equals(said)) notes.write(THEIRS, now);
    }

    /** As it was when it was looked at last. */
    boolean isTheirs() {
        return notes().has(THEIRS);
    }

    private boolean hasFiles() {
        Set<String> ours = new HashSet<>(Arrays.asList(notes().read(OURS).split("\n")));
        return !filesBut(ours, 1).isEmpty();
    }

    /** The first {@code most} files in those places that are not among {@code known}, by their paths from "/" on. */
    private List<String> filesBut(Set<String> known, int most) {
        List<String> found = new ArrayList<>();
        for (String dir : PLACES) filesBut(known, most, dir, found);
        return found;
    }

    private void filesBut(Set<String> known, int most, String dir, List<String> found) {
        // A link may lead out of Linux, and is no file of anybody's.
        File[] in = new File(rootfs(), dir).listFiles((d, name) ->
                !name.startsWith(".") && !Files.isSymbolicLink(new File(d, name).toPath()));
        for (File f : in == null ? new File[0] : in) {
            if (found.size() >= most) return;
            String path = dir + "/" + f.getName();
            if (!f.isFile()) filesBut(known, most, path, found);
            else if (!known.contains(path)) found.add(path);
        }
    }

    /** Void's own list of what is installed: written anew by whatever installs or removes something, and by nothing else. */
    private String packages() {
        File list = new File(rootfs(), "var/db/xbps/pkgdb-0.38.plist");
        return list.isFile() ? list.length() + " " + list.lastModified() : "";
    }

    private boolean packagesChanged() {
        String made = notes().read(MADE), now = packages();
        return !made.isEmpty() && !now.isEmpty() && !made.equals(now);
    }

    /** A run of the setup is about to change that list: what a person has done to it is written down before. */
    void setupBegins() {
        if (!notes().has(MADE)) return;
        if (packagesChanged()) notes().write(THEIRS, PROGRAMS);
        notes().remove(MADE);
    }

    /**
     * ...and Linux is ready: as the list is now, the setup has made it. What lies in a person's
     * places the first time is the setup's as well, since nobody could reach Linux before. What
     * a later run of it brings there would be taken for a person's, and Linux would stay: that
     * is the mistake that costs nobody a file.
     */
    void setupEnded() {
        LinkFiles notes = notes();
        if (!PhoneLinkHost.small(ctx)) return;
        if (!notes.has(MADE)) notes.write(MADE, packages());
        if (!notes.has(OURS)) notes.write(OURS, String.join("\n", filesBut(new HashSet<>(), Integer.MAX_VALUE)));
    }

    // ── the program, as the phone's list of processes has it ──

    /** Those that run in Linux now, on the desktop and in windows, whether or not they have called here. */
    private static List<Integer> running() {
        List<Integer> all = new ArrayList<>();
        // An app sees its own processes there and no others, and Linux's are this app's.
        File[] processes = new File("/proc").listFiles((dir, name) -> name.matches("[0-9]+"));
        for (File p : processes == null ? new File[0] : processes) {
            try {
                String line = new String(Files.readAllBytes(new File(p, "cmdline").toPath()), StandardCharsets.UTF_8);
                if (line.startsWith("/" + HOME + "/" + NAME + "\0")) all.add(Integer.parseInt(p.getName()));
            } catch (IOException goneMeanwhile) {
                // or not ours to read
            }
        }
        return all;
    }

    /** They are asked to save and go, and made to when they do not. Some seconds at most. */
    void endPrograms() {
        List<Integer> left = running();
        for (int pid : left) signal(pid, OsConstants.SIGTERM);
        long until = SystemClock.elapsedRealtime() + SAVED_MS;
        while (!left.isEmpty() && SystemClock.elapsedRealtime() < until) {
            SystemClock.sleep(100);
            left = running();
        }
        for (int pid : left) signal(pid, OsConstants.SIGKILL);
        if (!left.isEmpty()) SystemClock.sleep(200);
    }

    private static void signal(int pid, int which) {
        try {
            Os.kill(pid, which);
        } catch (ErrnoException goneByItself) {
            // as wanted
        }
    }

    // ── files ──

    /** One file of ours, if it is not there as it is to be. */
    static void put(File rootfs, String path, byte[] words) throws IOException {
        File f = new File(rootfs, path);
        if (f.isFile() && f.length() == words.length && Arrays.equals(Files.readAllBytes(f.toPath()), words)) return;
        write(rootfs, path, words);
    }

    /** Written beside its place, then moved there: nobody in Linux ever reads half of one. */
    private static void write(File rootfs, String path, byte[] words) throws IOException {
        File f = new File(rootfs, path);
        folder(f.getParentFile());
        File part = new File(f.getParentFile(), "." + f.getName() + ".new");
        try {
            try (OutputStream out = new FileOutputStream(part)) {
                out.write(words);
            }
            // What is started must say so, and xfdesktop trusts an icon by the same mark.
            boolean runs = path.startsWith("usr/local/bin/") || path.endsWith(".desktop")
                    || path.equals(HOME + "/" + NAME) || path.equals(HOME + "/" + STAGE);
            part.setReadable(true, false);
            if (runs) part.setExecutable(true, false);
            LinkFiles.replace(part, f);
        } finally {
            part.delete();
        }
    }

    /** A folder that everyone in Linux may look into, with all above it. */
    private static void folder(File d) throws IOException {
        if (d.isDirectory()) return;
        folder(d.getParentFile());
        if (!d.mkdir() && !d.isDirectory()) throw new IOException("no way to make " + d.getName());
        d.setReadable(true, false);
        d.setExecutable(true, false);
    }

    private static void remove(File rootfs, String path) {
        new File(rootfs, path).delete();
        prune(rootfs, path);
    }

    /** The folders above {@code path} that are empty now, up to usr/local's own; a folder with anything in it stays. */
    private static void prune(File rootfs, String path) {
        String dir = path;
        while ((dir = dir.substring(0, Math.max(0, dir.lastIndexOf('/')))).split("/").length > 3) {
            if (!new File(rootfs, dir).delete()) return;
        }
    }

    /** All in one folder and the folder itself; a link is removed, never followed. */
    private static void empty(File d) {
        File[] in = Files.isSymbolicLink(d.toPath()) ? null : d.listFiles();
        if (in != null) for (File f : in) empty(f);
        d.delete();
    }

    // ── started in a session that runs ──

    /** The program as it was started here, in a proot of its own. */
    static final class Started {
        private final Process proot;
        private final File pid;

        Started(Process proot, File pid) {
            this.proot = proot;
            this.pid = pid;
        }

        /**
         * Ends it, if it still runs. proot pays no heed to SIGTERM; SIGQUIT has it
         * end everything under it and then itself (LinuxAppRunner has more on that).
         */
        void end() {
            if (!proot.isAlive()) return;
            try {
                Os.kill(Integer.parseInt(new String(Files.readAllBytes(pid.toPath()), StandardCharsets.UTF_8).trim()), OsConstants.SIGQUIT);
            } catch (ErrnoException | IOException | NumberFormatException notYetProot) {
                proot.destroy();
            }
        }
    }

    /**
     * The program on the desktop that runs now: {@code quietly} only for its
     * notices, as the session's own start has it, else with its window. On the
     * screen of a small Linux always with it: without that window there is nothing.
     */
    Started start(boolean quietly) throws IOException {
        return run("oadx-messages", "exec " + COMMAND + (quietly && !PhoneLinkHost.small(ctx) ? " --background" : "") + "\n");
    }

    /** Our button off the dock of the desktop that runs now. */
    Started undock() throws IOException {
        return run("oadx-undock", LinkDock.offNow(ENTRY));
    }

    /**
     * Something on the desktop that runs now. Everything a program of that session
     * has in its environment is given, since this one is no child of it. In
     * ":linux": Android counts it as this process's.
     */
    private Started run(String name, String words) throws IOException {
        String id = name + "-" + System.currentTimeMillis();
        File dir = PhoneLinkHost.requests(ctx);
        folder(dir);
        String[][] env = {
                {"HOME", "/root"}, {"USER", "root"}, {"SHELL", "/bin/sh"}, {"LANG", "C.UTF-8"},
                {"PATH", "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"},
                {"DISPLAY", PhoneLinkHost.DESKTOP},
                {"DBUS_SESSION_BUS_ADDRESS", "unix:abstract=dex-session-bus"},
                {"XDG_RUNTIME_DIR", "/tmp/runtime-root"}, {"XDG_SESSION_TYPE", "x11"},
                {"XDG_CONFIG_DIRS", "/usr/local/etc/xdg:/etc/xdg"},
                {"XDG_DATA_DIRS", "/usr/local/share/oadx-apps:/usr/local/share:/usr/share"},
                {"PULSE_SERVER", "tcp:127.0.0.1:4713"},
        };
        StringBuilder run = new StringBuilder("#!/bin/sh\n# oadx-run 1 display=" + PhoneLinkHost.DESKTOP
                + " name=" + name + "\nrm -f -- \"$0\"\n");
        for (String[] e : env) run.append("export ").append(e[0]).append("='").append(e[1]).append("'\n");
        // On the screen of a small Linux the program has to know that it is alone there: nothing
        // would bring its window back. And no bus for screen readers is there that GTK could ask.
        run.append(PhoneLinkHost.small(ctx) ? "export OADX_STAGE=1 NO_AT_BRIDGE=1\n" : "export XDG_CURRENT_DESKTOP=XFCE\n");
        run.append("cd\n").append(words);
        File part = new File(dir, "." + id);
        try (OutputStream out = new FileOutputStream(part)) {
            out.write(run.toString().getBytes(StandardCharsets.UTF_8));
        }
        LinkFiles.replace(part, new File(dir, id + ".run"));
        cutLog();
        // linux-app.sh leaves its number beside the request before it becomes proot.
        return new Started(PhoneLinkHost.runInGuest(ctx, id, log()), new File(dir, id + ".pid"));
    }

    private File log() {
        return new File(PhoneLinkHost.root(ctx), "messages.log");
    }

    /**
     * What a program that was started from here says goes into one file, and it may
     * run for months. Emptied and not deleted: who writes in it goes on at its end.
     */
    void cutLog() {
        if (log().length() <= LOG_MOST) return;
        try (OutputStream empty = new FileOutputStream(log())) {
            empty.flush();
        } catch (IOException e) {
            PhoneLinkHost.warn("messages.log could not be cut: " + e.getMessage());
        }
    }
}
