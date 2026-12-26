package com.ccrstech.openandroiddex.wmd;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.media.ThumbnailUtils;
import android.net.Credentials;
import android.net.LocalServerSocket;
import android.net.LocalSocket;
import android.net.Uri;
import android.os.BatteryManager;
import android.os.Build;
import android.os.FileObserver;
import android.os.Looper;
import android.os.PowerManager;
import android.os.SystemClock;
import android.provider.MediaStore;
import android.system.ErrnoException;
import android.system.Os;
import android.system.OsConstants;
import android.system.StructPollfd;
import android.system.StructStat;
import android.system.StructStatVfs;
import android.util.Size;

import java.io.BufferedInputStream;
import java.io.BufferedReader;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.EOFException;
import java.io.File;
import java.io.FileDescriptor;
import java.io.FileOutputStream;
import java.io.FileReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.lang.reflect.Field;
import java.net.SocketTimeoutException;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.BitSet;
import java.util.Calendar;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.Semaphore;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.locks.LockSupport;
import java.util.concurrent.locks.ReentrantReadWriteLock;

/**
 * The phone's storage for the computer's own Explorer or Finder
 * (doc/tray-and-files.md): the small program in the tray asks, this answers.
 *
 * <p>Run by {@code app_process} as the shell, which sees the shared storage as
 * a cable does ({@code adb push} is the same user), so nothing is installed on
 * the phone and nothing needs its screen. It listens on an abstract socket
 * named afresh for every run and asks the kernel who each connection is: the
 * shell, which adbd is, or root. It ends when its standard input does, which is
 * the computer letting go or the cable being pulled.
 *
 * <p><b>Paths</b> are the computer's: "/DCIM/Camera/a.jpg" is in the phone's
 * own storage, and a memory card is one more folder at the top, named by
 * {@link #volumes}. {@link #real} makes them the phone's, and nothing with a
 * ".." in it gets past it.
 *
 * <p><b>The wire.</b> A connection carries one request at a time, so several
 * at once are several connections. A request is {@code u8 op, u32 length} and
 * that many bytes; an answer is {@code u8 status, u32 length} and that many
 * bytes. Numbers are big-endian, a string is {@code u16 length} and UTF-8.
 * Several requests may be sent before the first is answered: they are answered
 * in order. {@link #WATCH} turns its connection into one that only tells: a
 * folder's path each time something in it changed.
 *
 * <p><b>A file from the computer</b> comes whole in one request when it is
 * small ({@link #FILE}). A larger one is begun ({@link #BEGIN}), and its pieces
 * ({@link #PIECE}) come over as many connections as the computer likes, in any
 * order: one adb stream fills half of a cable at best, eight fill it. It
 * arrives in a {@link #PART} beside its place and gets its name once the last
 * byte is there ({@link #END}), so the phone never shows half a film.
 *
 * <p><b>The gallery's index.</b> Android's media service takes 16 to 20 ms for
 * every file made in the shared storage, one at a time, whatever the phone. So
 * many small files are made past it ({@link Maker}) and it is told of them
 * together afterwards ({@link Unseen}).
 *
 * <p>What the computer deletes is not gone: it moves to {@link #TRASH} in the
 * same storage, which the computer sees as "Recently deleted" at that
 * storage's top, and goes for good after {@link #KEPT_DAYS} days. Explorer's
 * own question before such a delete speaks of the PC only, and the photos are
 * the phone's.
 */
public final class FileServer {

    /** Raised with any change to the wire: the computer refuses to talk to another. */
    private static final int VERSION = 1;

    // What can be asked.
    private static final int HELLO = 'H';
    private static final int LIST = 'L';
    private static final int STAT = 'S';
    private static final int READ = 'R';
    /** A small file whole: {@code path, i64 time, u8 replace} and its bytes. */
    private static final int FILE = 'F';
    /** A larger one: {@code path, i64 size, i64 time, u8 replace}. Answers a u32 its pieces go by. */
    private static final int BEGIN = 'B';
    /** {@code u32 which, i64 offset} and up to {@link #MOST} bytes; the offset is a multiple of that. */
    private static final int PIECE = 'b';
    /** {@code u32 which, u8 keep}: all of it is here, or it is not wanted any more. */
    private static final int END = 'E';
    private static final int MKDIR = 'M';
    private static final int RENAME = 'N';
    private static final int DELETE = 'D';
    private static final int THUMB = 'T';
    private static final int STATUS = 'I';
    private static final int WATCH = 'P';

    // How it went.
    private static final int OK = 0;
    private static final int NOT_FOUND = 1;
    private static final int EXISTS = 2;
    private static final int NO_SPACE = 3;
    private static final int DENIED = 4;
    /** The file is not the one the computer was told about: it looks again. */
    private static final int CHANGED = 5;
    private static final int FAILED = 6;
    private static final int NOT_EMPTY = 7;
    /** The phone was started and nobody has unlocked it since: Android keeps its files closed until then. */
    private static final int LOCKED = 8;
    /** The phone's storage is being started again: everything is back in seconds. */
    private static final int STARTING = 9;
    /** The memory card it is on is not in the phone: it may come back, and what waits for it with it. */
    private static final int NO_CARD = 10;

    /** The most one READ, one PIECE or one FILE carries. */
    private static final int MOST = 1 << 20;
    /** A request's own bytes, a path or two: anything longer is not ours. */
    private static final int MOST_REQUEST = 64 * 1024;
    /** A file kept open between reads of it is let go after this long without one. */
    private static final int OPEN_FOR_MS = 4_000;

    private static final int SHELL_UID = 2000;
    private static final int ROOT_UID = 0;
    /** The phone's own storage. A test points it at a folder of its own, never a phone's. */
    private static String root = "/storage/emulated/0";
    /** Where what the computer deleted waits, in the storage it was in: hidden from the phone's gallery by its dot. */
    private static final String TRASH = ".Open Android DeX deleted files";
    /** That folder's name on the computer. */
    private static final String TRASH_NAME = "Recently deleted";
    private static final int KEPT_DAYS = 30;
    /** What a file still arriving is called: its name and this. No program but this one uses the ending. */
    private static final String PART = ".oadxpart";
    /** The files still arriving, so none is left behind when the cable is pulled. */
    private static final Set<File> ARRIVING = ConcurrentHashMap.newKeySet();
    /** Those of them that come in pieces, by what {@link #BEGIN} answered. */
    private static final Map<Integer, Arriving> BEGUN = new ConcurrentHashMap<>();
    private static final AtomicInteger LAST = new AtomicInteger();
    /** Small files being written this moment: ending the server waits for them ({@link #watchStdin}). */
    private static final AtomicInteger WRITING = new AtomicInteger();
    /**
     * Held for reading while a file is made or gets its name, by as many at
     * once as there are, and for writing while a folder gets another. People
     * name a folder while what they put in it is still on its way: whatever
     * is arriving then has to arrive in the folder as it is called now.
     */
    private static final ReentrantReadWriteLock NAMES = new ReentrantReadWriteLock();
    /** Folders told about at once: inotify's watches are the phone's, not only ours. */
    private static final int WATCHES_MAX = 256;

    /** Pictures decoded at once: each may be a 50-megapixel photo. */
    private static final Semaphore DECODING = new Semaphore(3);
    /** Requests being answered, for {@link #keepAwakeWhileBusy}. */
    private static final AtomicInteger BUSY = new AtomicInteger();
    private static volatile long lastBusy;
    private static final CountDownLatch CONTEXT_READY = new CountDownLatch(1);
    private static volatile Context context;

    private FileServer() {
    }

    public static void main(String[] args) {
        try {
            if (args.length < 1) {
                System.out.println("usage: FileServer socket-name");
                System.exit(2);
            }
            // The framework's managers make Handlers, which want a looper on
            // the thread that makes the context (PhoneContext): this one.
            Looper.prepareMainLooper();
            volumes();
            LocalServerSocket server = new LocalServerSocket(args[0]);
            daemon("files-accept", () -> acceptLoop(server));
            daemon("files-stdin", FileServer::watchStdin);
            say("files ready on @" + args[0] + " (Android " + Build.VERSION.RELEASE + ", API " + Build.VERSION.SDK_INT + ")");
            // After the ready line: files need no context, only the thumbnails,
            // the battery and the wake lock do, and those wait for it.
            try {
                context = PhoneContext.get();
            } catch (Throwable t) {
                say("files: no Context (" + t + "), no thumbnails and no battery level");
            } finally {
                CONTEXT_READY.countDown();
            }
            keepAwakeWhileBusy();
            daemon("files-trash", FileServer::emptyOldTrash);
            daemon("files-cards", FileServer::watchCards);
            daemon("files-index", Unseen::run);
            daemon("files-make", Maker::run);
            Looper.loop();
        } catch (Throwable t) {
            System.out.println("ERROR: the phone's file server could not start: " + t);
            System.out.flush();
            System.exit(1);
        }
    }

    private static void say(String line) {
        System.out.println("INFO: " + line);
        System.out.flush();
    }

    private static Thread daemon(String name, Runnable r) {
        Thread t = new Thread(r, name);
        t.setDaemon(true);
        t.start();
        return t;
    }

    /** The computer is done with the server when the adb stream that started it closes. */
    private static void watchStdin() {
        byte[] sink = new byte[64];
        try {
            while (System.in.read(sink) >= 0) {
                // nothing is sent this way; reading only waits for the end
            }
        } catch (IOException ignored) {
        }
        // The exit stops every connection where it is, so none tidies up itself.
        // A small file has all its bytes here already and is done in a moment.
        for (int i = 0; i < 40 && WRITING.get() > 0; i++) SystemClock.sleep(25);
        for (File part : ARRIVING) part.delete();
        Unseen.tellNow();
        System.exit(0);
    }

    private static void acceptLoop(LocalServerSocket server) {
        while (true) {
            LocalSocket s;
            try {
                s = server.accept();
            } catch (IOException e) {
                say("files: accept: " + e);
                System.exit(1);
                return;
            }
            try {
                Credentials c = s.getPeerCredentials();
                if (c.getUid() != SHELL_UID && c.getUid() != ROOT_UID) {
                    // An app on the phone that found the socket: it gets nothing.
                    s.close();
                    continue;
                }
            } catch (IOException e) {
                close(s);
                continue;
            }
            try {
                // adb takes from a stream what is there: with more there, it needs
                // fewer rounds for a megabyte.
                s.setSendBufferSize(MOST);
            } catch (IOException ignored) {
                // then with the phone's own size
            }
            daemon("files-conn", () -> new Connection(s).run());
        }
    }

    // ── one connection ──────────────────────────────────────────────────────

    /** A request that ends in a status of ours rather than in the errno it met. */
    private static final class Refused extends Exception {
        final int status;

        Refused(int status, String why) {
            super(why);
            this.status = status;
        }
    }

    private static final class Connection {
        private final LocalSocket sock;
        private DataInputStream in;
        private DataOutputStream out;
        /** The file the last READ was of, still open: a copy asks for one a megabyte at a time. */
        private String openPath;
        private FileDescriptor openFd;
        private byte[] buf;

        Connection(LocalSocket sock) {
            this.sock = sock;
        }

        void run() {
            try {
                in = new DataInputStream(new BufferedInputStream(sock.getInputStream(), 64 * 1024));
                out = new DataOutputStream(sock.getOutputStream());
                while (true) {
                    int op = nextOp();
                    if (op < 0) break;
                    int length = in.readInt();
                    if (length < 0 || length > MOST_REQUEST + MOST) throw new IOException("a request of " + length + " bytes");
                    if (op == WATCH) {
                        new Watcher(in, out).run(length);
                        break;
                    }
                    BUSY.incrementAndGet();
                    try {
                        answer(op, length);
                    } finally {
                        lastBusy = SystemClock.uptimeMillis();
                        BUSY.decrementAndGet();
                    }
                }
            } catch (IOException ignored) {
                // the computer went, or the cable did
            } catch (Throwable t) {
                // An Error left to run would end the server and every copy with it.
                say("files: a connection failed: " + t);
            } finally {
                closeOpen();
                close(sock);
            }
        }

        /** The next request's first byte; -1 when the computer is done. The open file is let go meanwhile. */
        private int nextOp() throws IOException {
            if (openFd != null) {
                sock.setSoTimeout(OPEN_FOR_MS);
                try {
                    return in.read();
                } catch (SocketTimeoutException e) {
                    closeOpen();
                } catch (IOException e) {
                    // LocalSocket says its time-out as a plain IOException ("Try again").
                    if (!timedOut(e)) throw e;
                    closeOpen();
                } finally {
                    sock.setSoTimeout(0);
                }
            }
            return in.read();
        }

        private void answer(int op, int length) throws IOException {
            byte[] req;
            if (op == FILE || op == PIECE) {
                // The same megabyte again and again, rather than a new one for each.
                if (buf == null || buf.length < length) buf = new byte[MOST_REQUEST + MOST];
                req = buf;
            } else {
                req = new byte[length];
            }
            in.readFully(req, 0, length);
            DataInputStream r = new DataInputStream(new java.io.ByteArrayInputStream(req, 0, length));
            try {
                switch (op) {
                    case HELLO: reply(OK, hello()); break;
                    case LIST: reply(OK, list(str(r))); break;
                    case STAT: reply(OK, stat(str(r))); break;
                    case READ: read(str(r), r.readLong(), r.readInt(), r.readLong(), r.readLong()); break;
                    case MKDIR: mkdir(str(r)); reply(OK, null); break;
                    case RENAME: rename(str(r), str(r), r.readBoolean()); reply(OK, null); break;
                    case DELETE: reply(OK, text(delete(str(r), r.readByte()))); break;
                    case THUMB: reply(OK, thumb(str(r), r.readInt())); break;
                    case STATUS: reply(OK, status()); break;
                    case FILE: reply(OK, file(str(r), r.readLong(), r.readBoolean(), req, length - r.available(), r.available())); break;
                    case BEGIN: reply(OK, begin(str(r), r.readLong(), r.readLong(), r.readBoolean())); break;
                    case PIECE: begun(r.readInt()).piece(r.readLong(), req, length - r.available(), r.available()); reply(OK, null); break;
                    case END: reply(OK, begun(r.readInt()).end(r.readBoolean())); break;
                    default: reply(FAILED, text("this phone's file server does not know request " + op));
                }
            } catch (Refused e) {
                if ((e.status == NOT_FOUND || e.status == NO_CARD || e.status == DENIED) && !storageIsUp()) replyAway();
                else reply(e.status, text(e.getMessage()));
            } catch (ErrnoException e) {
                if (!storageIsUp()) replyAway();
                else reply(status(e), text(e.getMessage()));
            } catch (EOFException e) {
                reply(FAILED, text("a request cut short"));
            } catch (RuntimeException | OutOfMemoryError e) {
                reply(FAILED, text(String.valueOf(e)));
            }
        }

        /** In place of "it is not there", while nothing is. */
        private void replyAway() throws IOException {
            reply(wasUnlocked() ? STARTING : LOCKED, null);
        }

        private void reply(int status, byte[] data) throws IOException {
            reply(status, data, data == null ? 0 : data.length);
        }

        private void reply(int status, byte[] data, int n) throws IOException {
            byte[] head = {(byte) status, (byte) (n >>> 24), (byte) (n >>> 16), (byte) (n >>> 8), (byte) n};
            out.write(head);
            if (n > 0) out.write(data, 0, n);
            out.flush();
        }

        /**
         * Up to {@code want} bytes from {@code offset}. The computer says the
         * size and the time it was told: a file replaced since is
         * {@link #CHANGED}, never half of one and half of the other. A size of
         * -1 asks for whatever is there.
         */
        private void read(String path, long offset, int want, long size, long time) throws IOException, ErrnoException, Refused {
            File f = real(path);
            if (want < 0 || want > MOST || offset < 0) throw new Refused(FAILED, "a read of " + want + " bytes");
            StructStat st = null;
            if (openFd != null && f.getPath().equals(openPath)) {
                st = Os.fstat(openFd);
                // Another file may have taken its place since: that one is opened then.
                if (!asTold(st, size, time)) st = null;
            }
            if (st == null) {
                closeOpen();
                openFd = Os.open(f.getPath(), OsConstants.O_RDONLY, 0);
                openPath = f.getPath();
                st = Os.fstat(openFd);
                if (OsConstants.S_ISDIR(st.st_mode)) throw new Refused(FAILED, "a folder");
                if (!asTold(st, size, time)) {
                    closeOpen();
                    throw new Refused(CHANGED, "it changed on the phone");
                }
            }
            int n = (int) Math.max(0, Math.min(want, st.st_size - offset));
            if (buf == null || buf.length < n) buf = new byte[n <= 128 * 1024 ? 128 * 1024 : MOST];
            int got = 0;
            while (got < n) {
                int k = Os.pread(openFd, buf, got, n - got, offset + got);
                if (k <= 0) break;
                got += k;
            }
            reply(OK, buf, got);
        }

        private boolean asTold(StructStat st, long size, long time) {
            return size < 0 || st.st_size == size && time(st) / 1000 == time / 1000;
        }

        private void closeOpen() {
            if (openFd == null) return;
            try {
                Os.close(openFd);
            } catch (ErrnoException ignored) {
            }
            openFd = null;
            openPath = null;
        }
    }

    // ── what can be asked ───────────────────────────────────────────────────

    private static byte[] hello() throws IOException {
        Bytes b = new Bytes();
        b.d.writeShort(VERSION);
        b.d.writeShort(Build.VERSION.SDK_INT);
        str(b.d, Build.MODEL);
        space(b.d);
        return b.done();
    }

    /** Battery (-1 unknown) and charging, then the space of each storage. */
    private static byte[] status() throws IOException {
        Bytes b = new Bytes();
        int level = -1;
        boolean charging = false;
        try {
            BatteryManager bm = (BatteryManager) context().getSystemService(Context.BATTERY_SERVICE);
            level = bm.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY);
            charging = bm.isCharging();
        } catch (Throwable t) {
            // a phone that will not say: the computer shows nothing of it
        }
        b.d.writeByte(level < 0 || level > 100 ? -1 : level);
        b.d.writeBoolean(charging);
        space(b.d);
        return b.done();
    }

    /** Each storage: its folder's name at the top ("" for the phone's own), all of it, and what is free. */
    private static void space(DataOutputStream d) throws IOException {
        Map<String, File> cards = volumes();
        d.writeShort(1 + cards.size());
        space(d, "", new File(root));
        for (Map.Entry<String, File> c : cards.entrySet()) space(d, c.getKey(), c.getValue());
    }

    private static void space(DataOutputStream d, String name, File root) throws IOException {
        str(d, name);
        long all = 0;
        long free = 0;
        try {
            StructStatVfs s = Os.statvfs(root.getPath());
            all = s.f_blocks * s.f_frsize;
            free = s.f_bavail * s.f_frsize;
        } catch (ErrnoException ignored) {
        }
        d.writeLong(all);
        d.writeLong(free);
    }

    /** A folder: how many, then each one's kind, size, time and name. The top has the memory cards too. */
    private static byte[] list(String path) throws IOException, ErrnoException, Refused {
        File dir = real(path);
        StructStat st = Os.stat(dir.getPath());
        if (!OsConstants.S_ISDIR(st.st_mode)) throw new Refused(FAILED, "not a folder");
        String[] names = dir.list();
        // null is a folder that would not open, which must never read as an empty one.
        if (names == null) {
            Os.stat(dir.getPath()); // renamed or deleted in this very moment: then it says so
            throw new Refused(DENIED, "the phone will not list it");
        }
        Bytes b = new Bytes();
        int count = 0;
        b.d.writeInt(0);
        if (top(path)) {
            for (Map.Entry<String, File> c : volumes().entrySet()) {
                entry(b.d, c.getKey(), Os.stat(c.getValue().getPath()));
                count++;
            }
        }
        boolean storage = isStorage(dir);
        if (storage && !trashIsEmpty(new File(dir, TRASH))) {
            entry(b.d, trashName(dir), Os.stat(new File(dir, TRASH).getPath()));
            count++;
        }
        for (String name : names) {
            if (storage && name.equals(TRASH) || dir.getName().equals(TRASH) && name.equals(NO_MEDIA)) continue;
            if (notForPeople(name)) {
                dropLeftover(new File(dir, name));
                continue;
            }
            try {
                entry(b.d, name, Os.lstat(dir.getPath() + "/" + name));
                count++;
            } catch (ErrnoException gone) {
                // removed since the names were read
            }
        }
        byte[] all = b.done();
        all[0] = (byte) (count >>> 24);
        all[1] = (byte) (count >>> 16);
        all[2] = (byte) (count >>> 8);
        all[3] = (byte) count;
        return all;
    }

    private static byte[] stat(String path) throws IOException, ErrnoException, Refused {
        Bytes b = new Bytes();
        // By the computer's name for it: "Recently deleted" is called something else here.
        entry(b.d, path.substring(path.lastIndexOf('/') + 1), Os.stat(real(path).getPath()));
        return b.done();
    }

    private static byte[] stat(File f) throws IOException, ErrnoException {
        Bytes b = new Bytes();
        entry(b.d, f.getName(), Os.stat(f.getPath()));
        return b.done();
    }

    private static void entry(DataOutputStream d, String name, StructStat st) throws IOException {
        d.writeByte(OsConstants.S_ISDIR(st.st_mode) ? 1 : 2);
        d.writeLong(OsConstants.S_ISDIR(st.st_mode) ? 0 : st.st_size);
        d.writeLong(time(st));
        str(d, name);
    }

    private static void mkdir(String path) throws ErrnoException, Refused {
        File f = real(path);
        // A file that waited for its memory card asks for the card's own folder first.
        if (isStorage(f)) throw new Refused(EXISTS, "a storage of the phone's");
        Os.mkdir(f.getPath(), 0770);
        Unseen.madeFolder(f);
    }

    // ── files from the computer ─────────────────────────────────────────────

    /** A place for a file from the computer, and whether another is there now. */
    private static final class Spot {
        final File target;
        final boolean taken;

        Spot(File target, boolean taken) {
            this.target = target;
            this.taken = taken;
        }
    }

    /** A folder seen a moment ago, and the room there was in its storage. Every question to the shared storage takes 1 to 2 ms. */
    private static final class Seen {
        static final long FOR_MS = 1_500;
        final long at = SystemClock.uptimeMillis();
        long room;
    }

    private static final Map<File, Seen> SEEN = new ConcurrentHashMap<>();

    /** Where a file from the computer goes, unless something is in its way there. */
    private static Spot place(String path, long size, boolean replace) throws ErrnoException, Refused {
        File target = notTheTop(path);
        File dir = target.getParentFile();
        if (dir == null) throw new Refused(DENIED, "not a path");
        boolean taken = false;
        try {
            StructStat st = Os.lstat(target.getPath());
            if (OsConstants.S_ISDIR(st.st_mode)) throw new Refused(EXISTS, "a folder has that name");
            if (!replace) throw new Refused(EXISTS, "there is one already");
            taken = true;
        } catch (ErrnoException e) {
            if (e.errno != OsConstants.ENOENT) throw e;
        }
        Seen seen = SEEN.get(dir);
        if (seen == null || SystemClock.uptimeMillis() - seen.at > Seen.FOR_MS) {
            if (!dir.isDirectory()) throw new Refused(NOT_FOUND, "the folder is gone");
            if (SEEN.size() > 200) SEEN.clear();
            seen = new Seen();
            seen.room = free(dir);
            SEEN.put(dir, seen);
        }
        // A little is left over: a phone with none at all stops saving its own photos.
        long left = seen.room - (16L << 20) - size;
        if (left < 0 && size > 0) {
            SEEN.remove(dir);
            // Half of this very file may lie there, from a try that was cut off.
            File half = new File(target.getPath() + PART);
            if (!ARRIVING.contains(half)) half.delete();
            if (!roomFor(dir, size + (16L << 20))) throw new Refused(NO_SPACE, "the phone is full");
        } else {
            seen.room -= size;
        }
        return new Spot(target, taken);
    }

    /**
     * A small file, all of whose bytes are here. A new one is made under its
     * own name at once: half of it could be seen for a few milliseconds, where
     * a rename at the end takes the media service as long again as making it.
     * One that takes another's place still does it by a rename, so the other
     * is whole until this one is.
     */
    private static byte[] file(String path, long time, boolean replace, byte[] from, int at, int n) throws IOException, ErrnoException, Refused {
        NAMES.readLock().lock();
        try {
            return file(place(path, n, replace), time, from, at, n);
        } finally {
            NAMES.readLock().unlock();
        }
    }

    private static byte[] file(Spot spot, long time, byte[] from, int at, int n) throws IOException, ErrnoException, Refused {
        File target = spot.target;
        boolean over = spot.taken;
        File f = over ? new File(target.getPath() + PART) : target;
        if (over) ARRIVING.add(f);
        WRITING.incrementAndGet();
        boolean done = false;
        try {
            FileDescriptor fd = made(f, time);
            boolean unseen = fd != null;
            if (!unseen) fd = create(f);
            try {
                if (unseen && over) Os.ftruncate(fd, 0);
                write(fd, 0, from, at, n);
            } finally {
                Os.close(fd);
            }
            // Its own time before its name: the gallery reads both as the name appears.
            boolean timed = time <= 0 || !f.setLastModified(time);
            if (over) Os.rename(f.getPath(), target.getPath());
            if (unseen) Unseen.add(target);
            done = true;
            changed(target);
            // The phone's own storage keeps the time as it is told; a card may round it.
            if (!timed && target.getPath().startsWith(root)) return entry(target.getName(), n, time);
            return stat(target);
        } finally {
            if (!done) f.delete();
            if (over) ARRIVING.remove(f);
            WRITING.decrementAndGet();
        }
    }

    private static byte[] entry(String name, long size, long time) throws IOException {
        Bytes b = new Bytes();
        b.d.writeByte(2);
        b.d.writeLong(size);
        b.d.writeLong(time);
        str(b.d, name);
        return b.done();
    }

    /** {@code f} made past the media service and open to be written; null when that way is not to be had. */
    private static FileDescriptor made(File f, long time) throws ErrnoException {
        if (!Maker.make(f, time)) return null;
        try {
            return Os.open(f.getPath(), OsConstants.O_WRONLY, 0);
        } catch (ErrnoException e) {
            if (e.errno == OsConstants.ENOENT) return null;
            throw e;
        }
    }

    private static FileDescriptor create(File f) throws ErrnoException {
        return Os.open(f.getPath(), OsConstants.O_WRONLY | OsConstants.O_CREAT | OsConstants.O_TRUNC, 0660);
    }

    private static void write(FileDescriptor fd, long offset, byte[] from, int at, int n) throws ErrnoException, IOException, Refused {
        while (n > 0) {
            int k = Os.pwrite(fd, from, at, n, offset);
            if (k <= 0) throw new Refused(FAILED, "the phone wrote nothing");
            at += k;
            offset += k;
            n -= k;
        }
    }

    private static byte[] begin(String path, long size, long time, boolean replace) throws IOException, ErrnoException, Refused {
        NAMES.readLock().lock();
        try {
            Arriving a = new Arriving(place(path, size, replace).target, size, time, replace);
            int id = LAST.incrementAndGet();
            a.id = id;
            BEGUN.put(id, a);
            return new byte[]{(byte) (id >>> 24), (byte) (id >>> 16), (byte) (id >>> 8), (byte) id};
        } finally {
            NAMES.readLock().unlock();
        }
    }

    private static Arriving begun(int id) throws Refused {
        Arriving a = BEGUN.get(id);
        if (a == null) throw new Refused(NOT_FOUND, "that file is not being sent");
        return a;
    }

    /** A file coming in pieces, from several connections at once. */
    private static final class Arriving {
        /** The two change with the name of a folder they are in ({@link #follow}). */
        private File target;
        private File part;
        private final long size;
        private final long time;
        private final boolean replace;
        private final FileDescriptor fd;
        /** Made past the media service ({@link Maker}). */
        private final boolean unseen;
        /** The pieces that are here: the computer may send one twice, over a second way. */
        private final BitSet have = new BitSet();
        private int writing;
        private boolean closed;
        int id;

        Arriving(File target, long size, long time, boolean replace) throws ErrnoException {
            this.target = target;
            this.size = size;
            this.time = time;
            this.replace = replace;
            this.part = new File(target.getPath() + PART);
            ARRIVING.add(part);
            FileDescriptor f = null;
            boolean quiet = false;
            try {
                f = made(part, time);
                quiet = f != null;
                if (!quiet) f = create(part);
                // It may be the half of a copy that was cut off, and longer than this one is.
                else Os.ftruncate(f, 0);
            } finally {
                if (f == null) ARRIVING.remove(part);
            }
            this.fd = f;
            this.unseen = quiet;
        }

        void piece(long offset, byte[] from, int at, int n) throws IOException, ErrnoException, Refused {
            if (offset < 0 || offset % MOST != 0 || offset + n > size || n < MOST && offset + n != size) {
                throw new Refused(FAILED, "no such piece: " + n + " bytes at " + offset);
            }
            // Closed under a write, the descriptor's number may already be another file's.
            synchronized (this) {
                if (closed) throw new Refused(NOT_FOUND, "that file is not being sent");
                writing++;
            }
            boolean done = false;
            try {
                write(fd, offset, from, at, n);
                done = true;
            } finally {
                synchronized (this) {
                    if (done) have.set((int) (offset / MOST));
                    writing--;
                    notifyAll();
                }
            }
        }

        /** The folder {@code a} is called {@code b} from now on. Nobody else changes a name or makes a file meanwhile. */
        void follow(File a, File b) {
            // (Whatever has the file's own name is another one, that this one may be going to replace.)
            File to = target.equals(a) ? null : moved(target, a, b);
            if (to == null) return;
            File was = part;
            target = to;
            part = new File(to.getPath() + PART);
            ARRIVING.add(part);
            ARRIVING.remove(was);
        }

        byte[] end(boolean keep) throws IOException, ErrnoException, Refused {
            boolean whole;
            synchronized (this) {
                if (closed) throw new Refused(NOT_FOUND, "that file is not being sent");
                closed = true;
                while (writing > 0) {
                    try {
                        wait();
                    } catch (InterruptedException e) {
                        throw new IOException(e);
                    }
                }
                whole = have.cardinality() == (int) ((size + MOST - 1) / MOST);
            }
            boolean done = false;
            NAMES.readLock().lock();
            try {
                Os.close(fd);
                if (!keep) return null;
                // Half a file under its whole name is the one thing nobody would notice.
                if (!whole) throw new Refused(FAILED, "only " + have.cardinality() + " MB of " + size + " bytes came");
                if (time > 0) setTime(part, time);
                if (!replace && target.exists()) throw new Refused(EXISTS, "there is one already");
                Os.rename(part.getPath(), target.getPath());
                if (unseen) Unseen.add(target);
                done = true;
                changed(target);
                return stat(target);
            } finally {
                if (!done) part.delete();
                ARRIVING.remove(part);
                // Only now: until here it had to follow its folder.
                BEGUN.remove(id);
                NAMES.readLock().unlock();
            }
        }
    }

    /**
     * Makes a file past Android's media service.
     *
     * <p>open(2) with O_CREAT reaches the service's own half of the shared
     * storage, which writes the new file into the gallery's index then and
     * there. mknod(2) does not, and takes 1 to 3 ms where that takes 16 to 20.
     * Java has no mknod, but the phone's cpio calls it for an entry whose mode
     * names no type, and to mknod "no type" is a plain file. One cpio runs
     * while files come, and is told a name at a time.
     *
     * <p>One thread asks it, for every connection: as many names at once as are
     * wanted by then. cpio takes them in order, so when the last is there all
     * are, and only that one is looked for. (Eight connections that each looked
     * for their own held the folder's lock most of the time, and a Redmi 9A
     * made 30 files a second instead of 95.) If no file comes of it, on some
     * phone, everything is made the usual way: slower, and nothing else.
     */
    private static final class Maker {
        private static final class Wanted {
            final File file;
            final long time;
            final CountDownLatch done = new CountDownLatch(1);
            volatile boolean made;

            Wanted(File file, long time) {
                this.file = file;
                this.time = time;
            }
        }

        private static final LinkedBlockingQueue<Wanted> QUEUE = new LinkedBlockingQueue<>();
        /** How often no file came of it. */
        private static volatile int failed;

        static boolean make(File f, long time) {
            // Before Android 11 the storage has no such service, and making a file is quick.
            if (Build.VERSION.SDK_INT < 30 || failed >= 3) return false;
            Wanted w = new Wanted(f, time);
            QUEUE.add(w);
            try {
                return w.done.await(10, TimeUnit.SECONDS) && w.made;
            } catch (InterruptedException e) {
                return false;
            }
        }

        static void run() {
            Process cpio = null;
            OutputStream to = null;
            List<Wanted> now = new ArrayList<>();
            while (true) {
                now.clear();
                try {
                    Wanted first = QUEUE.poll(5, TimeUnit.SECONDS);
                    if (first == null) {
                        // Nothing for five seconds: its input ends, and with it cpio.
                        if (to != null) to.close();
                        cpio = null;
                        to = null;
                        continue;
                    }
                    now.add(first);
                    QUEUE.drainTo(now, 63);
                    boolean starts = cpio == null;
                    if (starts) {
                        // It takes the slash off a name: from the root, then.
                        cpio = new ProcessBuilder("cpio", "-i").directory(new File("/"))
                                .redirectOutput(new File("/dev/null")).redirectError(new File("/dev/null")).start();
                        to = cpio.getOutputStream();
                    }
                    for (Wanted w : now) to.write(entry(w));
                    to.flush();
                    // On a slow phone cpio itself takes a third of a second to start.
                    if (isThere(now.get(now.size() - 1).file, (starts ? 1500 : 300) + 30L * now.size())) {
                        for (Wanted w : now) w.made = true;
                    } else {
                        // With its folder gone nothing could come of it, and cpio is not to blame.
                        boolean could = now.get(now.size() - 1).file.getParentFile().isDirectory();
                        if (could && ++failed == 3) say("files: cpio makes no files here, small ones take longer");
                        // Stopped, not just left alone: one that is only late would make a file
                        // again that has been made the usual way and deleted since.
                        cpio.destroyForcibly().waitFor(3, TimeUnit.SECONDS);
                        for (Wanted w : now) w.made = isThere(w.file, 0);
                        cpio = null;
                        to = null;
                    }
                } catch (InterruptedException e) {
                    return;
                } catch (IOException e) {
                    failed++;
                    cpio = null;
                    to = null;
                } finally {
                    for (Wanted w : now) w.done.countDown();
                }
            }
        }

        private static boolean isThere(File f, long within) {
            long end = SystemClock.uptimeMillis() + within;
            for (int i = 0; ; i++) {
                LockSupport.parkNanos(i == 0 ? 300_000 : 700_000);
                try {
                    Os.lstat(f.getPath());
                    return true;
                } catch (ErrnoException e) {
                    if (e.errno != OsConstants.ENOENT || SystemClock.uptimeMillis() > end) return false;
                }
            }
        }

        /** A file for cpio ("newc"): a head of numbers in hex, the name, and nothing in it. */
        private static byte[] entry(Wanted w) {
            byte[] name = w.file.getPath().substring(1).getBytes(StandardCharsets.UTF_8);
            // Its time is set by cpio after the file is made, perhaps after ours is: so it is the same one.
            long[] head = {1, 0660, 0, 0, 1, Math.max(1, w.time / 1000), 0, 0, 0, 0, 0, name.length + 1, 0};
            StringBuilder b = new StringBuilder(110).append("070701");
            for (long n : head) for (int shift = 28; shift >= 0; shift -= 4) b.append("0123456789ABCDEF".charAt((int) (n >>> shift) & 15));
            byte[] entry = new byte[(b.length() + name.length + 1 + 3) & ~3];
            System.arraycopy(b.toString().getBytes(StandardCharsets.US_ASCII), 0, entry, 0, b.length());
            System.arraycopy(name, 0, entry, b.length(), name.length);
            return entry;
        }
    }

    /**
     * The files made past the media service ({@link Maker}), told to it when
     * the copying pauses: a folder that is new as a whole in one go, the
     * others one by one. Until then they are on the phone and not in its
     * gallery. Their names are kept in a file of ours too, in case the phone
     * is unplugged first: the next run tells them then.
     */
    private static final class Unseen {
        private static final File NOTE = new File("/data/local/tmp/oadx-files.unseen");
        private static final LinkedHashSet<File> FILES = new LinkedHashSet<>();
        /** Folders this run made: everything in them came from the computer. */
        private static final Set<File> NEW_FOLDERS = ConcurrentHashMap.newKeySet();
        private static long last;
        private static long first;
        private static FileOutputStream note;
        private static Content.Source media;

        static synchronized void add(File f) {
            last = SystemClock.uptimeMillis();
            if (FILES.isEmpty()) first = last;
            if (!FILES.add(f)) return;
            try {
                if (note == null) note = new FileOutputStream(NOTE, true);
                note.write((f.getPath() + "\n").getBytes(StandardCharsets.UTF_8));
            } catch (IOException ignored) {
                // then only this run knows
            }
        }

        static void madeFolder(File f) {
            NEW_FOLDERS.add(f);
        }

        /**
         * {@code a} is called {@code b} now. Android changes the names it
         * knows of in its gallery, and these it does not know of yet.
         */
        static synchronized void follow(File a, File b) {
            for (File f : FILES.isEmpty() ? new ArrayList<File>() : new ArrayList<>(FILES)) {
                File to = moved(f, a, b);
                if (to != null && FILES.remove(f)) add(to);
            }
            for (File d : new ArrayList<>(NEW_FOLDERS)) {
                File to = moved(d, a, b);
                if (to != null && NEW_FOLDERS.remove(d)) NEW_FOLDERS.add(to);
            }
        }

        static void run() {
            try (BufferedReader r = new BufferedReader(new FileReader(NOTE))) {
                for (String l; (l = r.readLine()) != null; ) if (new File(l).exists()) add(new File(l));
            } catch (IOException none) {
                // nothing was left over
            }
            while (true) {
                SystemClock.sleep(200);
                long now = SystemClock.uptimeMillis();
                boolean due;
                synchronized (Unseen.class) {
                    // In a pause, or every half a minute of a long copy.
                    due = !FILES.isEmpty() && (BUSY.get() == 0 && now - last > 800 || now - first > 30_000);
                }
                if (due) tellNow();
            }
        }

        static void tellNow() {
            List<File> all;
            synchronized (Unseen.class) {
                all = new ArrayList<>(FILES);
                first = SystemClock.uptimeMillis();
            }
            if (all.isEmpty()) return;
            LinkedHashSet<File> what = new LinkedHashSet<>();
            for (File f : all) {
                File at = f;
                // The topmost folder that is new: one scan of it takes in everything below.
                for (File d = f.getParentFile(); d != null && NEW_FOLDERS.contains(d); d = d.getParentFile()) at = d;
                what.add(at);
            }
            long t = SystemClock.uptimeMillis();
            int bad = 0;
            // One deleted or renamed since is none of the gallery's, or told by Android itself.
            for (File f : what) if (f.exists() && !scan(f)) bad++;
            synchronized (Unseen.class) {
                all.forEach(FILES::remove);
                if (FILES.isEmpty()) {
                    try {
                        if (note != null) note.close();
                    } catch (IOException ignored) {
                    }
                    note = null;
                    NOTE.delete();
                }
            }
            say("files: the gallery knows of " + all.size() + " new files after " + (SystemClock.uptimeMillis() - t) + " ms"
                    + (bad > 0 ? ", " + bad + " of " + what.size() + " scans failed" : ""));
        }

        private static boolean scan(File f) {
            try {
                if (media == null) media = Content.source(MediaStore.AUTHORITY);
                return media.own("scan_file", f.getPath()) != null;
            } catch (Throwable t) {
                say("files: the media service did not look at a file: " + t);
                media = null;
                return false;
            }
        }
    }

    /**
     * Another name, or another folder. Between the phone's own storage and a
     * memory card no rename reaches, so there it is a copy, and the first one
     * goes only once the second is whole.
     */
    private static void rename(String from, String to, boolean replace) throws IOException, ErrnoException, Refused {
        File a = notTheTop(from);
        File b = notTheTop(to);
        if (a.getParentFile().equals(b.getParentFile()) && a.getName().equalsIgnoreCase(b.getName())) {
            NAMES.writeLock().lock();
            try {
                renameCase(a, b);
                follow(a, b);
            } finally {
                NAMES.writeLock().unlock();
            }
            changed(b);
            return;
        }
        if (!replace && b.exists()) throw new Refused(EXISTS, "there is one already");
        if (!renamed(a, b)) {
            copyTree(a, b);
            deleteTree(a);
        }
        tidyTrash(a);
        changed(a);
        changed(b);
    }

    /** Whether it could be done by a rename: between two storages it cannot. */
    private static boolean renamed(File a, File b) throws ErrnoException {
        NAMES.writeLock().lock();
        try {
            Os.rename(a.getPath(), b.getPath());
            follow(a, b);
            return true;
        } catch (ErrnoException e) {
            if (e.errno != OsConstants.EXDEV) throw e;
            return false;
        } finally {
            NAMES.writeLock().unlock();
        }
    }

    /** What is arriving in a folder, and what the gallery is still to be told of in it, goes on where the folder is now. */
    private static void follow(File a, File b) {
        for (Arriving x : BEGUN.values()) x.follow(a, b);
        SEEN.clear();
        // What was thrown away is none of the gallery's.
        if (!inTrash(b)) Unseen.follow(a, b);
    }

    /** What {@code f} is called once {@code a} is called {@code b}: null when it is neither that nor in it. */
    private static File moved(File f, File a, File b) {
        String path = f.getPath();
        String from = a.getPath();
        if (path.equals(from)) return b;
        return path.startsWith(from + "/") ? new File(b.getPath() + path.substring(from.length())) : null;
    }

    /**
     * "a.jpg" to "A.jpg": the phone's storage takes the two names for one, so
     * it answers that it is done without doing it, and by way of a third name
     * it is done. The new name is not looked up first, not even to ask whether
     * it exists: the kernel would remember it as this same file, and a rename
     * of a file to itself is one it skips (seen on the Galaxy A13). So the
     * folder is read afterwards, and a name that did not take goes back.
     */
    private static void renameCase(File a, File b) throws ErrnoException, Refused {
        if (a.getName().equals(b.getName())) return;
        File by = new File(a.getPath() + ".renaming");
        Os.rename(a.getPath(), by.getPath());
        Os.rename(by.getPath(), b.getPath());
        String[] names = b.getParentFile().list();
        if (names == null || java.util.Arrays.asList(names).contains(b.getName())) return;
        Os.rename(by.getPath(), a.getPath());
        throw new Refused(FAILED, "the phone keeps the name as it was");
    }

    private static void copyTree(File a, File b) throws IOException, ErrnoException, Refused {
        if (a.isDirectory()) {
            Os.mkdir(b.getPath(), 0770);
            String[] names = a.list();
            if (names == null) throw new Refused(DENIED, "the phone will not list " + a.getName());
            for (String n : names) {
                // Half of a file that is still arriving is not one to copy: the computer sends it again.
                if (!n.endsWith(PART)) copyTree(new File(a, n), new File(b, n));
            }
            return;
        }
        File part = new File(b.getPath() + PART);
        ARRIVING.add(part);
        boolean whole = false;
        try (java.io.FileInputStream in = new java.io.FileInputStream(a); FileOutputStream out = new FileOutputStream(part)) {
            byte[] buf = new byte[256 * 1024];
            for (int n; (n = in.read(buf)) > 0; ) out.write(buf, 0, n);
            whole = true;
        } finally {
            if (!whole) {
                part.delete();
                ARRIVING.remove(part);
            }
        }
        setTime(part, a.lastModified());
        try {
            Os.rename(part.getPath(), b.getPath());
        } finally {
            ARRIVING.remove(part);
        }
    }

    // How a DELETE is meant.
    /** For good, and a folder only with nothing in it. */
    private static final int ONLY_ITSELF = 0;
    /** For good, with everything in it. */
    private static final int ALL_OF_IT = 1;
    /** Into {@link #TRASH}; what is in there already goes for good. */
    private static final int TO_TRASH = 2;

    /** Where it went, as the computer names it: "" when it is gone for good. */
    private static String delete(String path, int how) throws IOException, ErrnoException, Refused {
        File f = notTheTop(path);
        String went = "";
        if (how == ONLY_ITSELF) {
            // Os.remove is rmdir for a folder: one with something in it stays.
            Os.remove(f.getPath());
        } else if (how == ALL_OF_IT || inTrash(f)) {
            deleteTree(f);
        } else if (how == TO_TRASH) {
            went = toTrash(f);
        } else {
            throw new Refused(FAILED, "a delete of kind " + how);
        }
        tidyTrash(f);
        changed(f);
        return went;
    }

    private static void deleteTree(File f) throws ErrnoException, Refused {
        StructStat st = Os.lstat(f.getPath());
        if (OsConstants.S_ISDIR(st.st_mode)) {
            String[] names = f.list();
            if (names == null) throw new Refused(DENIED, "the phone will not list " + f.getName());
            for (String n : names) deleteTree(new File(f, n));
        }
        Os.remove(f.getPath());
    }

    /** The file's own time. Not worth failing a copy over where the storage will not take one. */
    private static void setTime(File f, long time) {
        f.setLastModified(time);
    }

    // ── thumbnails ──────────────────────────────────────────────────────────

    /**
     * A JPEG of a picture, a video or a song's cover, at most {@code px} on its
     * long side, made by the phone: a photo's own small preview, or one frame,
     * rather than 5 MB over the cable to be made small here.
     */
    private static byte[] thumb(String path, int px) throws Refused {
        File f = real(path);
        px = Math.max(32, Math.min(1024, px));
        Bitmap b = null;
        DECODING.acquireUninterruptibly();
        try {
            b = decode(f, kind(f.getName()), px);
            if (b == null) throw new Refused(NOT_FOUND, "no picture of it");
            int longest = Math.max(b.getWidth(), b.getHeight());
            if (longest > px) {
                float k = px / (float) longest;
                Bitmap s = Bitmap.createScaledBitmap(b, Math.max(1, Math.round(b.getWidth() * k)),
                        Math.max(1, Math.round(b.getHeight() * k)), true);
                if (s != b) b.recycle();
                b = s;
            }
            ByteArrayOutputStream out = new ByteArrayOutputStream(64 * 1024);
            b.compress(Bitmap.CompressFormat.JPEG, 82, out);
            return out.toByteArray();
        } finally {
            DECODING.release();
            if (b != null) b.recycle();
        }
    }

    private static Bitmap decode(File f, char kind, int px) {
        if (kind == ' ') return null;
        try {
            // The extractors are asked through services, which want a context to be from.
            context();
            Size size = new Size(px, px);
            switch (kind) {
                case 'i':
                    if (Build.VERSION.SDK_INT >= 29) return ThumbnailUtils.createImageThumbnail(f, size, null);
                    return sampled(f, px);
                case 'v':
                    if (Build.VERSION.SDK_INT >= 29) return ThumbnailUtils.createVideoThumbnail(f, size, null);
                    return ThumbnailUtils.createVideoThumbnail(f.getPath(), MediaStore.Images.Thumbnails.MINI_KIND);
                case 'a':
                    return Build.VERSION.SDK_INT >= 29 ? ThumbnailUtils.createAudioThumbnail(f, size, null) : null;
                default:
                    return null;
            }
        } catch (IOException | RuntimeException | OutOfMemoryError e) {
            say("files: no thumbnail of a ." + f.getName().substring(f.getName().lastIndexOf('.') + 1) + " (" + e + ")");
            return null;
        }
    }

    /** Before Android 10: decoded at the smallest whole fraction that is still large enough. */
    private static Bitmap sampled(File f, int px) {
        BitmapFactory.Options o = new BitmapFactory.Options();
        o.inJustDecodeBounds = true;
        BitmapFactory.decodeFile(f.getPath(), o);
        int sample = 1;
        while (Math.max(o.outWidth, o.outHeight) / (sample * 2) >= px) sample *= 2;
        o = new BitmapFactory.Options();
        o.inSampleSize = sample;
        return BitmapFactory.decodeFile(f.getPath(), o);
    }

    /** What a name says the file is: a picture, a video, a song, or nothing to draw. */
    private static char kind(String name) {
        int dot = name.lastIndexOf('.');
        switch (dot < 0 ? "" : name.substring(dot + 1).toLowerCase(Locale.ROOT)) {
            case "jpg": case "jpeg": case "png": case "webp": case "gif": case "bmp":
            case "heic": case "heif": case "avif": case "dng":
                return 'i';
            case "mp4": case "m4v": case "mov": case "3gp": case "mkv": case "webm": case "avi": case "ts":
                return 'v';
            case "mp3": case "m4a": case "flac": case "ogg": case "opus": case "aac": case "wma":
                return 'a';
            default:
                return ' ';
        }
    }

    // ── telling the computer what changed ───────────────────────────────────

    /** One for each computer that has the phone's files open. */
    private static final Set<Watcher> WATCHERS = ConcurrentHashMap.newKeySet();

    /**
     * The folders the computer has open, each watched with inotify: a photo
     * taken now is in the Explorer window a moment later. The computer sends
     * more folders ({@link #WATCH}) as they are opened; what it hears back is
     * only which folder to look at again.
     */
    private static final class Watcher {
        /** IN_UNMOUNT, which the kernel says unasked, and FileObserver has no name for. */
        private static final int UNMOUNTED = 0x2000;

        private final DataInputStream in;
        private final DataOutputStream out;
        /**
         * Oldest first, so the one let go for a new one is the one opened
         * longest ago. null is a folder that cannot be watched yet, like one of
         * a card that is out. Several threads use it, one at a time.
         */
        private final LinkedHashMap<String, FileObserver> watching = new LinkedHashMap<>(16, 0.75f, true);
        /** The computer's name for the phone's top folder, once it has opened that. */
        private volatile String topName;

        Watcher(DataInputStream in, DataOutputStream out) {
            this.in = in;
            this.out = out;
        }

        void run(int length) throws IOException {
            WATCHERS.add(this);
            try {
                while (true) {
                    if (length > MOST_REQUEST) throw new IOException("a path of " + length + " bytes");
                    byte[] req = new byte[length];
                    in.readFully(req);
                    watch(str(new DataInputStream(new java.io.ByteArrayInputStream(req))));
                    if (in.read() != WATCH) return;
                    length = in.readInt();
                }
            } finally {
                WATCHERS.remove(this);
                synchronized (watching) {
                    for (String p : new ArrayList<>(watching.keySet())) stop(p);
                }
            }
        }

        /** The top folder shows one memory card more now, or one less, and what is open of a card is another's or nobody's. */
        void cardsChanged() {
            anew(true);
            String top = topName;
            if (top != null) tell(top, CARD);
        }

        /** The phone's own storage was away and is there. */
        void storageIsBack() {
            anew(false);
        }

        /**
         * With a storage that goes, the watches on its folders go too. They are
         * watched anew, and whatever changed meanwhile is to be looked at.
         */
        private void anew(boolean onlyCards) {
            List<String> all = new ArrayList<>();
            synchronized (watching) {
                for (String p : watching.keySet()) if (!onlyCards || isOnCard(p)) all.add(p);
                for (String p : all) {
                    stop(p);
                    watchIt(p);
                }
            }
            for (String p : all) tell(p, "");
        }

        private void stop(String path) {
            FileObserver o = watching.remove(path);
            if (o != null) o.stopWatching();
        }

        /** What was watched is no longer that folder: deleted, or renamed. */
        private void ended(String path, FileObserver o) {
            synchronized (watching) {
                if (watching.get(path) == o) watching.remove(path);
            }
            o.stopWatching();
        }

        private void watch(String path) {
            synchronized (watching) {
                watchIt(path);
            }
        }

        private void watchIt(String path) {
            if (top(path)) topName = path;
            if (watching.get(path) != null) return;
            if (watching.size() >= WATCHES_MAX) {
                stop(watching.keySet().iterator().next());
            }
            try {
                @SuppressWarnings("deprecation")
                FileObserver o = new FileObserver(real(path).getPath(), FileObserver.CREATE | FileObserver.CLOSE_WRITE
                        | FileObserver.MOVED_TO | FileObserver.MOVED_FROM | FileObserver.DELETE
                        | FileObserver.DELETE_SELF | FileObserver.MOVE_SELF) {
                    @Override
                    public void onEvent(int event, String name) {
                        if (name != null) tell(path, name);
                        else if ((event & (FileObserver.DELETE_SELF | FileObserver.MOVE_SELF)) != 0) ended(path, this);
                        else if ((event & UNMOUNTED) != 0 && !isOnCard(path)) storageWent = true;
                    }
                };
                o.startWatching();
                watching.put(path, o);
            } catch (Refused | RuntimeException ignored) {
                // Its card may come back (anew). Any other is looked at again when it is opened again.
                watching.put(path, null);
            }
        }

        private void tell(String folder, String name) {
            // A copy of ours still arriving, or the camera's: the real name is an event of its own.
            if (notForPeople(name)) return;
            byte[] p = folder.getBytes(StandardCharsets.UTF_8);
            synchronized (out) {
                try {
                    out.writeByte(WATCH);
                    out.writeInt(p.length);
                    out.write(p);
                    out.flush();
                } catch (IOException ignored) {
                    // the computer went: its reading end notices
                }
            }
        }
    }

    // ── the storages ────────────────────────────────────────────────────────

    /** The first memory card's folder at the top; a second one is "SD card 2". (The computer knows them by it: files.rs.) */
    private static final String CARD = "SD card";
    /** The memory cards and drives in the phone, by the name of their folder at the top. */
    private static volatile Map<String, File> cards = new HashMap<>();

    /**
     * Looked up afresh, since a card can be put in or taken out. The first is
     * "SD card", and a name the phone's own storage already has gets a number.
     * One that is still in keeps its name when another goes: what the computer
     * has open or waiting under it is meant for this one.
     */
    private static synchronized Map<String, File> volumes() {
        LinkedHashMap<String, File> now = new LinkedHashMap<>();
        List<File> more = new ArrayList<>();
        File all = new File("/storage");
        File[] in = all.listFiles();
        if (in != null) {
            java.util.Arrays.sort(in);
            for (File f : in) {
                String n = f.getName();
                if (n.equals("emulated") || n.equals("self") || !isIn(f, all) || f.list() == null) continue;
                String name = null;
                for (Map.Entry<String, File> c : cards.entrySet()) if (c.getValue().equals(f)) name = c.getKey();
                if (name != null) now.put(name, f);
                else more.add(f);
            }
            for (File f : more) {
                String name = CARD;
                for (int i = 2; now.containsKey(name) || new File(root, name).exists(); i++) name = CARD + " " + i;
                now.put(name, f);
            }
        }
        cards = now;
        return now;
    }

    /**
     * Android may leave the folder of a card that was taken out, empty. One that is in has a file system of its own.
     * A link is only another name for a card that is in the list itself, and would make a second one of it: Android 16
     * has "virtual" for its card for tests, and some makers have "sdcard1" for old apps.
     */
    private static boolean isIn(File card, File above) {
        try {
            if (OsConstants.S_ISLNK(Os.lstat(card.getPath()).st_mode)) return false;
            return Os.stat(card.getPath()).st_dev != Os.stat(above.getPath()).st_dev;
        } catch (ErrnoException e) {
            return false;
        }
    }

    /** The phone's own storage went away under its watches, or was not there yet. */
    private static volatile boolean storageWent;

    /**
     * Tells the computers when a card was put in or taken out, and when the
     * phone's own storage is there again: no event of a file says so. The kernel wakes this thread each time something is mounted
     * or goes, and until then it costs nothing.
     */
    private static void watchCards() {
        try {
            StructPollfd mounts = new StructPollfd();
            mounts.fd = Os.open("/proc/self/mounts", OsConstants.O_RDONLY, 0);
            mounts.events = (short) OsConstants.POLLPRI;
            Map<String, File> before = volumes();
            if (!storageIsUp()) storageWent = true;
            while (true) {
                Os.poll(new StructPollfd[] {mounts}, storageWent ? 2_000 : -1);
                // One card is several mounts, one after the other.
                SystemClock.sleep(400);
                Map<String, File> now = volumes();
                if (!now.equals(before)) {
                    before = now;
                    say("files: memory cards in the phone now: " + now.size());
                    for (Watcher w : WATCHERS) w.cardsChanged();
                }
                if (storageWent && storageIsUp()) {
                    storageWent = false;
                    say("files: the phone's storage is there");
                    for (Watcher w : WATCHERS) w.storageIsBack();
                }
            }
        } catch (ErrnoException | RuntimeException e) {
            say("files: a card that is put in later shows once the folder is opened again (" + e + ")");
        }
    }

    /**
     * Whether this is a card's name with no such card in the phone. What is
     * still to be copied to a card that was taken out would otherwise make a
     * folder of that name in the phone's own storage, and go there.
     */
    private static boolean isMissingCard(String name) {
        if (!name.startsWith(CARD) || cards.containsKey(name) || new File(root, name).exists()) return false;
        String number = name.substring(CARD.length());
        return number.isEmpty() || number.matches(" \\d+");
    }

    private static boolean top(String path) {
        return path.isEmpty() || path.equals("/");
    }

    /** Whether the computer's path is on a memory card, one that is in or one that was. */
    private static boolean isOnCard(String path) {
        for (String p : path.split("/")) if (!p.isEmpty()) return cards.containsKey(p) || isMissingCard(p);
        return false;
    }

    /** The phone's own path for the computer's: inside one of its storages, or refused. */
    private static File real(String path) throws Refused {
        File at = null;
        for (String p : path.split("/")) {
            if (p.isEmpty()) continue;
            if (p.equals("..") || p.equals(".") || p.indexOf('\0') >= 0) throw new Refused(DENIED, "not a path");
            if (at == null) {
                File card = cards.get(p);
                if (card == null && isMissingCard(p)) throw new Refused(NO_CARD, "the card is not in the phone");
                at = card != null ? card : below(new File(root), p);
            } else {
                at = below(at, p);
            }
        }
        return at == null ? new File(root) : at;
    }

    /** {@code name} in {@code dir}; at a storage's top "Recently deleted" is {@link #TRASH}. */
    private static File below(File dir, String name) {
        return new File(dir, isStorage(dir) && name.equals(trashName(dir)) ? TRASH : name);
    }

    private static boolean isStorage(File f) {
        return f.equals(new File(root)) || cards.containsValue(f);
    }

    /** As {@link #real}, for what changes something: a storage itself is not renamed, replaced or deleted. */
    private static File notTheTop(String path) throws Refused {
        File f = real(path);
        if (isStorage(f)) throw new Refused(DENIED, "a storage of the phone's");
        return f;
    }

    // ── what the computer deleted ───────────────────────────────────────────

    private static final String NO_MEDIA = ".nomedia";

    /**
     * Moved to today's folder in its storage's trash, under its own name (a
     * number after it when the day has one already). Answers where, as the
     * computer names it, which is all an "Undo" needs.
     */
    private static String toTrash(File f) throws IOException, ErrnoException, Refused {
        Os.lstat(f.getPath());
        File storage = storageOf(f);
        File trash = new File(storage, TRASH);
        File day = new File(trash, day(0));
        if (!day.isDirectory() && !day.mkdirs()) throw new Refused(FAILED, "no folder for what is deleted");
        // The dot hides it from the gallery already; this also from programs that look into dot folders.
        new File(trash, NO_MEDIA).createNewFile();
        String name = f.getName();
        int dot = f.isDirectory() ? -1 : name.lastIndexOf('.');
        File to = new File(day, name);
        for (int i = 2; to.exists(); i++) {
            to = new File(day, dot > 0 ? name.substring(0, dot) + " (" + i + ")" + name.substring(dot) : name + " (" + i + ")");
        }
        if (!renamed(f, to)) {
            copyTree(f, to);
            deleteTree(f);
        }
        String card = "";
        for (Map.Entry<String, File> c : cards.entrySet()) if (c.getValue().equals(storage)) card = "/" + c.getKey();
        return card + "/" + trashName(storage) + "/" + day.getName() + "/" + to.getName();
    }

    private static boolean inTrash(File f) {
        for (File at = f; at != null; at = at.getParentFile()) {
            if (at.getName().equals(TRASH) && isStorage(at.getParentFile())) return true;
        }
        return false;
    }

    private static File storageOf(File f) throws Refused {
        for (File at = f; at != null; at = at.getParentFile()) if (isStorage(at)) return at;
        throw new Refused(DENIED, "in no storage of the phone's");
    }

    /** The trash's name on the computer: "Recently deleted", unless the phone has a folder of that name itself. */
    private static String trashName(File storage) {
        return new File(storage, TRASH_NAME).exists() ? TRASH_NAME + " (Open Android DeX)" : TRASH_NAME;
    }

    private static boolean trashIsEmpty(File trash) {
        String[] in = trash.list();
        return in == null || in.length == 0 || in.length == 1 && in[0].equals(NO_MEDIA);
    }

    /** After something left the trash: a folder with nothing left in it goes, and the trash with its last day. */
    private static void tidyTrash(File left) {
        if (!inTrash(left)) return;
        File at = left.getParentFile();
        // delete() takes a folder only when it is empty, which is the whole of the check.
        while (!isStorage(at.getParentFile())) {
            if (at.exists() && !at.delete()) return;
            at = at.getParentFile();
        }
        if (trashIsEmpty(at)) {
            new File(at, NO_MEDIA).delete();
            at.delete();
        }
    }

    /** The day {@code back} days ago on the phone's calendar, as its folder is called: 2026-12-24. */
    private static String day(int back) {
        Calendar c = Calendar.getInstance();
        c.add(Calendar.DAY_OF_MONTH, -back);
        return String.format(Locale.ROOT, "%04d-%02d-%02d", c.get(Calendar.YEAR), c.get(Calendar.MONTH) + 1, c.get(Calendar.DAY_OF_MONTH));
    }

    /** The days in a storage's trash, oldest first; anything not named as a day is not ours to touch. */
    private static File[] days(File storage) {
        File[] in = new File(storage, TRASH).listFiles((dir, name) -> name.matches("\\d{4}-\\d{2}-\\d{2}"));
        if (in == null) return new File[0];
        java.util.Arrays.sort(in);
        return in;
    }

    /** At the start and twice a day: what was deleted more than {@link #KEPT_DAYS} days ago goes for good. */
    private static void emptyOldTrash() {
        while (true) {
            emptyTrashBefore(new File(root), day(KEPT_DAYS));
            for (File card : cards.values()) emptyTrashBefore(card, day(KEPT_DAYS));
            SystemClock.sleep(12 * 3600_000L);
        }
    }

    private static void emptyTrashBefore(File storage, String day) {
        for (File d : days(storage)) {
            if (d.getName().compareTo(day) >= 0) break;
            try {
                deleteTree(d);
                tidyTrash(d);
            } catch (ErrnoException | Refused e) {
                say("files: could not empty " + d.getName() + ": " + e.getMessage());
            }
        }
    }

    /**
     * Whether {@code bytes} fit where {@code dir} is. What was deleted on
     * earlier days gives way, the oldest first, when that makes the room; when
     * even all of it would not, it stays.
     */
    private static boolean roomFor(File dir, long bytes) throws ErrnoException, Refused {
        long free = free(dir);
        if (free >= bytes) return true;
        File[] days = days(storageOf(dir));
        String today = day(0);
        for (File d : days) if (!d.getName().equals(today)) free += size(d);
        if (free < bytes) return false;
        for (File d : days) {
            if (d.getName().equals(today)) continue;
            deleteTree(d);
            tidyTrash(d);
            if (free(dir) >= bytes) return true;
        }
        return false;
    }

    /** What a folder's files take together. */
    private static long size(File f) {
        File[] in = f.listFiles();
        if (in == null) return f.length();
        long all = 0;
        for (File x : in) all += size(x);
        return all;
    }

    private static long free(File dir) throws ErrnoException {
        StructStatVfs fs = Os.statvfs(dir.getPath());
        return fs.f_bavail * fs.f_frsize;
    }

    // ── names that are no file to a person ──────────────────────────────────

    /** Half a copy of ours, or a file Android has in its own trash or still has open for writing. */
    private static boolean notForPeople(String name) {
        return name.endsWith(PART) || name.startsWith(".trashed-") || name.startsWith(".pending-");
    }

    /** Half a copy from a run that was killed: nobody is writing it any more. */
    private static void dropLeftover(File f) {
        if (f.getName().endsWith(PART) && !ARRIVING.contains(f) && System.currentTimeMillis() - f.lastModified() > 3600_000L) f.delete();
    }

    // ── the media store ─────────────────────────────────────────────────────

    private static final ExecutorService SCANS = Executors.newSingleThreadExecutor(r -> {
        Thread t = new Thread(r, "files-scan");
        t.setDaemon(true);
        return t;
    });

    /**
     * From Android 11 the phone's storage tells the media store itself. Before
     * it, a file written by path is not in the gallery, and one deleted by path
     * still is, until the store is told.
     */
    private static void changed(File f) {
        if (Build.VERSION.SDK_INT >= 30) return;
        SCANS.execute(() -> AppTasks.exec(15, "cmd", "activity", "broadcast", "-a",
                "android.intent.action.MEDIA_SCANNER_SCAN_FILE", "-d", Uri.fromFile(f).toString()));
    }

    // ── staying awake ───────────────────────────────────────────────────────

    /**
     * A phone with its screen off may stop its processor between packets, and
     * a copy over Wi-Fi then stalls until something wakes it. While requests
     * come a partial wake lock is held (the screen still goes off), and let go
     * ten seconds after the last.
     */
    private static void keepAwakeWhileBusy() {
        daemon("files-awake", () -> {
            PowerManager.WakeLock lock = null;
            boolean cannot = false;
            while (true) {
                try {
                    boolean busy = BUSY.get() > 0 || SystemClock.uptimeMillis() - lastBusy < 10_000 && lastBusy != 0;
                    if (busy && lock == null && !cannot) lock = wakeLock();
                    if (lock != null && busy != lock.isHeld()) {
                        if (busy) lock.acquire();
                        else lock.release();
                    }
                } catch (Throwable t) {
                    if (!cannot) say("files: no wake lock (" + t + "), a phone with its screen off may copy slowly");
                    cannot = true;
                    lock = null;
                }
                SystemClock.sleep(1_000);
            }
        });
    }

    private static PowerManager.WakeLock wakeLock() throws ReflectiveOperationException {
        PowerManager pm = (PowerManager) context().getSystemService(Context.POWER_SERVICE);
        PowerManager.WakeLock lock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "openandroiddex:files");
        lock.setReferenceCounted(false);
        // It names the system context's package, which the power service may
        // refuse from uid 2000: the shell's, as in NetRelay.
        Field pkg = PowerManager.WakeLock.class.getDeclaredField("mPackageName");
        pkg.setAccessible(true);
        pkg.set(lock, PhoneContext.SHELL_PACKAGE);
        return lock;
    }

    /** The phone's Context, once the main thread has made it. */
    private static Context context() {
        try {
            if (!CONTEXT_READY.await(5, TimeUnit.SECONDS) || context == null) throw new IllegalStateException("no context");
        } catch (InterruptedException e) {
            throw new IllegalStateException(e);
        }
        return context;
    }

    // ── small things ────────────────────────────────────────────────────────

    /** Bytes being written, and all of them at the end. */
    private static final class Bytes {
        private final ByteArrayOutputStream b = new ByteArrayOutputStream();
        final DataOutputStream d = new DataOutputStream(b);

        byte[] done() throws IOException {
            d.flush();
            return b.toByteArray();
        }
    }

    /** In milliseconds. Android 8 has no finer than whole seconds. */
    private static long time(StructStat st) {
        return Build.VERSION.SDK_INT >= 27 ? st.st_mtim.tv_sec * 1000 + st.st_mtim.tv_nsec / 1_000_000 : st.st_mtime * 1000;
    }

    /**
     * Whether the phone's own storage can be reached. A memory card taken out
     * in the middle of a copy makes Android start all of it again: for some
     * seconds no file is there, and none of them is gone.
     */
    private static boolean storageIsUp() {
        // Asked for its names: that it is a folder, the kernel still says from memory when nothing answers for it any more.
        return new File(root).list() != null;
    }

    /** Whether someone has unlocked the phone since it was started. One with no lock is unlocked by itself. */
    private static boolean wasUnlocked() {
        try {
            Process p = Runtime.getRuntime().exec(new String[] {"getprop", "sys.user.0.ce_available"});
            try (BufferedReader r = new BufferedReader(new InputStreamReader(p.getInputStream()))) {
                return "true".equals(r.readLine());
            }
        } catch (IOException e) {
            return true;
        }
    }

    private static int status(ErrnoException e) {
        int n = e.errno;
        if (n == OsConstants.ENOENT || n == OsConstants.ENOTDIR) return NOT_FOUND;
        // What a card answers that has just been taken out.
        if (n == OsConstants.ENOTCONN || n == OsConstants.ENODEV || n == OsConstants.ENXIO) return NO_CARD;
        if (n == OsConstants.EEXIST) return EXISTS;
        if (n == OsConstants.ENOSPC || n == OsConstants.EDQUOT) return NO_SPACE;
        if (n == OsConstants.EACCES || n == OsConstants.EPERM || n == OsConstants.EROFS) return DENIED;
        if (n == OsConstants.ENOTEMPTY) return NOT_EMPTY;
        return FAILED;
    }

    private static boolean timedOut(IOException e) {
        Throwable c = e.getCause();
        if (c instanceof ErrnoException) return ((ErrnoException) c).errno == OsConstants.EAGAIN;
        String m = e.getMessage();
        return m != null && (m.contains("Try again") || m.contains("EAGAIN"));
    }

    private static byte[] text(String s) {
        return (s == null ? "" : s).getBytes(StandardCharsets.UTF_8);
    }

    private static String str(DataInputStream in) throws IOException {
        byte[] b = new byte[in.readUnsignedShort()];
        in.readFully(b);
        return new String(b, StandardCharsets.UTF_8);
    }

    private static void str(DataOutputStream out, String s) throws IOException {
        byte[] b = s.getBytes(StandardCharsets.UTF_8);
        out.writeShort(b.length);
        out.write(b);
    }

    private static void close(LocalSocket s) {
        try {
            s.close();
        } catch (IOException ignored) {
        }
    }
}
