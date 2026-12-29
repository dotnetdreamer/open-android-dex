package com.ccrstech.openandroiddex.launcher;

import android.content.Context;

import java.io.BufferedReader;
import java.io.Closeable;
import java.io.File;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.security.MessageDigest;
import java.util.Base64;
import java.util.List;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.Callable;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.Function;
import java.util.stream.Collectors;
import java.util.stream.IntStream;

/**
 * The helper on the phone, for tests without one: the real greeting over a real
 * loopback socket, with the key where the app looks for it, and after that the
 * test's own answers. {@code link 1} makes a connection the test then speaks on.
 */
public final class FakeHelper implements Closeable {

    /** A connection that carries the texts, as the helper sees it. */
    public static final class Link implements Closeable {
        private final Socket socket;
        private final BlockingQueue<String> lines = new LinkedBlockingQueue<>();
        volatile boolean ended;

        Link(Socket socket) {
            this.socket = socket;
        }

        /** The next line the app passed on, or null after two seconds of nothing. */
        public String next() throws InterruptedException {
            return lines.poll(30, TimeUnit.SECONDS);
        }

        public void say(String line) throws IOException {
            raw(line + "\n");
        }

        /** Any piece of a line. */
        public void raw(String piece) throws IOException {
            socket.getOutputStream().write(piece.getBytes(StandardCharsets.UTF_8));
            socket.getOutputStream().flush();
        }

        public boolean ended() {
            return ended;
        }

        @Override
        public void close() throws IOException {
            socket.close();
        }
    }

    /** This app as one that the phone knows from Wireless debugging: its key, as the phone's own list has it. */
    public static String paired(Context ctx) throws Exception {
        File dir = PhoneHelperStart.dir(ctx);
        String line = AdbWire.Keys.inFile(new File(dir, "adbkey")).line("a name");
        Files.write(new File(dir, "paired").toPath(), "adb-0123-abc".getBytes(StandardCharsets.UTF_8));
        byte[] sum = MessageDigest.getInstance("MD5").digest(Base64.getDecoder().decode(line.split(" ")[0]));
        return IntStream.range(0, sum.length).mapToObj(i -> String.format("%02X", sum[i])).collect(Collectors.joining(":"));
    }

    /** ...and has been for so long. */
    public static void pairedDaysAgo(Context ctx, int days) {
        File f = new File(PhoneHelperStart.dir(ctx), "paired");
        if (!f.setLastModified(System.currentTimeMillis() - TimeUnit.DAYS.toMillis(days))) throw new AssertionError(f);
    }

    /** It is written down that Wireless debugging was switched on for this app, and when it goes off again. */
    public static boolean switchOffIsPlanned(Context ctx) {
        File dir = PhoneHelperStart.dir(ctx);
        return new File(dir, "switched-on").isFile() && new File(dir, "switch-off-at").isFile();
    }

    /** Wireless debugging has been on for this app for a minute. */
    public static void switchedOnAMinuteAgo(Context ctx) {
        File f = new File(PhoneHelperStart.dir(ctx), "switched-on");
        if (!f.setLastModified(System.currentTimeMillis() - 60_000)) throw new AssertionError(f);
    }

    /** The app's process has died, and the two minutes are over when it is started again. */
    public static void twoMinutesLater(Context ctx) throws IOException {
        PhoneHelperStart.processDiedForTest();
        Files.write(new File(PhoneHelperStart.dir(ctx), "switch-off-at").toPath(),
                String.valueOf(System.currentTimeMillis() - 1000).getBytes(StandardCharsets.UTF_8));
        PhoneHelperStart.resume(ctx);
    }

    /** Waits for what another thread does, or for an answer that a busy computer is late with: a minute at most. */
    public static void until(String what, Callable<Boolean> there) throws Exception {
        for (long end = System.nanoTime() + TimeUnit.SECONDS.toNanos(60); !there.call(); Thread.sleep(20)) {
            if (System.nanoTime() > end) throw new AssertionError(what);
        }
    }

    /** Everything asked on any connection before it became a link. */
    public final List<String> asked = new CopyOnWriteArrayList<>();
    public final BlockingQueue<Link> links = new LinkedBlockingQueue<>();
    /** What it says to a line; null for nothing. "link ok" opens the link. */
    public volatile Function<String, String> answers = line -> line.equals("link 1") ? "link ok" : "error unknown " + line;
    public volatile int protocol = PhoneHelper.PROTOCOL;
    /** So many of the next callers hear nothing at all, as from a phone that has no time. */
    public final AtomicInteger silent = new AtomicInteger();

    private final ServerSocket server;
    private final byte[] key;
    private final List<Socket> open = new CopyOnWriteArrayList<>();

    public FakeHelper(Context ctx) throws IOException {
        server = new ServerSocket(0, 50, InetAddress.getLoopbackAddress());
        StringBuilder hex = new StringBuilder();
        while (hex.length() < 64) hex.append(Integer.toHexString((int) (Math.random() * 16)));
        key = hex.toString().getBytes(StandardCharsets.UTF_8);
        File f = PhoneHelperLink.keyFile(ctx);
        f.getParentFile().mkdirs();
        Files.write(f.toPath(), (server.getLocalPort() + " " + hex + "\n").getBytes(StandardCharsets.UTF_8));
        thread(() -> {
            while (true) {
                Socket s;
                try {
                    s = server.accept();
                } catch (IOException closed) {
                    return;
                }
                open.add(s);
                if (silent.getAndUpdate(n -> Math.max(0, n - 1)) == 0) thread(() -> serve(s));
            }
        });
    }

    private void serve(Socket s) {
        Link link = null;
        try {
            OutputStream out = s.getOutputStream();
            BufferedReader in = new BufferedReader(new InputStreamReader(s.getInputStream(), StandardCharsets.UTF_8));
            String mine = PhoneHelper.challenge();
            say(out, "helper " + protocol + " " + mine);
            String[] w = String.valueOf(in.readLine()).split(" ");
            if (w.length != 3 || !PhoneHelper.same(w[1], PhoneHelper.proof(key, "app", mine))) return;
            say(out, "ok " + PhoneHelper.proof(key, "helper", w[2]) + " on 34");
            for (String line; (line = in.readLine()) != null; ) {
                if (link != null) {
                    link.lines.add(line);
                    continue;
                }
                asked.add(line);
                if (line.equals("quit")) {
                    close();
                    return;
                }
                String said = answers.apply(line);
                if (said == null) continue;
                say(out, said);
                if (said.equals("link ok")) links.add(link = new Link(s));
            }
        } catch (IOException gone) {
            // the other side's end
        } finally {
            if (link != null) link.ended = true;
            try {
                s.close();
            } catch (IOException ignored) {
                // closed
            }
        }
    }

    private static void say(OutputStream out, String line) throws IOException {
        out.write((line + "\n").getBytes(StandardCharsets.UTF_8));
        out.flush();
    }

    /** What was asked, once it is that many lines: the app does not wait for the last one to be heard. */
    public List<String> asked(int lines) throws InterruptedException {
        for (int i = 0; i < 600 && asked.size() < lines; i++) Thread.sleep(50);
        return asked;
    }

    /** The next link, or null when none comes. */
    public Link link() throws InterruptedException {
        return links.poll(30, TimeUnit.SECONDS);
    }

    /** Dies, with every connection it has. */
    @Override
    public void close() {
        try {
            server.close();
            for (Socket s : open) s.close();
        } catch (IOException ignored) {
            // closed
        }
    }

    private static void thread(Runnable r) {
        Thread t = new Thread(r, "fake-helper");
        t.setDaemon(true);
        t.start();
    }
}
