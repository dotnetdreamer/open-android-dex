package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import java.io.BufferedReader;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.RandomAccessFile;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * Which texts were handed to Android, on the phone's disk, so that none is
 * sent twice. The helper can go at any moment (the cable pulled on some
 * phones, a restart), and Android tells what became of a text only to the
 * process that handed it over. So each is written down BEFORE it is handed
 * over: a later helper that is asked for the same one knows it went out, or at
 * least that nobody can say it did not. And one that is not here was not
 * handed over, as long as the journal goes back far enough: so its first line
 * says since when it has them all, and in which form ({@link #line}).
 *
 * <p>No words, names or numbers: the guest's own random id, the times, the
 * state, the row, and what the text is known again by ({@link Going#mark}).
 * Readable to the shell only, a week kept, gone with {@link #delete}.
 */
final class Journal {

    private static final long KEEP_MS = 7 * 24 * 3600_000L;
    private static final int KEEP_MOST = 500;
    /** The state of one Android would not take after all: the guest may ask for it again. */
    static final String REFUSED = "refused";
    /** The number is the form's: a line that says something else than before needs another number here. */
    private static final String FIRST = "since", SINCE = FIRST + "/2 ";

    private final File file;
    private long since;

    Journal(File file) {
        this.file = file;
    }

    /**
     * What earlier helpers handed over, the oldest first; the file made short
     * again. One from later than now stays: the clock was ahead when it went,
     * and it went all the same.
     */
    List<Going> read(long now) {
        Map<String, Going> last = new LinkedHashMap<>();
        // No journal yet, or one that says nothing about it that can be read here: from here on.
        since = now;
        try (BufferedReader in = new BufferedReader(new InputStreamReader(new FileInputStream(file), StandardCharsets.UTF_8))) {
            for (String line; (line = in.readLine()) != null; ) {
                if (line.startsWith(SINCE)) since = since(line, now);
                // Another version's, and what its lines mean is not known here.
                else if (line.startsWith(FIRST)) break;
                Going g = parse(line);
                if (g == null) continue;
                last.remove(g.cid);
                if (g.state().equals(REFUSED)) continue;
                if (now - g.handed < KEEP_MS) last.put(g.cid, g);
                else dropped(g);
            }
        } catch (FileNotFoundException e) {
            // the first helper that serves texts here
        } catch (IOException e) {
            since = now;
            return new ArrayList<>(last.values());
        }
        List<Going> l = new ArrayList<>(last.values());
        while (l.size() > KEEP_MOST) dropped(l.remove(0));
        rewrite(l);
        return l;
    }

    private static long since(String line, long now) {
        try {
            return Long.parseLong(line.substring(SINCE.length()));
        } catch (NumberFormatException e) {
            return now;
        }
    }

    private void dropped(Going g) {
        since = Math.max(since, g.handed + 1);
    }

    /**
     * Whether a text that was asked for at {@code when} for the first time
     * would be here, had it been handed over. Nobody can say that of a time
     * that is still to come: the clock was ahead then, and is not any more.
     */
    boolean goesBackTo(long when, long now) {
        return when >= since && when <= now;
    }

    private void rewrite(List<Going> l) {
        File next = new File(file.getPath() + ".new");
        StringBuilder b = new StringBuilder(SINCE).append(since).append('\n');
        for (Going g : l) b.append(line(g));
        next.delete();
        if (!append(next, b.toString())) return;
        try {
            Files.move(next.toPath(), file.toPath(), StandardCopyOption.REPLACE_EXISTING);
        } catch (IOException e) {
            // The long one is as true.
            next.delete();
        }
    }

    /** {@code g} as it is now, on the disk before this returns; false when it could not be written. */
    boolean write(Going g) {
        return append(file, line(g));
    }

    void delete() {
        file.delete();
    }

    /** All of it, or nothing: a disk can be full in the middle of a line, and with half of one before it the next could not be read either. */
    private static boolean append(File to, String lines) {
        try (RandomAccessFile f = new RandomAccessFile(to, "rw")) {
            to.setReadable(false, false);
            to.setReadable(true, true);
            long end = f.length();
            f.seek(Math.max(0, end - 1));
            // One whose helper ended while it wrote.
            boolean cut = end > 0 && f.read() != '\n';
            try {
                f.write(((cut ? "\n" : "") + lines).getBytes(StandardCharsets.UTF_8));
                f.getFD().sync();
                return true;
            } catch (IOException e) {
                f.setLength(end);
                return false;
            }
        } catch (IOException e) {
            return false;
        }
    }

    static String line(Going g) {
        return g.handed + " " + g.cid + " " + g.state() + " " + g.thread + " " + g.segments + " " + (g.hidden ? -g.row : g.row) + " " + g.written + " "
                + g.mark + " " + (g.why() == null ? "-" : g.why()) + "\n";
    }

    /** Null for a line that was cut off, or is none of ours. */
    static Going parse(String line) {
        String[] w = line.split(" ");
        if (w.length != 9) return null;
        try {
            int segments = Integer.parseInt(w[4]);
            if (segments < 1 || segments > 255) return null;
            // One the shell may not see has a minus before it.
            long row = Long.parseLong(w[5]);
            Going g = Going.known(w[1], Long.parseLong(w[3]), segments, Long.parseLong(w[0]), Integer.parseInt(w[7]), w[2], w[8].equals("-") ? null : w[8]);
            g.at(Math.abs(row), Long.parseLong(w[6]));
            g.hidden = row < 0;
            return g;
        } catch (NumberFormatException e) {
            return null;
        }
    }

    /** A cid as the guest makes them; anything else could not be written on a line. */
    static boolean goodCid(String cid) {
        return cid != null && cid.matches("[A-Za-z0-9_.:-]{8,64}");
    }
}
