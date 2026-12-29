package com.ccrstech.openandroiddex.launcher.phonelink;

import android.content.Context;

import com.ccrstech.openandroiddex.launcher.PhoneLinkHost;

import org.json.JSONException;
import org.json.JSONObject;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.OutputStream;
import java.io.RandomAccessFile;
import java.nio.channels.FileLock;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;

/**
 * What the app's processes tell each other about the texts in Linux, and what is
 * kept through a restart: a few small files in {@code files/phonelink}.
 *
 * <p>Files, as everything else that ":linux" shares with the rest of the app is:
 * preferences do not cross processes. Each is written whole or not at all, so a
 * reader never sees half of one, and ":linux" watches the folder ({@link
 * LinkSession}), so a change made in the app's own process is seen there at once.
 *
 * <p>Nothing of a text, a name or a number is ever in them.
 */
final class LinkFiles {

    /** There while the texts are switched on: what they found when they were ({@link Record}). */
    static final String ON = "on";
    /** There while a Linux desktop runs or is to: gone when a person has closed it, left behind when it ended in any other way. */
    static final String SESSION = "session";
    /** "Open Messages" was asked for, and by when it is too late for it. */
    static final String OPEN = "open";
    /** What stands between Linux and the phone's texts, as the guest was told last. */
    static final String LINK = "link";
    /** The screen on which a window of this app shows the desktop, "phone" or "computer". Not there when none does. */
    static final String SCREEN = "screen";
    /** What became of the setup's last run ({@link Progress}); not there while none has failed. */
    static final String PROGRESS = "progress";
    /** The person lets this one setup use mobile data. */
    static final String MOBILE = "mobile";
    /** The furthest the setup came, in per cent of it all: what a computer shows never goes back. */
    static final String FURTHEST = "furthest";
    /** Every file of ours in Linux ({@link LinkGuest}). */
    static final String PLACED = "placed";
    /** The desktop's dock still shows our launcher; it comes off before the next start. */
    static final String UNDOCK = "undock";
    /** An uninstall is on its way that the texts' own "off" asked for: what the phone was like before. */
    static final String UNDO = "undo";
    /**
     * Switched off with no helper there to take back what "on" had changed on the
     * phone: how often the phone has tried to start one for that.
     */
    static final String LEFT = "left";
    /** The update of the app for which a helper from before it was sent away. */
    static final String REPLACED = "replaced";
    /** Switched on while Linux was still being taken off the phone: on with it when that is done. */
    static final String AGAIN = "again";
    /** Wireless debugging no longer knows this app: it has to be paired once more. */
    static final String UNPAIRED = "unpaired";
    /** What is known of the Wi-Fis on which the phone was to start its helper ({@link LinkWifis}). */
    static final String WIFIS = "wifis";
    /** Since when no text can have reached Linux, and what the phone has said about that ({@link LinkNotice}). */
    static final String SILENT = "silent";

    private static final Object HERE = new Object();

    final File dir;

    LinkFiles(File dir) {
        this.dir = dir;
    }

    static LinkFiles of(Context ctx) {
        return new LinkFiles(new File(ctx.getFilesDir(), "phonelink"));
    }

    File file(String name) {
        return new File(dir, name);
    }

    boolean has(String name) {
        return file(name).isFile();
    }

    /** What a file with one number in it says; 0 when it is not there. */
    long number(String name) {
        try {
            return Long.parseLong(read(name).trim());
        } catch (NumberFormatException none) {
            return 0;
        }
    }

    /** "" for one that is not there. */
    String read(String name) {
        File f = file(name);
        try {
            return f.isFile() ? new String(Files.readAllBytes(f.toPath()), StandardCharsets.UTF_8) : "";
        } catch (IOException goneMeanwhile) {
            return "";
        }
    }

    boolean write(String name, String words) {
        if (!dir.isDirectory() && !dir.mkdirs() && !dir.isDirectory()) return false;
        // A dot in front: the folder's watcher is told of the name it knows only when the file is whole.
        File part = new File(dir, "." + name + "." + android.os.Process.myPid() + "." + Thread.currentThread().getId());
        try {
            try (OutputStream out = new FileOutputStream(part)) {
                out.write(words.getBytes(StandardCharsets.UTF_8));
            }
            replace(part, file(name));
            return true;
        } catch (IOException e) {
            PhoneLinkHost.warn(name + " could not be kept: " + e);
        }
        part.delete();
        return false;
    }

    /** {@code part}, which is whole, in the place of {@code f}: a reader finds the old one or the new one. */
    static void replace(File part, File f) throws IOException {
        Files.move(part.toPath(), f.toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
    }

    void remove(String name) {
        file(name).delete();
    }

    /** One of them becomes another, in one step: nothing that ends the app can leave both, or neither. */
    boolean becomes(String name, String other) {
        try {
            replace(file(name), file(other));
            return true;
        } catch (IOException e) {
            PhoneLinkHost.warn(name + " could not become " + other + ": " + e);
            return false;
        }
    }

    /** A JSON object kept under a name; an empty one when there is none, or it does not read. */
    JSONObject json(String name) {
        try {
            return new JSONObject(read(name));
        } catch (JSONException none) {
            return new JSONObject();
        }
    }

    /**
     * {@code job} with no other thread or process of the app at such a job: what is
     * put into Linux and what is taken out of it must not cross. Short jobs only.
     */
    void alone(Runnable job) {
        synchronized (HERE) {
            if (!dir.isDirectory()) dir.mkdirs();
            RandomAccessFile f = null;
            FileLock lock = null;
            try {
                f = new RandomAccessFile(new File(dir, ".lock"), "rw");
                lock = f.getChannel().lock();
            } catch (IOException e) {
                // A phone with no room for an empty file: the threads of this process still take turns.
                PhoneLinkHost.warn("no lock: " + e);
            }
            try {
                job.run();
            } finally {
                try {
                    if (lock != null) lock.release();
                    if (f != null) f.close();
                } catch (IOException ignored) {
                    // let go with the process at the latest
                }
            }
        }
    }

    // ── the switch ──

    boolean on() {
        return has(ON);
    }

    /** What the texts found when they were switched on, so that "off" can put it back. */
    static final class Record {
        /** Linux was not there, and came with them. */
        final boolean ours;
        /** ...because a person had uninstalled it: that mark is put back too. */
        final boolean wasUninstalled;

        Record(boolean ours, boolean wasUninstalled) {
            this.ours = ours;
            this.wasUninstalled = wasUninstalled;
        }

        String words() {
            try {
                return new JSONObject().put("ours", ours).put("wasUninstalled", wasUninstalled).toString();
            } catch (JSONException never) {
                return "{}";
            }
        }
    }

    Record record() {
        JSONObject o = json(ON);
        return new Record(o.optBoolean("ours"), o.optBoolean("wasUninstalled"));
    }

    // ── how the setup gets on ──

    /** What became of the setup's last run. */
    static final class Progress {
        /** Runs in a row that failed, and why the last one did; "" while none has. */
        int fails;
        String problem = "";
        /** It failed with no internet: worth another try as soon as there is some. */
        boolean offline;
        /**
         * It was not begun, for want of room by our own count: worth another try as
         * soon as there is enough. Not when a run used up what the count had called
         * enough: that would go on for ever.
         */
        boolean counted;
        /** The run was ended because the network had stopped giving it anything ({@link LinkStall}). */
        boolean stalled;
        /** When it failed, and when it is tried again by itself (the wall clock, ms); 0 for not at all. */
        long failedAt;
        long nextTry;
    }

    Progress progress() {
        JSONObject o = json(PROGRESS);
        Progress p = new Progress();
        p.fails = o.optInt("fails");
        p.problem = o.optString("problem");
        p.offline = o.optBoolean("offline");
        p.counted = o.optBoolean("counted");
        p.stalled = o.optBoolean("stalled");
        p.failedAt = o.optLong("failedAt");
        p.nextTry = o.optLong("nextTry");
        return p;
    }

    void progress(Progress p) {
        try {
            write(PROGRESS, new JSONObject().put("fails", p.fails).put("problem", p.problem)
                    .put("offline", p.offline).put("counted", p.counted).put("stalled", p.stalled)
                    .put("failedAt", p.failedAt).put("nextTry", p.nextTry).toString());
        } catch (JSONException never) {
            // numbers, a word, and yes or no
        }
    }

    /**
     * The mark of a desktop that is started now: how often it has been brought back
     * since when, and how much {@code longer} than at first it takes until it is
     * tried again, because that did not help the last times.
     */
    void session(int times, long since, int longer) {
        session(times, since, longer, System.currentTimeMillis());
    }

    private void session(int times, long since, int longer, long at) {
        try {
            write(SESSION, new JSONObject().put("n", times).put("since", since).put("longer", longer)
                    .put("at", at).toString());
        } catch (JSONException never) {
            // four numbers
        }
    }

    /** ...and of one that nobody has started yet: it is to be brought up like one that something has ended. */
    void sessionIsDue() {
        session(0, System.currentTimeMillis(), 0, 0);
    }

    /** When it was started last (the wall clock, ms); 0 for one that is only due. */
    long sessionStarted() {
        return json(SESSION).optLong("at");
    }

    /** A desktop starts, whoever wanted that: it gets the mark, or the one that is there gets the time. */
    void sessionStarts() {
        JSONObject s = json(SESSION);
        session(s.optInt("n"), s.optLong("since", System.currentTimeMillis()), s.optInt("longer"));
    }

    int furthest() {
        try {
            return Integer.parseInt(read(FURTHEST).trim());
        } catch (NumberFormatException none) {
            return 0;
        }
    }
}
