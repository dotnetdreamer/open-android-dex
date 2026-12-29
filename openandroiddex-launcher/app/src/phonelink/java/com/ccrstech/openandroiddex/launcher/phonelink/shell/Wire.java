package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import org.json.JSONException;
import org.json.JSONObject;

import java.io.BufferedInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayDeque;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.RejectedExecutionException;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;

/**
 * One connection of the wire: JSON objects, one a line, both ways. What it is
 * asked is answered on threads of its own, and what it says waits in a queue
 * of its own, so one that sends rubbish, asks too much or stops reading
 * disturbs nobody else: too long a line, too long a queue or too long a sleep
 * ends it.
 */
final class Wire {

    static final int LINE_MOST = 2 << 20;
    /** What may wait for a reader that is slow, and how long one line may, before it counts as gone. */
    private static final int WAITING_MOST = 8 << 20;
    private static final long ASLEEP_MS = 30_000;
    private static final int ASKED_MOST = 64;

    interface Answers {
        /** The answer's own fields, or a refusal thrown; null when it was given already ({@link Wire#answer}). */
        JSONObject answer(Wire w, String what, JSONObject question) throws Exception;

        /** Pictures take their time: words do not wait behind them. */
        boolean slow(String what);

        /** Its answer is on its way: what comes right after it. */
        void answered(Wire w, String what, JSONObject question);
    }

    private final InputStream in;
    private final OutputStream out;
    private final Answers answers;
    private final ArrayDeque<byte[]> waiting = new ArrayDeque<>();
    private int waitingBytes;
    /** Since when the line that is being written is, 0: none is. */
    private long writing;
    private boolean over;
    /** It said hello, and has its answer: events are for it from then on. */
    volatile boolean greeted;

    Wire(InputStream in, OutputStream out, Answers answers) {
        this.in = new BufferedInputStream(in, 16384);
        this.out = out;
        this.answers = answers;
    }

    /** Until the other side goes. */
    void run() {
        ThreadPoolExecutor words = lane(1), pictures = lane(2);
        Thread writer = new Thread(this::write, "link-write");
        writer.setDaemon(true);
        writer.start();
        try {
            String line;
            while ((line = line(in)) != null) take(line, words, pictures);
        } catch (IOException e) {
            // the other side went, or sent a line that never ends
        } finally {
            words.shutdownNow();
            pictures.shutdownNow();
            end();
        }
    }

    private static ThreadPoolExecutor lane(int wide) {
        ThreadPoolExecutor e = new ThreadPoolExecutor(wide, wide, 5, TimeUnit.SECONDS, new LinkedBlockingQueue<>(ASKED_MOST), r -> {
            Thread t = new Thread(r, "link-answer");
            t.setDaemon(true);
            return t;
        });
        e.allowCoreThreadTimeOut(true);
        return e;
    }

    private void take(String line, ThreadPoolExecutor words, ThreadPoolExecutor pictures) {
        JSONObject q;
        try {
            q = new JSONObject(line);
        } catch (JSONException | StackOverflowError e) {
            return;
        }
        String what = q.optString("t");
        long id = q.optLong("id", -1);
        if (what.isEmpty() || id < 0) return;
        try {
            (answers.slow(what) ? pictures : words).execute(() -> asked(what, id, q));
        } catch (RejectedExecutionException full) {
            refuse(id, new Refused("busy", "too many questions"));
        }
    }

    /** Whatever goes wrong here is an answer too: an exception that nobody catches ends the whole helper. */
    private void asked(String what, long id, JSONObject q) {
        try {
            JSONObject a = answers.answer(this, what, q);
            if (a != null) answer(id, a);
        } catch (Refused e) {
            refuse(id, e);
        } catch (Throwable e) {
            // The other side went in the middle of it ({@link #run}): no failure, and nobody waits for the answer.
            if (Thread.currentThread().isInterrupted()) return;
            LinkShell.log(what + ": " + LinkShell.kind(e));
            refuse(id, new Refused("internal", e.getClass().getSimpleName()));
        }
        try {
            answers.answered(this, what, q);
        } catch (Throwable e) {
            LinkShell.log("after " + what + ": " + LinkShell.kind(e));
        }
    }

    /** {@code a} as the answer to question {@code id}. */
    void answer(long id, JSONObject a) throws JSONException, Refused {
        if (!say(a.put("t", "re").put("id", id).put("ok", true))) throw new Refused("toolong", "more than a line holds");
    }

    private void refuse(long id, Refused e) {
        try {
            JSONObject a = new JSONObject().put("t", "re").put("id", id).put("ok", false).put("error", e.code).put("why", e.getMessage());
            say(e.field == null ? a : a.put(e.field, e.value));
        } catch (JSONException x) {
            throw new IllegalStateException(x);
        }
    }

    /**
     * {@code o} as it goes out, and as long as it is then: its letters and
     * what JSON makes of them are different numbers, and strangers write what
     * is in it. Android's JSON puts a backslash before every slash, which
     * nobody needs, and pictures are full of slashes.
     */
    static byte[] line(JSONObject o) {
        return (o.toString().replace("\\/", "/") + "\n").getBytes(StandardCharsets.UTF_8);
    }

    /** False, and nothing said, when that is more than a line may hold: the other side would end the connection over it. */
    boolean say(JSONObject o) {
        byte[] line = line(o);
        if (line.length > LINE_MOST) return false;
        synchronized (waiting) {
            if (over) return true;
            waiting.add(line);
            waitingBytes += line.length;
            boolean asleep = writing != 0 && now() - writing > ASLEEP_MS;
            if (!asleep && waitingBytes <= WAITING_MOST) {
                waiting.notifyAll();
                return true;
            }
        }
        end();
        return true;
    }

    private static long now() {
        return TimeUnit.NANOSECONDS.toMillis(System.nanoTime());
    }

    private void write() {
        try {
            while (true) {
                byte[] next;
                synchronized (waiting) {
                    writing = 0;
                    while (waiting.isEmpty() && !over) waiting.wait();
                    if (over) return;
                    next = waiting.poll();
                    waitingBytes -= next.length;
                    writing = now();
                }
                out.write(next);
                out.flush();
            }
        } catch (IOException | InterruptedException e) {
            end();
        }
    }

    /** From either side; {@link #run} returns. */
    void end() {
        synchronized (waiting) {
            over = true;
            waiting.clear();
            waiting.notifyAll();
        }
        try {
            in.close();
        } catch (IOException e) {
            // closed already
        }
        try {
            out.close();
        } catch (IOException e) {
            // closed already
        }
    }

    /** The next line, null at the end; one longer than allowed is an IOException. */
    static String line(InputStream in) throws IOException {
        ByteArrayOutputStream b = new ByteArrayOutputStream(256);
        int c;
        while ((c = in.read()) >= 0) {
            if (c == '\n') return new String(b.toByteArray(), StandardCharsets.UTF_8);
            if (b.size() >= LINE_MOST) throw new IOException("a line without an end");
            b.write(c);
        }
        return null;
    }
}
