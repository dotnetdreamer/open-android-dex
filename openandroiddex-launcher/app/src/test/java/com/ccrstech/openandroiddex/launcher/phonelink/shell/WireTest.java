package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import org.json.JSONObject;
import org.junit.After;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

import java.io.BufferedReader;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.io.PrintStream;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/** One connection and its bad manners, over a socket like the helper's own. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 35)
public class WireTest implements Wire.Answers {

    private final List<Socket> all = new ArrayList<>();
    private final CountDownLatch held = new CountDownLatch(1);
    private final CompletableFuture<Thread> waits = new CompletableFuture<>();

    /** One side of a connection, and the wire at the other. */
    private final class Guest {
        final Socket s;
        final Wire wire;
        final Thread run;
        final BufferedReader in;
        final OutputStream out;

        Guest() throws IOException {
            try (ServerSocket door = new ServerSocket(0, 1, InetAddress.getLoopbackAddress())) {
                s = new Socket(door.getInetAddress(), door.getLocalPort());
                Socket there = door.accept();
                all.add(s);
                all.add(there);
                wire = new Wire(there.getInputStream(), there.getOutputStream(), WireTest.this);
            }
            s.setSoTimeout(10_000);
            in = new BufferedReader(new InputStreamReader(s.getInputStream(), StandardCharsets.UTF_8));
            out = s.getOutputStream();
            run = new Thread(wire::run);
            run.start();
        }

        void say(String line) throws IOException {
            out.write((line + "\n").getBytes(StandardCharsets.UTF_8));
        }

        JSONObject hear() throws Exception {
            return new JSONObject(in.readLine());
        }

        boolean ended() throws InterruptedException {
            run.join(10_000);
            return !run.isAlive();
        }
    }

    @Override
    public JSONObject answer(Wire w, String what, JSONObject q) throws Exception {
        switch (what) {
            case "echo":
                return new JSONObject().put("said", q.get("say"));
            case "refuse":
                throw new Refused("busy", "later").with("wait", 5);
            case "break":
                throw new IllegalStateException("with words of somebody in it");
            case "missing":
                // What a class says that this release of Android has not.
                throw new NoSuchMethodError("with words of somebody in it");
            case "big":
                return new JSONObject().put("data", "x".repeat(1 << 20));
            case "huge":
                return new JSONObject().put("data", "\u0001".repeat(1 << 20));
            case "itself":
                w.answer(q.getLong("id"), new JSONObject().put("said", "already"));
                return null;
            case "photo":
                held.await(10, TimeUnit.SECONDS);
                return new JSONObject();
            case "store":
                // As one waits for the phone's stores, which take their time.
                waits.complete(Thread.currentThread());
                return Store.of(new CompletableFuture<>());
            default:
                throw new Refused("unsupported", what);
        }
    }

    @Override
    public boolean slow(String what) {
        return what.equals("photo");
    }

    @Override
    public void answered(Wire w, String what, JSONObject q) {
        if (what.equals("echo") && q.has("then")) w.say(new JSONObject());
        if (q.has("break")) throw new IllegalStateException("after the answer");
    }

    @After
    public void close() throws IOException {
        held.countDown();
        for (Socket s : all) s.close();
    }

    @Test
    public void questionsAndAnswers() throws Exception {
        Guest g = new Guest();
        g.say("{\"t\":\"echo\",\"id\":7,\"say\":\"żółw \uD83D\uDE00\\n\"}");
        JSONObject a = g.hear();
        assertEquals("re", a.getString("t"));
        assertEquals(7, a.getInt("id"));
        assertTrue(a.getBoolean("ok"));
        assertEquals("żółw \uD83D\uDE00\n", a.getString("said"));
        g.say("{\"t\":\"refuse\",\"id\":8}");
        a = g.hear();
        assertFalse(a.getBoolean("ok"));
        assertEquals("busy", a.getString("error"));
        assertEquals(5, a.getInt("wait"));
        g.say("{\"t\":\"break\",\"id\":9}");
        a = g.hear();
        assertEquals("internal", a.getString("error"));
        assertFalse("what it was about stays here", a.toString().contains("somebody"));
        g.say("{\"t\":\"missing\",\"id\":10}");
        assertEquals("internal", g.hear().getString("error"));
        g.say("{\"t\":\"echo\",\"id\":11,\"say\":\"x\",\"break\":true}");
        assertEquals(11, g.hear().getInt("id"));
        g.say("{\"t\":\"echo\",\"id\":12,\"say\":\"still here\"}");
        assertEquals(12, g.hear().getInt("id"));
        g.s.shutdownOutput();
        assertTrue(g.ended());
    }

    /** The line would be longer than a line may be: a word about that, and the connection goes on. */
    @Test
    public void anAnswerThatIsTooLong() throws Exception {
        Guest g = new Guest();
        g.say("{\"t\":\"huge\",\"id\":1}");
        JSONObject a = g.hear();
        assertEquals(1, a.getInt("id"));
        assertEquals("toolong", a.getString("error"));
        assertFalse("nor an event", g.wire.say(new JSONObject().put("t", "new").put("text", "\u0001".repeat(1 << 20))));
        g.say("{\"t\":\"itself\",\"id\":2}");
        assertEquals("already", g.hear().getString("said"));
        g.say("{\"t\":\"echo\",\"id\":3,\"say\":\"still here\"}");
        assertEquals("once", 3, g.hear().getInt("id"));
    }

    /** Android's JSON writes "\/" for every slash, and pictures have many. */
    @Test
    public void slashesAsTheyAre() throws Exception {
        assertEquals("{\"a\":\"/\"}\n", new String(Wire.line(new JSONObject().put("a", "/")), StandardCharsets.UTF_8));
        for (String s : new String[]{"\\/", "\\\\/", "/\\", "\\", "\"/\"", "a\n/\t//"}) {
            String line = new String(Wire.line(new JSONObject().put("a", s)), StandardCharsets.UTF_8);
            assertEquals(line, s, new JSONObject(line).getString("a"));
        }
    }

    @Test
    public void goneInTheMiddleOfAnAnswer() throws Exception {
        PrintStream out = System.out;
        ByteArrayOutputStream log = new ByteArrayOutputStream();
        System.setOut(new PrintStream(log, true));
        try {
            Guest g = new Guest();
            g.say("{\"t\":\"break\",\"id\":1}");
            g.hear();
            assertTrue("a failure is in the log", log.toString().contains("texts: break"));
            g.say("{\"t\":\"store\",\"id\":2}");
            Thread t = waits.get(10, TimeUnit.SECONDS);
            g.s.close();
            assertTrue(g.ended());
            t.join(10_000);
            assertFalse("it was given up", t.isAlive());
            assertFalse("and that is no failure", log.toString().contains("texts: store"));
        } finally {
            System.setOut(out);
        }
    }

    @Test
    public void rubbishIsNothing() throws Exception {
        Guest g = new Guest();
        for (String junk : new String[]{"", " ", "nonsense", "{", "[1,2]", "{}", "{\"t\":5}", "{\"t\":\"echo\"}", "{\"id\":7}", "{\"t\":\"echo\",\"id\":-3}", "\u0000\uFFFF", "[".repeat(200_000)}) g.say(junk);
        g.say("{\"t\":\"echo\",\"id\":1,\"say\":\"still here\"}");
        JSONObject a;
        do a = g.hear(); while (a.getInt("id") != 1);
        assertEquals("still here", a.getString("said"));
    }

    @Test
    public void aLineWithoutAnEnd() throws Exception {
        Guest g = new Guest();
        byte[] mb = "y".repeat(1 << 20).getBytes(StandardCharsets.UTF_8);
        try {
            for (int i = 0; i < 4; i++) g.out.write(mb);
        } catch (IOException e) {
            // hung up on before all of it was said
        }
        assertTrue(g.ended());
    }

    @Test
    public void picturesDoNotHoldUpWords() throws Exception {
        Guest g = new Guest();
        for (int i = 0; i < 10; i++) g.say("{\"t\":\"photo\",\"id\":" + (100 + i) + "}");
        g.say("{\"t\":\"echo\",\"id\":1,\"say\":\"\"}");
        assertEquals(1, g.hear().getInt("id"));
        held.countDown();
        for (int i = 0; i < 10; i++) assertTrue(g.hear().getInt("id") >= 100);
    }

    @Test
    public void tooManyQuestions() throws Exception {
        Guest g = new Guest();
        for (int i = 0; i < 80; i++) g.say("{\"t\":\"photo\",\"id\":" + i + "}");
        // Two are being answered and 64 wait: the others are turned away at once.
        for (int i = 0; i < 14; i++) assertEquals("busy", g.hear().getString("error"));
        held.countDown();
        for (int i = 0; i < 66; i++) assertTrue(g.hear().getBoolean("ok"));
    }

    @Test
    public void whoStopsReadingIsLetGo() throws Exception {
        Guest asleep = new Guest(), awake = new Guest();
        for (int i = 0; i < 40; i++) asleep.say("{\"t\":\"big\",\"id\":" + i + "}");
        assertTrue("ended", asleep.ended());
        awake.say("{\"t\":\"echo\",\"id\":1,\"say\":\"and me\"}");
        assertEquals("and me", awake.hear().getString("said"));
    }

    @Test
    public void whatComesAfterAnAnswerComesAfterIt() throws Exception {
        Guest g = new Guest();
        g.say("{\"t\":\"echo\",\"id\":1,\"say\":1,\"then\":1}");
        assertTrue(g.hear().has("said"));
        assertEquals(0, g.hear().length());
    }
}
