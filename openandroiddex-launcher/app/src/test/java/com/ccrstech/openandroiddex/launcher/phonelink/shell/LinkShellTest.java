package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.app.Activity;
import android.app.Application;
import android.app.PendingIntent;
import android.content.pm.PackageInfo;
import android.net.Uri;
import android.os.DeadObjectException;
import android.os.IBinder;
import android.os.RemoteException;
import android.telephony.SmsManager;

import org.json.JSONArray;
import org.json.JSONObject;
import org.junit.After;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowSubscriptionManager;

import java.io.File;
import java.lang.reflect.Field;
import java.lang.reflect.Proxy;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CopyOnWriteArrayList;

/** The whole of it, asked over its wire: the pretended store and SIM below, a Linux program above. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 35)
public class LinkShellTest {

    private static final String ANNA = "+31600000001", BO = "+31600000002";

    @Rule
    public final TemporaryFolder folder = new TemporaryFolder();

    private final PretendStore phone = new PretendStore();
    private final long now = System.currentTimeMillis();
    private long anna, bo;

    @Before
    public void start() throws Exception {
        phone.settings.put("time_12_24", "24");
        phone.person(1, "Anna Vermeer", ANNA, 2, true);
        anna = phone.thread(ANNA);
        bo = phone.thread(BO);
        phone.read(anna, "one", now - 5000);
        phone.went(anna, "two", now - 4000);
        phone.came(bo, "three", now - 3000);
        stand(phone, new File(folder.getRoot(), "texts-sent"));
    }

    @After
    public void stop() throws Exception {
        LinkShell.verb("test", "unlink");
        phone.close();
    }

    /** The one there is in this process, with a pretended store and one pretended SIM. */
    static void stand(PretendStore phone, File journal) throws Exception {
        Application ctx = RuntimeEnvironment.getApplication();
        PackageInfo shell = new PackageInfo();
        shell.packageName = "com.android.shell";
        shell.requestedPermissions = new String[]{"android.permission.READ_SMS", "android.permission.SEND_SMS", "android.permission.READ_CONTACTS"};
        shell.requestedPermissionsFlags = new int[]{PackageInfo.REQUESTED_PERMISSION_GRANTED, PackageInfo.REQUESTED_PERMISSION_GRANTED, PackageInfo.REQUESTED_PERMISSION_GRANTED};
        shadowOf(ctx.getPackageManager()).installPackage(shell);
        LinkShell s = new LinkShell(phone, ctx, journal);
        Field sims = LinkShell.class.getDeclaredField("sims"), one = LinkShell.class.getDeclaredField("instance");
        sims.setAccessible(true);
        SenderTest.oneSim((Sims) sims.get(s));
        ShadowSubscriptionManager.setDefaultSmsSubscriptionId(1);
        one.setAccessible(true);
        one.set(null, s);
    }

    private static JSONObject ok(JSONObject answer) throws Exception {
        assertTrue(answer.toString(), answer.getBoolean("ok"));
        return answer;
    }

    @Test
    public void aTextComesIn() throws Exception {
        try (Guest g = new Guest()) {
            JSONObject h = ok(g.ask("hello", "v", 1));
            assertEquals(1, h.getInt("unread"));
            assertEquals(1, h.getInt("defaultSub"));
            assertEquals("KPN", h.getJSONArray("sims").getJSONObject(0).getString("name"));
            assertTrue(h.getBoolean("clock24"));
            assertTrue(h.has("smsApp"));
            for (String can : new String[]{"read", "send", "mark", "delete", "people", "mms"}) assertTrue(can, h.getJSONObject("can").getBoolean(can));

            JSONArray t = ok(g.ask("threads")).getJSONArray("threads");
            assertEquals(2, t.length());
            assertEquals("three", t.getJSONObject(0).getString("text"));
            assertEquals("Anna Vermeer", t.getJSONObject(1).getJSONArray("people").getJSONObject(0).getString("name"));
            JSONArray m = ok(g.ask("messages", "thread", anna)).getJSONArray("messages");
            assertEquals("two", m.getJSONObject(1).getString("text"));

            phone.came(anna, "four", now);
            JSONObject n = g.event("new");
            assertEquals("four", n.getJSONObject("message").getString("text"));
            assertEquals(1, n.getJSONObject("thread").getInt("unread"));
            assertTrue("said once", g.silent("new"));

            ok(g.ask("read", "thread", anna));
            assertEquals(anna, g.event("changed").getLong("thread"));
            assertEquals(0, ok(g.ask("threads", "thread", anna)).getJSONArray("threads").getJSONObject(0).getInt("unread"));

            JSONObject three = t.getJSONObject(0);
            ok(g.ask("delete", "thread", bo, "upto", new JSONObject().put("s", number(three.getString("last"))).put("m", 0).put("t", three.getLong("when"))));
            assertEquals(bo, g.event("changed").getLong("thread"));
            assertEquals("how somebody notices that it is gone", 0, ok(g.ask("threads", "thread", bo)).getJSONArray("threads").length());
        }
    }

    private static long number(String id) {
        return Long.parseLong(id.substring(1));
    }

    /** All of it before the answer: with that the guest believes itself up to date, and goes on from its {@code last} the next time. */
    @Test
    public void whatCameWhileNobodyListened() throws Exception {
        JSONObject last;
        try (Guest g = new Guest()) {
            last = ok(g.ask("hello")).getJSONObject("last");
            assertEquals(List.of(), g.events);
        }
        phone.came(bo, "missed", now);
        phone.came(bo, "and this", now + 1);
        try (Guest g = new Guest()) {
            JSONObject h = ok(g.ask("hello", "since", last));
            assertEquals("before the answer", List.of("missed", "and this"), words(g.events));
            g.events.clear();
            assertEquals(3, h.getInt("unread"));
            assertTrue("and once", g.silent("new"));
            last = h.getJSONObject("last");
        }
        try (Guest g = new Guest()) {
            ok(g.ask("hello", "since", last));
            assertEquals(List.of(), words(g.events));
        }
    }

    private static List<String> words(List<JSONObject> events) throws Exception {
        List<String> l = new ArrayList<>();
        for (JSONObject o : events) if (o.getString("t").equals("new")) l.add(o.getJSONObject("message").getString("text"));
        return l;
    }

    /** The phone's store goes in the very moment Linux says hello: no half of a yes, and with the next hello it is all there. */
    @Test
    public void noAnswerWithoutWhatWasMissed() throws Exception {
        JSONObject last;
        try (Guest g = new Guest()) {
            last = ok(g.ask("hello")).getJSONObject("last");
        }
        phone.came(bo, "missed", now);
        try (Guest g = new Guest()) {
            phone.fails = q -> q.contains("type=1 AND (");
            JSONObject h = g.ask("hello", "since", last);
            assertEquals(h.toString(), "internal", h.optString("error"));
            assertFalse(h.has("last"));
            phone.fails = null;
            ok(g.ask("hello", "since", last));
            assertEquals(List.of("missed"), words(g.events));
        }
    }

    /** Half written in the moment Linux connects: said when it is whole, and no notice comes for that but the one of the rest. */
    @Test
    public void halfAPictureAtTheGreeting() throws Exception {
        JSONObject last;
        try (Guest g = new Guest()) {
            last = ok(g.ask("hello")).getJSONObject("last");
        }
        long id = phone.picture(anna, ANNA, now);
        try (Guest g = new Guest()) {
            ok(g.ask("hello", "since", last));
            assertEquals(List.of(), words(g.events));
            phone.parts(id, "text/plain", "look at this");
            assertEquals("look at this", g.event("new").getJSONObject("message").getString("text"));
            assertTrue(g.silent("new"));
        }
    }

    /** A stranger decides what is in a message. Whatever it is, the connection stays, and so does the helper. */
    @Test
    public void aMessageMadeToBreakThings() throws Exception {
        List<Throwable> uncaught = new CopyOnWriteArrayList<>();
        Thread.UncaughtExceptionHandler was = Thread.getDefaultUncaughtExceptionHandler();
        Thread.setDefaultUncaughtExceptionHandler((t, e) -> uncaught.add(e));
        try (Guest g = new Guest()) {
            ok(g.ask("hello"));
            String bad = "\u0001".repeat(700_000);
            long id = phone.picture(bo, bad, now, "text/plain", bad, "image/" + bad, bad);
            JSONObject n = g.event("new");
            assertEquals("m" + id, n.getJSONObject("message").getString("id"));
            JSONArray m = ok(g.ask("messages", "thread", bo)).getJSONArray("messages");
            assertEquals(2, m.length());
            phone.picture(anna, ANNA, now + 5000, "text/plain", PretendStore.TOO_LONG);
            assertEquals("[…]", g.event("new").getJSONObject("message").getString("text"));
            assertEquals(3, ok(g.ask("messages", "thread", anna)).getJSONArray("messages").length());
            phone.came(anna, "still here", now + 6000);
            assertEquals("still here", g.event("new").getJSONObject("message").getString("text"));
        } finally {
            Thread.setDefaultUncaughtExceptionHandler(was);
        }
        assertEquals("nobody caught it, and on a phone the helper is gone", List.of(), uncaught);
    }

    /** Android ends the process with the texts when it likes to, and starts it again a moment later. */
    @Test
    public void theTextsProcessGoesAndComesBack() throws Exception {
        try (Guest g = new Guest()) {
            ok(g.ask("hello"));
            phone.dies();
            phone.came(anna, "meanwhile", now);
            assertEquals("meanwhile", g.event("new").getJSONObject("message").getString("text"));
            phone.came(anna, "after", now + 1);
            assertEquals("after", g.event("new").getJSONObject("message").getString("text"));
            assertTrue(g.silent("new"));

            phone.goesAfter = 1;
            assertEquals("asked once more, without a word", 2, ok(g.ask("threads")).getJSONArray("threads").length());
        }
    }

    /** Their owner cleared the phone's texts, or put a backup back: the same id is another conversation then. */
    @Test
    public void idsOfAnotherStoreAreOtherPeople() throws Exception {
        try (Guest g = new Guest()) {
            assertEquals(ANNA, person(ok(g.ask("threads", "thread", anna))));
            for (String table : new String[]{"sms", "pdu", "part", "addr", "threads", "canonical_addresses", "sqlite_sequence"}) phone.db.delete(table, null, null);
            phone.dies();
            long same = phone.thread("+31600000077");
            assertEquals(anna, same);
            phone.came(same, "I am not Anna", now + 5);
            assertEquals("+31600000077", person(ok(g.ask("threads", "thread", same))));
        }
    }

    /** The same, and no process went: Android found its store damaged and made a new one. */
    @Test
    public void aStoreMadeAnewUnderIt() throws Exception {
        try (Guest g = new Guest()) {
            ok(g.ask("hello"));
            assertEquals(ANNA, person(ok(g.ask("threads", "thread", anna))));
            for (String table : new String[]{"sms", "threads", "canonical_addresses", "sqlite_sequence"}) phone.db.delete(table, null, null);
            assertEquals(anna, phone.thread("+31600000077"));
            phone.came(anna, "I am not Anna", now + 5);
            JSONObject t = g.event("new").getJSONObject("thread");
            assertEquals("+31600000077", t.getJSONArray("people").getJSONObject(0).getString("number"));
            assertEquals("an answer goes to whoever wrote", "+31600000077", person(ok(g.ask("threads", "thread", anna))));
        }
    }

    private static String person(JSONObject threads) throws Exception {
        return threads.getJSONArray("threads").getJSONObject(0).getJSONArray("people").getJSONObject(0).getString("number");
    }

    @Test
    public void aTextGoesOut() throws Exception {
        try (Guest g = new Guest()) {
            ok(g.ask("hello"));
            JSONObject a = ok(g.ask("send", "cid", "0f8fad5b-d9cb-469f", "to", BO, "text", "hello", "sub", 1, "at", now));
            assertEquals("sending", a.getString("state"));
            assertEquals(bo, a.getLong("thread"));
            PendingIntent p = shadowOf(SmsManager.getSmsManagerForSubscriptionId(1)).getLastSentTextMessageParams().getSentIntent();
            long row = phone.went(bo, "hello", System.currentTimeMillis());
            assertEquals(bo, g.event("changed").getLong("thread"));
            SenderTest.androidSays(p, Activity.RESULT_OK, SenderTest.row(row));
            JSONObject s = g.event("state");
            assertEquals("sent", s.getString("state"));
            assertEquals("s" + row, s.getString("id"));
            JSONArray m = ok(g.ask("messages", "thread", bo)).getJSONArray("messages");
            assertEquals("0f8fad5b-d9cb-469f", m.getJSONObject(m.length() - 1).getString("cid"));
            assertEquals("badnumber", g.ask("send", "cid", "0f8fad5b-d9cb-4700", "to", "SHOP", "text", "x").getString("error"));
        }
    }

    /** Android gives the id of the newest text, once deleted, to the next that comes. */
    @Test
    public void onlyWhatWasMeantIsDeleted() throws Exception {
        try (Guest g = new Guest()) {
            ok(g.ask("hello"));
            long old = phone.came(anna, "old", now);
            phone.delete(Uri.parse("content://sms/" + old), null, null);
            long next = phone.came(anna, "nobody has seen this", now + 60_000);
            assertEquals(old, next);
            ok(g.ask("delete", "messages", new JSONArray().put("s" + old), "when", new JSONArray().put(now)));
            assertEquals("nobody has seen this", ok(g.ask("threads", "thread", anna)).getJSONArray("threads").getJSONObject(0).getString("text"));
            ok(g.ask("delete", "messages", new JSONArray().put("s" + next), "when", new JSONArray().put(now + 60_000)));
            assertEquals("two", ok(g.ask("threads", "thread", anna)).getJSONArray("threads").getJSONObject(0).getString("text"));

            phone.picture(anna, ANNA, now + 70_000, "text/plain", "a picture");
            ok(g.ask("delete", "messages", new JSONArray().put("m1"), "when", new JSONArray().put(now)));
            assertEquals("a picture", ok(g.ask("threads", "thread", anna)).getJSONArray("threads").getJSONObject(0).getString("text"));
            ok(g.ask("delete", "messages", new JSONArray().put("m1"), "when", new JSONArray().put((now + 70_000) / 1000 * 1000)));
            assertEquals("two", ok(g.ask("threads", "thread", anna)).getJSONArray("threads").getJSONObject(0).getString("text"));
        }
    }

    /** One of the guest's that failed: Android shows it to nobody here, and the guest knows no time of it. */
    @Test
    public void aFailedOneIsDeletedByWhoSentIt() throws Exception {
        String cid = "0f8fad5b-d9cb-469f";
        try (Guest g = new Guest()) {
            ok(g.ask("hello"));
            ok(g.ask("send", "cid", cid, "to", BO, "text", "hello", "sub", 1, "at", now));
            long row = phone.failed(bo, "hello", System.currentTimeMillis());
            SenderTest.androidSays(shadowOf(SmsManager.getSmsManagerForSubscriptionId(1)).getLastSentTextMessageParams().getSentIntent(), 1, SenderTest.row(row));
            assertEquals("s" + row, g.event("state").getString("id"));
            JSONArray id = new JSONArray().put("s" + row), noTime = new JSONArray().put(0);
            ok(g.ask("delete", "messages", id, "when", noTime, "cid", new JSONArray().put("another-cid-of-somebody")));
            assertEquals("not without its own cid", 4, phone.count("sms"));
            JSONArray fate = ok(g.ask("fate", "cid", new JSONArray().put(cid).put("another-cid-of-somebody"))).getJSONArray("fate");
            assertEquals("of the one there is", 1, fate.length());
            assertEquals("failed", fate.getJSONObject(0).getString("state"));
            assertTrue(fate.getJSONObject(0).getBoolean("onPhone"));
            ok(g.ask("delete", "messages", new JSONArray().put(JSONObject.NULL), "cid", new JSONArray().put(cid)));
            assertEquals(3, phone.count("sms"));
            assertFalse(ok(g.ask("fate", "cid", new JSONArray().put(cid))).getJSONArray("fate").getJSONObject(0).getBoolean("onPhone"));
        }
    }

    /** What the window did not show nobody meant: a question that leaves it open deletes nothing at all. */
    @Test
    public void notWithoutSayingWhich() throws Exception {
        try (Guest g = new Guest()) {
            ok(g.ask("hello"));
            long unseen = phone.came(anna, "came while the window was open", now), had = phone.count("sms");
            JSONArray both = new JSONArray().put("s1").put("s" + unseen);
            assertEquals("internal", g.ask("delete", "messages", both).getString("error"));
            assertEquals("internal", g.ask("delete", "messages", both, "when", new JSONArray().put(now - 5000)).getString("error"));
            assertEquals("internal", g.ask("delete", "messages", both, "when", new JSONArray().put(now - 5000).put(0)).getString("error"));
            assertEquals("internal", g.ask("delete", "thread", anna).getString("error"));
            assertEquals("internal", g.ask("delete", "thread", anna, "upto", new JSONObject()).getString("error"));
            assertFalse(g.ask("delete").getBoolean("ok"));
            assertEquals(had, phone.count("sms"));
            // One, two; not the third.
            ok(g.ask("delete", "thread", anna, "upto", new JSONObject().put("s", 2).put("m", 0).put("t", now - 4000)));
            JSONObject left = ok(g.ask("threads", "thread", anna)).getJSONArray("threads").getJSONObject(0);
            assertEquals("came while the window was open", left.getString("text"));
            assertEquals(1, ok(g.ask("messages", "thread", anna)).getJSONArray("messages").length());
        }
    }

    /** A conversation that is deleted and comes back a moment later wants a word about it. */
    @Test
    public void lockedOnesStay() throws Exception {
        try (Guest g = new Guest()) {
            ok(g.ask("hello"));
            JSONObject all = new JSONObject().put("s", 9).put("m", 9).put("t", now);
            phone.db.execSQL("UPDATE sms SET locked=1 WHERE _id=2");
            phone.picture(anna, ANNA, now - 60_000, "text/plain", "a picture");
            phone.db.execSQL("UPDATE pdu SET locked=1");
            assertEquals(2, ok(g.ask("delete", "thread", anna, "upto", all)).getInt("left"));
            assertEquals(2, ok(g.ask("messages", "thread", anna)).getJSONArray("messages").length());
            phone.db.execSQL("UPDATE sms SET locked=0");
            phone.db.execSQL("UPDATE pdu SET locked=0");
            assertEquals(0, ok(g.ask("delete", "thread", anna, "upto", all)).getInt("left"));
            assertEquals(0, ok(g.ask("threads", "thread", anna)).getJSONArray("threads").length());
        }
    }

    /** Android's own process crashed: the handles of this one are dead from then on, and it goes; at once, when they are dead already. */
    @Test
    public void itGoesWithAndroid() {
        List<IBinder.DeathRecipient> told = new ArrayList<>();
        int[] ends = new int[1];
        LinkShell.endWith(handle(what -> told.add((IBinder.DeathRecipient) what[0])), () -> ends[0]++);
        assertEquals(0, ends[0]);
        told.get(0).binderDied();
        assertEquals(1, ends[0]);
        LinkShell.endWith(handle(what -> {
            throw new DeadObjectException();
        }), () -> ends[0]++);
        assertEquals(2, ends[0]);
    }

    private interface Linked {
        void to(Object[] what) throws RemoteException;
    }

    /** A handle on a process that a test can end. */
    private static IBinder handle(Linked linked) {
        return (IBinder) Proxy.newProxyInstance(IBinder.class.getClassLoader(), new Class<?>[]{IBinder.class}, (of, method, args) -> {
            assertEquals("linkToDeath", method.getName());
            linked.to(args);
            return null;
        });
    }

    @Test
    public void questionsThatMakeNoSense() throws Exception {
        try (Guest g = new Guest()) {
            assertEquals("unsupported", g.ask("dance").getString("error"));
            assertEquals("gone", g.ask("part", "part", "p99").getString("error"));
            assertEquals("gone", g.ask("photo", "photo", "nobody").getString("error"));
            assertFalse(g.ask("messages").getBoolean("ok"));
            assertFalse(g.ask("messages", "thread", anna, "before", "rubbish").getBoolean("ok"));
            assertEquals(0, ok(g.ask("messages", "thread", 12345)).getJSONArray("messages").length());
            ok(g.ask("ping"));
            assertTrue("nobody said hello", g.silent("new"));
        }
    }

    /** Whoever asked went in the moment it was told "ok": its place is not lost for good. */
    @Test
    @SuppressWarnings("unchecked")
    public void aPlaceNobodyCameFor() throws Exception {
        for (int i = 0; i < 4; i++) assertEquals("link ok", LinkShell.verb("test", "link 1"));
        assertEquals("link no too many connections", LinkShell.verb("test", "link 1"));
        Field one = LinkShell.class.getDeclaredField("instance"), places = LinkShell.class.getDeclaredField("promised");
        one.setAccessible(true);
        places.setAccessible(true);
        ArrayDeque<Long> promised = (ArrayDeque<Long>) places.get(one.get(null));
        long aMinuteAgo = promised.peek() - 60_000;
        promised.clear();
        for (int i = 0; i < 4; i++) promised.add(aMinuteAgo);
        try (Guest g = new Guest()) {
            ok(g.ask("hello"));
            phone.came(anna, "still told", now);
            assertEquals("still told", g.event("new").getJSONObject("message").getString("text"));
        }
    }

    @Test
    public void theHelpersLines() throws Exception {
        try (Guest a = new Guest(); Guest b = new Guest(); Guest c = new Guest(); Guest d = new Guest()) {
            assertEquals("link no too many connections", LinkShell.verb("test", "link 1"));
            ok(a.ask("hello"));
            ok(b.ask("hello"));
            phone.came(anna, "for all", now);
            a.event("new");
            b.event("new");
            assertEquals("unlink ok", LinkShell.verb("test", "unlink"));
            assertTrue(a.ended());
            assertTrue(d.ended());
        }
        assertEquals("pair no a name and a password", LinkShell.verb("test", "pair one"));
        assertEquals("error unknown other", LinkShell.verb("test", "other"));
        assertEquals("what stands behind a word may be a password", "error unknown pears", LinkShell.verb("test", "pears one 0123456789"));
    }
}
