package com.ccrstech.openandroiddex.launcher.phonelink;

import org.json.JSONException;
import org.json.JSONObject;

import java.io.BufferedReader;
import java.io.Closeable;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;

/** Our program in Linux as the app sees it: a caller at the door, which reads and writes lines. */
final class FakeGuest implements Closeable {

    /** The door over loopback, since Android's abstract sockets are the phone's alone. */
    static final class Door implements LinkServer.Door {
        final ServerSocket server = new ServerSocket(0, 50, InetAddress.getLoopbackAddress());
        /** The next caller is on the desktop. */
        volatile boolean desktop = true;

        Door() throws IOException {
        }

        @Override
        public LinkServer.Caller accept() throws IOException {
            Socket s = server.accept();
            boolean onDesktop = desktop;
            return new LinkServer.Caller() {
                @Override
                public InputStream in() throws IOException {
                    return s.getInputStream();
                }

                @Override
                public OutputStream out() throws IOException {
                    return s.getOutputStream();
                }

                @Override
                public boolean onDesktop() {
                    return onDesktop;
                }

                @Override
                public void close() throws IOException {
                    s.close();
                }
            };
        }

        @Override
        public void close() throws IOException {
            server.close();
        }
    }

    private final Socket socket;
    private final BlockingQueue<String> lines = new LinkedBlockingQueue<>();
    volatile boolean hungUp;

    /** {@code reads}: false for a program that hangs and takes nothing in. */
    FakeGuest(Door door, boolean reads) throws IOException {
        socket = new Socket(InetAddress.getLoopbackAddress(), door.server.getLocalPort());
        if (!reads) return;
        Thread t = new Thread(() -> {
            try (BufferedReader in = new BufferedReader(new InputStreamReader(socket.getInputStream(), StandardCharsets.UTF_8))) {
                for (String line; (line = in.readLine()) != null; ) lines.add(line);
            } catch (IOException gone) {
                // hung up
            }
            hungUp = true;
        }, "fake-guest");
        t.setDaemon(true);
        t.start();
    }

    FakeGuest(Door door) throws IOException {
        this(door, true);
    }

    void say(String line) throws IOException {
        socket.getOutputStream().write((line + "\n").getBytes(StandardCharsets.UTF_8));
        socket.getOutputStream().flush();
    }

    /** The next line; null when none comes, which a computer busy with other things takes long to be sure of. */
    String next() throws InterruptedException {
        return lines.poll(30, TimeUnit.SECONDS);
    }

    /** What comes within this time; null for nothing. */
    String within(long ms) throws InterruptedException {
        return lines.poll(ms, TimeUnit.MILLISECONDS);
    }

    /** The next line, which has to say how the link stands: its state. */
    String state() throws InterruptedException, JSONException {
        String line = next();
        if (line == null) return "nothing said";
        JSONObject o = new JSONObject(line);
        return "link".equals(o.optString("t")) ? o.optString("state") : line;
    }

    /**
     * How the link stands after "starting". Only how it stands now is told: on a busy
     * computer that word may be over before anyone has listened.
     */
    String stateAfterStarting() throws InterruptedException, JSONException {
        String state = state();
        return "starting".equals(state) ? state() : state;
    }

    @Override
    public void close() throws IOException {
        socket.close();
    }
}
