package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import org.json.JSONArray;
import org.json.JSONObject;
import org.junit.After;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

import java.io.File;
import java.io.IOException;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Random;

/** Conversations and messages as the phone has them, in its own order, whole. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 35)
public class TextsTest {

    private static final long T = 1_800_000_000_000L;
    private static final String ANN = "+31600000001", BO = "+31600000002", CAS = "+31600000003";

    private final PretendStore phone = new PretendStore();
    private final People people = new People(phone, () -> "NL");
    private final Texts texts = texts(phone, people);

    static Texts texts(PretendStore phone, People people) {
        return new Texts(phone, people, new Sender(phone, null, null, new File("/no/such/folder/texts-sent"), e -> { }), new Pictures(phone));
    }

    private static List<String> all(JSONArray a, String field) throws Exception {
        List<String> l = new ArrayList<>();
        for (int i = 0; i < a.length(); i++) l.add(a.getJSONObject(i).getString(field));
        return l;
    }

    @After
    public void close() {
        phone.close();
    }

    @Test
    public void aConversationsLine() throws Exception {
        phone.person(7, "Ann", "06 00 00 00 01", PretendStore.MOBILE, false);
        long ann = phone.thread(ANN), shop = phone.thread("SHOP"), empty = phone.thread(BO);
        phone.read(ann, "one", T);
        phone.went(ann, "two", T + 1000);
        phone.came(ann, "three", T + 2000);
        phone.failed(ann, "not sent", T + 9000);
        phone.came(shop, "your parcel", T + 3000);
        phone.failed(empty, "nothing else in it", T + 9000);

        JSONObject a = texts.threads(50, 0);
        assertFalse(a.getBoolean("more"));
        assertEquals("the newest first, and none with nothing to see in it", List.of("your parcel", "three"), all(a.getJSONArray("threads"), "text"));
        JSONObject s = a.getJSONArray("threads").getJSONObject(0), l = a.getJSONArray("threads").getJSONObject(1);
        assertEquals(ann, l.getLong("id"));
        assertEquals(T + 2000, l.getLong("when"));
        assertEquals(3, l.getInt("count"));
        assertEquals(1, l.getInt("unread"));
        assertFalse(l.getBoolean("mine"));
        assertTrue(l.getBoolean("reply"));
        assertTrue(l.isNull("why") && l.isNull("attach"));
        JSONObject p = l.getJSONArray("people").getJSONObject(0);
        assertEquals("Ann", p.getString("name"));
        assertEquals(ANN, p.getString("number"));
        assertEquals("nobody can answer a name", "sender", s.getString("why"));
        assertFalse(s.getBoolean("reply"));
        assertTrue(s.getJSONArray("people").getJSONObject(0).isNull("name"));

        assertEquals(1, texts.thread(ann).getJSONArray("threads").length());
        assertEquals("one that is gone", 0, texts.thread(999).getJSONArray("threads").length());
        assertEquals(List.of("three"), all(texts.threads(50, T + 3000).getJSONArray("threads"), "text"));
        assertTrue(texts.threads(1, 0).getBoolean("more"));
    }

    @Test
    public void aPictureOfAGroup() throws Exception {
        long all = phone.thread(ANN, BO, CAS);
        phone.picture(all, BO, T, "application/smil", "0.smil", "text/plain", "look", "image/jpeg", "sea.jpg", "text/plain", "at this");
        phone.picture(all, null, T + 5000, "image/png", "hill.png");
        JSONObject l = texts.threads(50, 0).getJSONArray("threads").getJSONObject(0);
        assertEquals(3, l.getJSONArray("people").length());
        assertEquals("group", l.getString("why"));
        assertEquals("image", l.getString("attach"));
        assertTrue(l.getBoolean("mine"));
        assertEquals("", l.getString("text"));

        JSONArray m = texts.messages(all, 40, null).getJSONArray("messages");
        assertEquals("the words of all its parts, the pictures beside them", "look\nat this", m.getJSONObject(0).getString("text"));
        assertEquals(BO, m.getJSONObject(0).getJSONObject("from").getString("number"));
        assertEquals("sea.jpg", m.getJSONObject(0).getJSONArray("parts").getJSONObject(0).getString("name"));
        assertEquals(1, m.getJSONObject(0).getJSONArray("parts").length());
        assertTrue("one's own needs no name", m.getJSONObject(1).isNull("from"));
        assertEquals("sent", m.getJSONObject(1).getString("state"));
    }

    /** Pages of any size, texts and pictures mixed, many in the same second: together they are the conversation, once. */
    @Test
    public void pagesLeaveOutNothingAndRepeatNothing() throws Exception {
        long t = phone.thread(ANN), other = phone.thread(BO);
        Random r = new Random(4);
        List<Msg> want = new ArrayList<>();
        for (int i = 0; i < 300; i++) {
            long when = T + r.nextInt(60) * 500L;
            boolean picture = r.nextInt(4) == 0;
            if (picture) when = when / 1000 * 1000;
            Msg m = new Msg(picture, picture ? phone.picture(t, ANN, when, "text/plain", "p" + i) : r.nextBoolean() ? phone.came(t, "t" + i, when) : phone.went(t, "t" + i, when));
            m.when = when;
            want.add(m);
            if (i % 3 == 0) phone.came(other, "o" + i, when);
        }
        want.sort(Msg::order);
        List<String> ids = new ArrayList<>();
        for (Msg m : want) ids.add(m.key());
        for (int size : new int[]{1, 7, 40, 200, 299, 300, 301}) {
            List<String> got = new ArrayList<>();
            Place before = null;
            JSONObject a;
            do {
                a = texts.messages(t, size, before);
                got.addAll(0, all(a.getJSONArray("messages"), "id"));
                before = Place.read(a.getString("cursor"));
            } while (a.getBoolean("more"));
            assertEquals("pages of " + size, ids, got);
        }
    }

    @Test
    public void aPageThatWouldBeTooLongALineEndsEarly() throws Exception {
        long t = phone.thread(ANN);
        for (int i = 0; i < 10; i++) phone.came(t, "ü".repeat(90_000), T + i);
        JSONObject a = texts.messages(t, 40, null);
        assertEquals(7, a.getJSONArray("messages").length());
        assertTrue(a.getBoolean("more"));
        assertTrue(a.toString().getBytes("UTF-8").length < Wire.LINE_MOST);
    }

    @Test
    public void aMakersOwnTable() throws Exception {
        PretendStore bare = new PretendStore();
        PretendStore less = new PretendStore("extra TEXT,");
        for (PretendStore p : new PretendStore[]{bare, less}) {
            Texts x = texts(p, new People(p, () -> "NL"));
            long t = p.thread(ANN);
            p.came(t, "hello", T);
            JSONObject m = x.messages(t, 40, null).getJSONArray("messages").getJSONObject(0);
            assertEquals("hello", m.getString("text"));
            assertEquals(-1, m.getInt("sub"));
            assertTrue(m.isNull("subject"));
            p.close();
        }
    }

    @Test
    public void searching() throws Exception {
        long ann = phone.thread(ANN), bo = phone.thread(BO);
        phone.came(ann, "100% sure", T);
        phone.came(ann, "Your Parcel is with ZOË", T + 1000);
        phone.went(bo, "a_b", T + 2000);
        phone.came(bo, "acb", T + 3000);
        phone.failed(bo, "a_b, not sent", T + 4000);
        phone.picture(bo, BO, T + 5000, "text/plain", "100% too", "image/jpeg", "x.jpg");
        assertEquals("newest first, pictures' words as well", List.of("100% too", "100% sure"), search("100%"));
        assertEquals("signs are only themselves", List.of("a_b"), search("a_b"));
        assertEquals("all the words, in any order, whatever their case and accents", List.of("Your Parcel is with ZOË"), search(" zoe  PARC "));
        assertEquals(List.of(), search("zoe a_b"));
        assertEquals(List.of(), search("  "));
        assertEquals(BO, texts.search("a_b", 50).getJSONArray("messages").getJSONObject(0).getJSONArray("people").getJSONObject(0).getString("number"));
        assertEquals("of too many the newest", "100% too", texts.search("100", 1).getJSONArray("messages").getJSONObject(0).getString("text"));
    }

    private List<String> search(String typed) throws Exception {
        return all(texts.search(typed, 50).getJSONArray("messages"), "text");
    }

    /** Android 17 writes selections to its log: nothing of a person may be in one. */
    @Test
    public void nothingOfAPersonInASelection() throws Exception {
        long t = phone.thread(ANN);
        phone.came(t, "Zebra", T);
        texts.threads(50, 0);
        texts.messages(t, 40, null);
        texts.search("Zebra", 50);
        texts.arrived("_id>0", "_id>0", 100);
        for (String s : phone.selections) {
            assertFalse(s, s.contains("Zebra") || s.contains("600000001"));
        }
        assertTrue(phone.selections.size() > 5);
    }

    /** The first page does not get slower with what lies behind it. */
    @Test
    public void tenThousandTexts() throws Exception {
        phone.db.beginTransaction();
        long[] t = new long[200];
        for (int i = 0; i < t.length; i++) t[i] = phone.thread("+3160000" + (1000 + i));
        for (int i = 0; i < 10_000; i++) phone.read(t[i % 7 == 0 ? 0 : i % t.length], "text " + i, T + i * 1000L);
        phone.db.setTransactionSuccessful();
        phone.db.endTransaction();
        texts.threads(50, 0);
        phone.selections.clear();
        phone.given = 0;
        assertEquals(50, texts.threads(50, 0).getJSONArray("threads").length());
        assertEquals(40, texts.messages(t[0], 40, null).getJSONArray("messages").length());
        // Times are for a phone (test/phonelink-helper-test.mjs --speed): here it is the work that must not grow with the texts.
        assertTrue("rows for ninety that are shown: " + phone.given, phone.given < 1000);
        assertTrue("a question for each conversation or text there is: " + phone.selections.size(), phone.selections.size() < 12);
    }

    /** Somebody up there waits for an IOException; and a store's own words may quote what it was asked. */
    @Test
    public void whateverGoesWrongWithTheRows() throws Exception {
        phone.came(phone.thread(ANN), "hello", T);
        try {
            phone.rows(Store.SMS, new String[]{"_id"}, null, null, null, r -> {
                throw new IllegalStateException("near hello");
            });
            throw new AssertionError("as if all had been read");
        } catch (IOException e) {
            assertEquals("sms rows: IllegalStateException", e.getMessage());
        }
    }

    @Test
    public void aProviderThatGoesInTheMiddleIsNoEnd() throws Exception {
        long t = phone.thread(ANN);
        for (int i = 0; i < 30; i++) phone.came(t, "x" + i, T + i);
        texts.messages(t, 40, null);
        phone.goesAfter = 10;
        try {
            texts.messages(t, 40, null);
            throw new AssertionError("ten texts taken for all of them");
        } catch (Store.Went e) {
            assertEquals(30, texts.messages(t, 40, null).getJSONArray("messages").length());
        }
    }

    /** A stranger decides what is in a message, and "\u0001" takes six letters on the wire. */
    @Test
    public void whateverIsInAMessageItFitsALine() throws Exception {
        long t = phone.thread(ANN);
        String bad = "\u0001".repeat(360_000);
        List<String> parts = new ArrayList<>(List.of("text/plain", bad));
        for (int i = 0; i < 300; i++) parts.addAll(List.of("image/" + bad.substring(0, 1000), bad.substring(0, 1000)));
        for (int i = 0; i < 5; i++) phone.picture(t, "x".repeat(9000) + "@example.org", T + i, parts.toArray(new String[0]));
        phone.db.execSQL("UPDATE pdu SET sub=?", new Object[]{bad});
        JSONObject page = texts.messages(t, 40, null);
        assertTrue(Wire.line(page).length <= Wire.LINE_MOST);
        assertTrue("a page with less, and one after it", page.getJSONArray("messages").length() >= 1 && page.getBoolean("more"));
        String text = page.getJSONArray("messages").getJSONObject(0).getString("text");
        assertEquals("cut, and one can see that", " […]", text.substring(100_000));
        List<JSONObject> said = new ArrayList<>();
        News news = new News(texts, people, said::add);
        news.begin();
        phone.picture(t, ANN, T + 10_000, parts.toArray(new String[0]));
        news.look();
        assertTrue(Wire.line(said.get(0)).length <= Wire.LINE_MOST);
        assertTrue(Wire.line(texts.search("\u0001", 200)).length <= Wire.LINE_MOST);
    }

    /** Whoever invites to a group decides who is in it, and strangers' addresses are as long as they like. */
    @Test
    public void aGroupOfVeryMany() throws Exception {
        String[] all = new String[3000];
        for (int i = 0; i < all.length; i++) all[i] = "\u0001".repeat(500) + i + "@example.org";
        long t = phone.thread(all);
        phone.read(t, "x", T);
        JSONObject l = texts.threads(50, 0);
        assertEquals(100, l.getJSONArray("threads").getJSONObject(0).getJSONArray("people").length());
        assertTrue(Wire.line(l).length <= Wire.LINE_MOST);
    }

    /** What Android cannot hand over stands for itself: everything around it is there, and the pages after it. */
    @Test
    public void aRowThatCannotBeRead() throws Exception {
        long t = phone.thread(ANN), other = phone.thread(BO);
        long[] ids = new long[30];
        for (int i = 0; i < 30; i++) ids[i] = phone.read(t, i == 24 ? PretendStore.TOO_LONG : "n" + i, T + i);
        phone.read(other, "Bo", T - 1000);
        JSONObject page = texts.messages(t, 10, null);
        assertEquals(List.of("n20", "n21", "n22", "n23", "[…]", "n25", "n26", "n27", "n28", "n29"), all(page.getJSONArray("messages"), "text"));
        assertTrue(page.getBoolean("more"));
        assertEquals("s" + ids[24], page.getJSONArray("messages").getJSONObject(4).getString("id"));
        assertEquals(T + 24, page.getJSONArray("messages").getJSONObject(4).getLong("when"));
        phone.read(t, PretendStore.TOO_LONG, T + 100);
        assertEquals("the list has everybody in it", List.of("[…]", "Bo"), all(texts.threads(50, 0).getJSONArray("threads"), "text"));
        phone.picture(t, ANN, T, "text/plain", PretendStore.TOO_LONG);
        phone.picture(t, ANN, T, "text/plain", "n28 and a tree");
        assertEquals("and so has a search", List.of("n28", "n28 and a tree"), all(texts.search("n28", 10).getJSONArray("messages"), "text"));
    }

    /** An address from a crafted message: its own conversation is with nobody one can read, and the others keep theirs. */
    @Test
    public void anAddressThatCannotBeRead() throws Exception {
        phone.read(phone.thread(ANN), "hello", T);
        phone.read(phone.thread(PretendStore.TOO_LONG), "x", T - 1);
        JSONArray l = texts.threads(50, 0).getJSONArray("threads");
        assertEquals(ANN, l.getJSONObject(0).getJSONArray("people").getJSONObject(0).getString("number"));
        assertEquals(0, l.getJSONObject(1).getJSONArray("people").length());
        assertFalse(l.getJSONObject(1).getBoolean("reply"));
    }

    /** Without its people a conversation would look like one with nobody: no answer then, and the question is asked again. */
    @Test
    public void whoItIsWithCannotBeReadThisMoment() throws Exception {
        long t = phone.thread(ANN);
        phone.read(t, "hello", T);
        phone.fails = q -> q.contains("canonical-addresses");
        try {
            texts.thread(t);
            throw new AssertionError("a conversation with nobody");
        } catch (IOException e) {
            phone.fails = null;
        }
        assertEquals(1, texts.thread(t).getJSONArray("threads").getJSONObject(0).getJSONArray("people").length());
    }

    /** A maker's own conversation, and one of nobody: the others keep their people. */
    @Test
    public void oddConversations() throws Exception {
        phone.read(phone.thread(ANN), "hello", T);
        phone.db.execSQL("INSERT INTO threads (recipient_ids) VALUES ('null'),(NULL),(' ')");
        JSONObject l = texts.threads(50, 0).getJSONArray("threads").getJSONObject(0);
        assertEquals(1, l.getJSONArray("people").length());
        assertTrue(l.getBoolean("reply"));
    }

    /** Good wishes to everybody have one moment, and a page ends with a moment. */
    @Test
    public void manyConversationsOfOneMoment() throws Exception {
        for (int i = 0; i < 9; i++) phone.went(phone.thread("+3160000010" + i), "Happy New Year", i < 6 ? T : T - i);
        List<String> all = new ArrayList<>();
        long before = 0;
        for (boolean more = true; more; ) {
            JSONObject a = texts.threads(2, before);
            JSONArray t = a.getJSONArray("threads");
            all.addAll(all(t, "id"));
            before = t.getJSONObject(t.length() - 1).getLong("when");
            more = a.getBoolean("more");
        }
        assertEquals(9, all.size());
        assertEquals(9, new HashSet<>(all).size());
    }

    /** What a line's words are from: the guest names it when the conversation is to be deleted up to there. */
    @Test
    public void theLastOfAConversation() throws Exception {
        long t = phone.thread(ANN), id = phone.read(t, "one", T);
        assertEquals("s" + id, texts.thread(t).getJSONArray("threads").getJSONObject(0).getString("last"));
        id = phone.picture(t, ANN, T + 5000, "text/plain", "two");
        assertEquals("m" + id, texts.thread(t).getJSONArray("threads").getJSONObject(0).getString("last"));
    }

    @Test
    public void theBeginningOfALongOne() {
        String s = "a".repeat(299) + "\uD83D\uDE00" + "b".repeat(50);
        assertEquals("no half an emoji", 299, Msg.beginning(s, 300).length());
        assertEquals(300, Msg.beginning("a".repeat(301), 300).length());
        assertEquals("a", Msg.beginning("a", 300));
        assertEquals(new HashSet<>(List.of("image", "file")), new HashSet<>(List.of(Msg.kind("IMAGE/JPEG"), Msg.kind("application/pdf"))));
    }
}
