package com.ccrstech.openandroiddex.launcher;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import org.json.JSONObject;
import org.junit.After;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.Implementation;
import org.robolectric.annotation.Implements;
import org.robolectric.util.ReflectionHelpers;

import java.io.ByteArrayOutputStream;
import java.io.EOFException;
import java.io.IOException;
import java.io.InputStream;
import java.net.SocketException;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/**
 * What a computer's window is told while there is no desktop of Linux to see: that it is
 * stopped, or that it starts. A window that was open all the time comes back by itself
 * after a restart of the phone, and asks for no start, since a person may have closed
 * Linux meanwhile. The phone may be about to start it itself.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34, shadows = {LinuxStreamWaitTest.Screen.class, LinuxStreamWaitTest.Encoder.class},
        instrumentedPackages = {"com.ccrstech.openandroiddex.launcher"})
public class LinuxStreamWaitTest {

    /** The screen of a desktop that goes in the moment its picture begins. */
    @Implements(value = LinuxStreamRfb.class, isInAndroidSdk = false)
    public static class Screen {
        static IOException end;

        @Implementation
        protected static LinuxStreamRfb connect(int port, String password, int timeoutMs) {
            return ReflectionHelpers.newInstance(LinuxStreamRfb.class);
        }

        @Implementation
        protected String swizzle() {
            return "";
        }

        @Implementation
        protected void readMessage(LinuxStreamRfb.Handler h) throws IOException {
            throw end;
        }

        @Implementation
        protected void close() {
        }
    }

    /** No picture is made here. */
    @Implements(value = LinuxStreamEncoder.class, isInAndroidSdk = false)
    public static class Encoder {
        @Implementation
        protected static LinuxStreamEncoder create(int w, int h, int bitrate, int fps, double scale, int keyEveryS,
                                                   String swizzle, LinuxStreamEncoder.Output out) {
            return ReflectionHelpers.newInstance(LinuxStreamEncoder.class);
        }

        @Implementation
        protected void release() {
        }
    }

    /** The service: what it says of the desktop, one word for each question, and of its own start. */
    private static final class Service implements LinuxStream.Host {
        private final String[] desktop;
        /** For so many questions this phone is about to start it. */
        private int itself;
        private int asked;
        int starts;
        /** The window sees it as well, and then it goes: for good, or for another one. */
        boolean seen;
        boolean anew;

        Service(int itself, String... desktop) {
            this.itself = itself;
            this.desktop = desktop;
        }

        @Override
        public String desktopState() {
            return desktop[Math.min(asked++, desktop.length - 1)];
        }

        @Override
        public boolean startsItself() {
            return itself-- > 0;
        }

        @Override
        public void startDesktop(int w, int h) {
            starts++;
        }

        @Override
        public boolean startsAnew() {
            return anew;
        }

        /** Asked once the desktop is up. */
        @Override
        public String vncPassword() {
            if (!seen) throw new IllegalStateException("up, which is all that this wanted to know");
            return "";
        }

        @Override
        public String stoppedWhy(long waitMs) {
            return null;
        }

        @Override
        public void streaming(boolean on) {
        }

        @Override
        public String phoneId() {
            return "";
        }

        @Override
        public String phoneName() {
            return "";
        }
    }

    @After
    public void quiet() {
        ReflectionHelpers.setStaticField(LinuxStream.class, "instance", null);
    }

    /** The words that a window hears, from its first question until it is let go, or until there is a desktop. */
    private static List<String> hears(Service service, boolean start) throws Exception {
        LinuxStream stream = ReflectionHelpers.newInstance(LinuxStream.class);
        ReflectionHelpers.setField(stream, "host", service);
        ReflectionHelpers.setStaticField(LinuxStream.class, "instance", stream);
        ByteArrayOutputStream wire = new ByteArrayOutputStream();
        CountDownLatch closed = new CountDownLatch(1), over = new CountDownLatch(1);
        // It says nothing more, and stays until this side closes.
        InputStream quiet = new InputStream() {
            @Override
            public int read() throws IOException {
                try {
                    closed.await();
                } catch (InterruptedException e) {
                    throw new IOException(e);
                }
                return -1;
            }
        };
        LinuxStreamSocket window = new LinuxStreamSocket(quiet, wire, closed::countDown);
        assertTrue(LinuxStream.serve(window, new JSONObject().put("t", "hello").put("start", start), () -> { },
                "a test", null, over::countDown));
        assertTrue("it hangs", over.await(60, TimeUnit.SECONDS));
        List<String> words = new ArrayList<>();
        // As this side sends them, unmasked: what kind, how long (a longer one in two more bytes), and the message.
        for (ByteBuffer b = ByteBuffer.wrap(wire.toByteArray()); b.hasRemaining(); ) {
            int kind = b.get() & 0x0f, length = b.get();
            byte[] message = new byte[length == 126 ? b.getShort() : length];
            b.get(message);
            if (kind != LinuxStreamSocket.OP_TEXT) continue;
            JSONObject said = new JSONObject(new String(message, StandardCharsets.UTF_8));
            // The other one is about the picture: its size, and what makes it.
            if ("state".equals(said.getString("t"))) words.add(said.getString("state"));
        }
        return words;
    }

    @Test
    public void aWindowThatComesBack_waitsForTheStartThatThisPhoneMakesItself() throws Exception {
        Service phone = new Service(2, "stopped", "stopped", "running");
        assertEquals(Arrays.asList("starting", "running"), hears(phone, false));
        assertEquals("the question has started nothing", 0, phone.starts);
    }

    @Test
    public void whereNobodyStartsIt_itIsStopped() throws Exception {
        Service phone = new Service(0, "stopped");
        assertEquals(Arrays.asList("stopped"), hears(phone, false));
        assertEquals("a person may have closed it", 0, phone.starts);
    }

    @Test
    public void aStartThatNeverComes_isNotWaitedForAnyLonger() throws Exception {
        assertEquals(Arrays.asList("starting", "stopped"), hears(new Service(2, "stopped"), false));
    }

    @Test
    public void whenTheDesktopGoes_theWindowHearsThatItIsStopped() throws Exception {
        Service phone = new Service(0, "running");
        phone.seen = true;
        Screen.end = new EOFException("gone");
        assertEquals(Arrays.asList("running", "stopped"), hears(phone, false));
    }

    /** "Add a desktop" has come to its end. Without a word the window comes back by itself, and hears "starting" then. */
    @Test
    public void whenItGoesForAnotherOne_theWindowHearsNothingOfThat() throws Exception {
        for (IOException end : new IOException[]{new EOFException("gone"), new SocketException("Connection reset")}) {
            Service phone = new Service(0, "running");
            phone.seen = phone.anew = true;
            Screen.end = end;
            assertEquals(end.toString(), Arrays.asList("running"), hears(phone, false));
        }
    }

    /** A person has asked for it, and Android may have refused the phone its own start. */
    @Test
    public void aWindowThatAsksForAStart_getsItAtOnce() throws Exception {
        Service phone = new Service(2, "stopped", "running");
        assertEquals(Arrays.asList("starting", "running"), hears(phone, true));
        assertEquals(1, phone.starts);
    }
}
