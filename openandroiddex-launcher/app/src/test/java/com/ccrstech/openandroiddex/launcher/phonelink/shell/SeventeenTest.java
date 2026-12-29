package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.app.Activity;
import android.app.PendingIntent;
import android.database.Cursor;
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
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowSmsManager;

import java.io.File;

/**
 * Texts from Linux on Android 17: the phone's own process writes them down,
 * and the shell can neither read them back nor begin a conversation. This is
 * after Android's sources ({@link PretendStore#seventeen}).
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 35)
public class SeventeenTest {

    private static final String ANN = "+31600000001", BO = "+31600000002", CID = "0f8fad5b-d9cb-469f-a165-70867728950e";

    @Rule
    public final TemporaryFolder folder = new TemporaryFolder();

    private final PretendStore phone = new PretendStore();
    private final long now = System.currentTimeMillis();
    private long ann;
    private File journal;
    private ShadowSmsManager sms;

    @Before
    public void start() throws Exception {
        phone.seventeen = true;
        ann = phone.thread(ANN);
        phone.read(ann, "one", now - 5000);
        journal = new File(folder.getRoot(), "texts-sent");
        sms = shadowOf(SmsManager.getSmsManagerForSubscriptionId(1));
        LinkShellTest.stand(phone, journal);
    }

    @After
    public void stop() {
        LinkShell.verb("test", "unlink");
        phone.close();
    }

    private static JSONObject ok(JSONObject answer) throws Exception {
        assertTrue(answer.toString(), answer.getBoolean("ok"));
        return answer;
    }

    private JSONObject send(Guest g, String to, String words, long at) throws Exception {
        return g.ask("send", "cid", CID, "to", to, "text", words, "sub", 1, "at", at);
    }

    /** What the phone does with a text it was handed: writes it down where the shell cannot see it, and says so. */
    private long goes(String to, String words) throws Exception {
        PendingIntent sent = sms.getLastSentTextMessageParams().getSentIntent();
        long row = phone.sentByShell(to, words, System.currentTimeMillis());
        SenderTest.androidSays(sent, Activity.RESULT_OK, SenderTest.row(row));
        return row;
    }

    private static JSONObject fate(Guest g) throws Exception {
        return ok(g.ask("fate", "cid", new JSONArray().put(CID))).getJSONArray("fate").getJSONObject(0);
    }

    @Test
    public void toSomebodyNew() throws Exception {
        try (Guest g = new Guest()) {
            ok(g.ask("hello"));
            JSONObject a = ok(send(g, BO, "hello", now));
            assertEquals("sending", a.getString("state"));
            assertTrue("no conversation with Bo that one could name", a.isNull("thread"));
            assertEquals("hello", sms.getLastSentTextMessageParams().getText());

            goes(BO, "hello");
            JSONObject s = g.event("state");
            assertEquals("sent", s.getString("state"));
            assertEquals(CID, s.getString("cid"));
            assertTrue("an id that nobody can look for", s.isNull("id") && s.isNull("thread"));
            assertEquals("and the list does not have it", 1, ok(g.ask("threads")).getJSONArray("threads").length());

            assertTrue(fate(g).getBoolean("onPhone"));
            ok(g.ask("delete", "messages", new JSONArray().put(JSONObject.NULL), "cid", new JSONArray().put(CID)));
            assertEquals("Bo's text is off the phone, Ann's is there", 1, phone.count("sms"));
            assertFalse(fate(g).getBoolean("onPhone"));
        }
    }

    @Test
    public void intoAConversationThatIsThere() throws Exception {
        try (Guest g = new Guest()) {
            ok(g.ask("hello"));
            assertEquals(ann, ok(send(g, ANN, "hello", now)).getLong("thread"));
            goes(ANN, "hello");
            JSONObject s = g.event("state");
            assertEquals(ann, s.getLong("thread"));
            assertTrue(s.isNull("id"));
            assertEquals("only what Ann wrote", 1, ok(g.ask("messages", "thread", ann)).getJSONArray("messages").length());
            phone.came(ann, "her answer", System.currentTimeMillis() + 5);
            assertEquals("her answer", g.event("new").getJSONObject("message").getString("text"));
        }
    }

    /** The texting app's own chats are there too, marked, and nobody has seen them here. */
    @Test
    public void whatIsNotShownIsLeftAlone() throws Exception {
        long chat = phone.came(ann, "a chat over the internet", now - 1000);
        phone.db.execSQL("UPDATE sms SET read_restriction=1 WHERE _id=" + chat);
        long shown = phone.came(ann, "a text", now - 900);
        phone.sentByShell(ANN, "from Linux", now - 800);
        try (Guest g = new Guest()) {
            assertEquals(1, ok(g.ask("hello")).getInt("unread"));
            ok(g.ask("read", "thread", ann));
            assertEquals("unread as it was", 1, unread());
            JSONObject t = ok(g.ask("threads", "thread", ann)).getJSONArray("threads").getJSONObject(0);
            assertEquals("s" + shown, t.getString("last"));
            assertEquals(2, t.getInt("count"));
            ok(g.ask("delete", "thread", ann, "upto", new JSONObject().put("s", 1_000_000).put("m", 0).put("t", now)));
            assertEquals("the chat and the one from Linux", 2, phone.count("sms"));
            assertEquals(1, unread());
        }
    }

    private long unread() {
        try (Cursor c = phone.db.rawQuery("SELECT COUNT(*) FROM sms WHERE read=0", null)) {
            c.moveToFirst();
            return c.getLong(0);
        }
    }

    /** The helper went, and with it the answer; the phone sent the text and does not show it. */
    @Test
    public void askedAgainOfTheNextHelper() throws Exception {
        try (Guest g = new Guest()) {
            ok(g.ask("hello"));
            ok(send(g, BO, "hello", now));
            goes(BO, "hello");
            g.event("state");
        }
        LinkShellTest.stand(phone, journal);
        sms.clearLastSentTextMessageParams();
        try (Guest g = new Guest()) {
            ok(g.ask("hello"));
            assertEquals("sent", fate(g).getString("state"));
            JSONObject a = ok(g.ask("send", "cid", CID, "to", BO, "text", "hello", "sub", 1, "at", now, "again", true));
            assertEquals("sent", a.getString("state"));
            assertTrue(a.isNull("message"));
            assertNull("it went once", sms.getLastSentTextMessageParams());

            // One the journal would have, had it gone.
            ok(g.ask("send", "cid", CID + "-2", "to", BO, "text", "two", "sub", 1, "at", System.currentTimeMillis(), "again", true));
            assertEquals("two", sms.getLastSentTextMessageParams().getText());
            sms.clearLastSentTextMessageParams();
            // And one from before the journal: it may have gone, and this phone does not show it.
            a = g.ask("send", "cid", CID + "-3", "to", BO, "text", "three", "sub", 1, "at", now - 86_400_000, "again", true);
            assertEquals(a.toString(), "internal", a.getString("error"));
            assertNull(sms.getLastSentTextMessageParams());
        }
    }

    /** Its owner opened it in the texting app, and that one wrote it down as its own: now it can be read, and has its id. */
    @Test
    public void oneThatIsShownAfterAll() throws Exception {
        try (Guest g = new Guest()) {
            ok(g.ask("hello"));
            ok(send(g, ANN, "hello", now));
            long row = goes(ANN, "hello");
            g.event("state");
            assertTrue(fate(g).isNull("message"));
            phone.db.execSQL("UPDATE sms SET read_restriction=0 WHERE _id=" + row);
            JSONArray m = ok(g.ask("messages", "thread", ann)).getJSONArray("messages");
            assertEquals(CID, m.getJSONObject(1).getString("cid"));
            assertEquals("s" + row, m.getJSONObject(1).getString("id"));
            assertEquals("s" + row, fate(g).getString("message"));
        }
    }
}
