package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertEquals;
import static org.robolectric.Shadows.shadowOf;

import android.os.Looper;

import org.json.JSONException;
import org.json.JSONObject;

import java.io.BufferedReader;
import java.io.Closeable;
import java.io.IOException;
import java.io.InputStreamReader;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;

/** The Linux side of the wire: one connection to a {@link LinkShell}, over a real socket as in the phone's helper. */
final class Guest implements Closeable {

    private static final JSONObject END = new JSONObject();

    /** What the phone said without being asked, until somebody took it. */
    final List<JSONObject> events = new ArrayList<>();
    private final BlockingQueue<JSONObject> came = new LinkedBlockingQueue<>();
    private final Socket socket;
    private int asked;

    /** Connects: "link 1" has been answered with a yes. */
    Guest() throws IOException {
        assertEquals("link ok", LinkShell.verb("test", "link 1"));
        try (ServerSocket door = new ServerSocket(0, 1, InetAddress.getLoopbackAddress())) {
            socket = new Socket(door.getInetAddress(), door.getLocalPort());
            Socket phones = door.accept();
            thread(() -> {
                try (Socket s = phones) {
                    LinkShell.serve(s.getInputStream(), s.getOutputStream());
                } catch (IOException e) {
                    // it is closed either way
                }
            });
        }
        thread(() -> {
            try (BufferedReader in = new BufferedReader(new InputStreamReader(socket.getInputStream(), StandardCharsets.UTF_8))) {
                for (String line; (line = in.readLine()) != null; ) came.add(new JSONObject(line));
            } catch (IOException | JSONException e) {
                // the end
            }
            came.add(END);
        });
    }

    private static void thread(Runnable r) {
        Thread t = new Thread(r, "guest");
        t.setDaemon(true);
        t.start();
    }

    void say(String line) throws IOException {
        socket.getOutputStream().write((line + "\n").getBytes(StandardCharsets.UTF_8));
    }

    /** The next line, null when none came in time. Meanwhile the phone's main thread turns, which only does so by hand here. */
    private JSONObject next(long ms) {
        try {
            long start = System.nanoTime(), turned = start;
            while (turned - start < TimeUnit.MILLISECONDS.toNanos(ms)) {
                JSONObject o = came.poll(5, TimeUnit.MILLISECONDS);
                if (o != null) return o;
                long t = System.nanoTime();
                shadowOf(Looper.getMainLooper()).idleFor(t - turned, TimeUnit.NANOSECONDS);
                turned = t;
            }
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
        return null;
    }

    /** The answer to a question, whatever else is said before it. */
    JSONObject ask(String what, Object... fields) throws Exception {
        JSONObject q = new JSONObject().put("t", what).put("id", ++asked);
        for (int i = 0; i < fields.length; i += 2) q.put((String) fields[i], fields[i + 1]);
        say(q.toString());
        for (JSONObject o; (o = next(15_000)) != null && o != END; events.add(o)) {
            if (o.getString("t").equals("re") && o.optInt("id") == asked) return o;
        }
        throw new AssertionError("no answer to " + what);
    }

    /** The next event of a kind, which has to come. */
    JSONObject event(String kind) throws Exception {
        JSONObject o = event(kind, 15_000);
        if (o == null) throw new AssertionError("never said: " + kind);
        return o;
    }

    /** Whether nothing of a kind is said for a moment. */
    boolean silent(String kind) throws Exception {
        return event(kind, 500) == null;
    }

    private JSONObject event(String kind, long ms) throws Exception {
        for (int i = 0; ; i++) {
            if (i == events.size()) {
                JSONObject o = next(ms);
                if (o == null || o == END) return null;
                events.add(o);
            }
            if (events.get(i).getString("t").equals(kind)) return events.remove(i);
        }
    }

    /** Whether the phone hung up. */
    boolean ended() {
        for (JSONObject o; (o = next(15_000)) != null; ) if (o == END) return true;
        return false;
    }

    @Override
    public void close() throws IOException {
        socket.close();
        ended();
    }
}
