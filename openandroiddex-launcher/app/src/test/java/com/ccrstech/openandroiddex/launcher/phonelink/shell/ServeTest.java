package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assume.assumeTrue;
import static org.robolectric.Shadows.shadowOf;

import android.app.Activity;
import android.app.PendingIntent;
import android.content.ContentValues;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.net.Uri;
import android.os.Looper;
import android.telephony.SmsManager;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;
import org.robolectric.annotation.Implementation;
import org.robolectric.annotation.Implements;
import org.robolectric.shadows.ShadowSmsManager;

import java.io.BufferedReader;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.TimeUnit;

/**
 * No test of its own but the phone's side for somebody else's: these classes as
 * they are, over a pretended phone with invented texts, where no phone is.
 *
 * <pre>
 *   OADX_SERVE=7391 ./gradlew :app:testDebugUnitTest --tests '*ServeTest*'
 *
 *   port 7391   what the phone's helper answers: "link 1", then the wire
 *   port 7392   what happens on the phone, one line each, answered with "ok":
 *     came NUMBER WORDS    a text comes in          went NUMBER WORDS   written on the phone itself
 *     picture NUMBER       a picture message        person NUMBER NAME  into the address book
 *     read NUMBER          read on the phone        gone NUMBER         the conversation deleted there
 *     texts NUMBER N       so many old ones more    fail CODE           the next text ends so (SmsManager.RESULT_ERROR_…)
 *     locked NUMBER        the newest text there is locked, and stays when its conversation is deleted
 *     dies                 the process with the texts goes and comes back
 *     again                the helper goes: its connections end, a new one takes its place
 *     count CONDITION      how many texts there are an app like this one sees, answered with their number
 *     quit
 * </pre>
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 35, shadows = ServeTest.Network.class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public class ServeTest {

    private static final String ANNA = "+31600000001", BO = "+31600000002";
    private static volatile PretendStore phone;
    private static volatile int fails;

    private File journal;
    private volatile boolean quit;

    /** A network that takes every text and says so a moment later. */
    @Implements(SmsManager.class)
    public static class Network extends ShadowSmsManager {
        @Implementation
        @Override
        protected void sendTextMessage(String to, String from, String text, PendingIntent sent, PendingIntent arrived) {
            goes(to, text, Collections.singletonList(sent), Collections.singletonList(arrived));
        }

        @Implementation
        @Override
        protected void sendMultipartTextMessage(String to, String from, ArrayList<String> parts, ArrayList<PendingIntent> sent, ArrayList<PendingIntent> arrived) {
            goes(to, String.join("", parts), sent, arrived == null ? Collections.emptyList() : arrived);
        }

        private static void goes(String to, String text, List<PendingIntent> sent, List<PendingIntent> arrived) {
            int result = fails == 0 ? Activity.RESULT_OK : fails;
            fails = 0;
            thread(() -> {
                Thread.sleep(400);
                long t = phone.threadOf(to), now = System.currentTimeMillis();
                long row = result == Activity.RESULT_OK ? phone.went(t, text, now) : phone.failed(t, text, now);
                for (int i = 0; i < sent.size(); i++) SenderTest.androidSays(sent.get(i), result, i == sent.size() - 1 ? SenderTest.row(row) : null);
                Thread.sleep(600);
                for (PendingIntent p : arrived) if (p != null && result == Activity.RESULT_OK) SenderTest.androidSays(p, Activity.RESULT_OK, null);
            });
        }
    }

    private interface Doing {
        void run() throws Exception;
    }

    private static void thread(Doing what) {
        Thread t = new Thread(() -> {
            try {
                what.run();
            } catch (Exception e) {
                System.err.println("serve: " + e);
            }
        });
        t.setDaemon(true);
        t.start();
    }

    @Test
    public void serve() throws Exception {
        String port = System.getenv("OADX_SERVE");
        assumeTrue("nobody asked for it", port != null);
        journal = File.createTempFile("texts", null);
        journal.deleteOnExit();
        phone = new PretendStore();
        fill();
        LinkShellTest.stand(phone, journal);
        InetAddress here = InetAddress.getLoopbackAddress();
        try (ServerSocket wire = new ServerSocket(Integer.parseInt(port), 9, here); ServerSocket told = new ServerSocket(Integer.parseInt(port) + 1, 9, here)) {
            thread(() -> {
                while (true) helper(wire.accept());
            });
            thread(() -> {
                while (true) tell(told.accept());
            });
            System.err.println("serve: ready on " + port);
            for (long turned = System.nanoTime(); !quit; ) {
                Thread.sleep(5);
                long t = System.nanoTime();
                shadowOf(Looper.getMainLooper()).idleFor(t - turned, TimeUnit.NANOSECONDS);
                turned = t;
            }
        }
    }

    /** One connection, as PhoneHelper has them. */
    private static void helper(Socket s) {
        thread(() -> {
            try (Socket c = s) {
                InputStream in = c.getInputStream();
                OutputStream out = c.getOutputStream();
                StringBuilder line = new StringBuilder();
                for (int b; (b = in.read()) != '\n'; line.append((char) b)) if (b < 0) return;
                String said = LinkShell.verb("test", line.toString());
                out.write((said + "\n").getBytes(StandardCharsets.UTF_8));
                if (said.equals("link ok")) LinkShell.serve(in, out);
            }
        });
    }

    private void tell(Socket s) {
        thread(() -> {
            try (Socket c = s; BufferedReader in = new BufferedReader(new InputStreamReader(c.getInputStream(), StandardCharsets.UTF_8))) {
                for (String line; (line = in.readLine()) != null; ) {
                    String said;
                    try {
                        if (line.startsWith("count ")) {
                            said = String.valueOf(phone.count("sms_restricted WHERE " + line.substring(6)));
                        } else {
                            happens(line.split(" ", 3));
                            said = "ok";
                        }
                    } catch (Exception | AssertionError e) {
                        said = "no " + e;
                    }
                    c.getOutputStream().write((said + "\n").getBytes(StandardCharsets.UTF_8));
                }
            }
        });
    }

    private void happens(String[] w) throws Exception {
        long now = System.currentTimeMillis(), t = w.length > 1 && w[1].startsWith("+") ? phone.threadOf(w[1]) : 0;
        switch (w[0]) {
            case "came": phone.came(t, w[2], now); break;
            case "went": phone.went(t, w[2], now); break;
            case "picture": picture(t, w[1], now); break;
            case "person": phone.person(now, w[2], w[1], 2, false); break;
            case "read": for (Uri u : new Uri[]{Store.SMS, Store.MMS}) phone.update(u, read(), "thread_id=" + t, null); break;
            case "locked": phone.db.execSQL("UPDATE sms SET locked=1 WHERE _id=(SELECT MAX(_id) FROM sms WHERE thread_id=" + t + ")"); break;
            case "gone": for (Uri u : new Uri[]{Store.SMS, Store.MMS}) phone.delete(u, "thread_id=" + t, null); break;
            case "texts": for (int i = Integer.parseInt(w[2]); i > 0; i--) phone.read(t, "older text " + i, now - i * 60_000L); break;
            case "fail": fails = Integer.parseInt(w[1]); break;
            case "dies": phone.dies(); break;
            case "again": again(); break;
            case "quit": quit = true; break;
            default: throw new IOException("not one of its words");
        }
    }

    private static ContentValues read() {
        ContentValues v = new ContentValues();
        v.put("read", 1);
        return v;
    }

    /** What the one before it leaves is its file. */
    private void again() throws Exception {
        byte[] left = Files.readAllBytes(journal.toPath());
        LinkShell.verb("test", "unlink");
        Files.write(journal.toPath(), left);
        LinkShellTest.stand(phone, journal);
    }

    private static void picture(long thread, String from, long when) throws Exception {
        long[] id = new long[1];
        phone.picture(thread, from, when, "image/png", "square.png", "text/plain", "Look at this");
        phone.rows(Uri.parse("content://mms/part"), new String[]{"_id"}, "ct=?", new String[]{"image/png"}, "_id DESC LIMIT 1", r -> id[0] = r.number("_id", 0));
        phone.files.put("mms/part/" + id[0], PicturesTest.picture(1200, 900, Color.rgb(40, 120, 90), Bitmap.CompressFormat.PNG));
    }

    private static void fill() throws Exception {
        long now = System.currentTimeMillis(), hour = 3_600_000;
        phone.settings.put("time_12_24", "24");
        phone.person(1, "Anna Vermeer", ANNA, 2, true);
        phone.person(2, "Bo Çelik", BO, 1, false);
        phone.person(3, "محمد الأمين", "+31600000003", 2, false);
        long anna = phone.thread(ANNA), bo = phone.thread(BO), arabic = phone.thread("+31600000003"), shop = phone.thread("DHL");
        long group = phone.thread(ANNA, BO);
        for (int i = 60; i > 0; i--) {
            if (i % 3 == 0) phone.went(anna, "from me, " + i, now - i * hour);
            else phone.read(anna, "from Anna, " + i, now - i * hour);
        }
        phone.read(bo, "Zie je straks \uD83D\uDC4B\uD83C\uDFFD", now - 5 * hour);
        phone.came(arabic, "صباح الخير", now - 4 * hour);
        phone.came(shop, "Your parcel comes today. Code 123456", now - 3 * hour);
        phone.picture(group, BO, now - 2 * hour, "text/plain", "in the group");
        picture(anna, ANNA, now - hour);
    }
}
