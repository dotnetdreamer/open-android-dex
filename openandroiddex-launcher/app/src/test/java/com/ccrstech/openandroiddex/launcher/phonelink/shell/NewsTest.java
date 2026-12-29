package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.database.Cursor;
import android.net.Uri;

import org.json.JSONObject;
import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

import java.io.IOException;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.function.Consumer;

/** Every text that comes in is said once, also when Android gives an id out for the second time. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 35)
public class NewsTest {

    private static final String ANN = "+31600000001", BO = "+31600000002", CAS = "+31600000003";

    /** Before each question to the store something may happen on the phone. */
    private Consumer<String> meanwhile = q -> { };
    private final PretendStore phone = new PretendStore() {
        @Override
        Cursor query(Uri uri, String[] projection, String where, String[] args, String sort) throws IOException {
            meanwhile.accept(uri + " " + where);
            return super.query(uri, projection, where, args, sort);
        }
    };
    private final People people = new People(phone, () -> "NL");
    private final List<JSONObject> said = new ArrayList<>();
    private final News news = new News(TextsTest.texts(phone, people), people, said::add);
    private final long now = System.currentTimeMillis();
    private long ann;

    @Before
    public void whatIsThereIsNoNews() throws Exception {
        ann = phone.thread(ANN);
        phone.read(ann, "old", now - 100_000);
        news.begin();
        look();
    }

    /** What a look says, in short: "new <words>", "changed <conversation>", "changed". */
    private List<String> look() throws Exception {
        said.clear();
        news.look();
        return said();
    }

    private List<String> said() throws Exception {
        return brief(said);
    }

    private static List<String> brief(List<JSONObject> events) throws Exception {
        List<String> l = new ArrayList<>();
        for (JSONObject o : events) {
            l.add(o.getString("t") + (o.has("message") ? " " + o.getJSONObject("message").getString("text") : o.has("thread") ? " " + o.getLong("thread") : ""));
        }
        return l;
    }

    @After
    public void close() {
        phone.close();
    }

    @Test
    public void aTextIsSaidOnceWithItsConversation() throws Exception {
        phone.came(ann, "hello", now);
        phone.came(ann, "again", now + 1);
        assertEquals(List.of("new hello", "new again"), look());
        JSONObject t = said.get(0).getJSONObject("thread");
        assertEquals("as it is now, with both", "again", t.getString("text"));
        assertEquals(2, t.getInt("unread"));
        assertEquals(ANN, t.getJSONArray("people").getJSONObject(0).getString("number"));
        assertEquals(List.of(), look());
        assertEquals(2, news.unread());
    }

    @Test
    public void everythingElseIsAChange() throws Exception {
        long id = phone.came(ann, "hello", now), bo = phone.thread(BO);
        look();
        phone.db.execSQL("UPDATE sms SET read=1 WHERE _id=" + id);
        assertEquals("read on the phone", List.of("changed " + ann), look());
        long mine = phone.went(bo, "from the phone", now + 5);
        assertEquals("sent on the phone", List.of("changed " + bo), look());
        phone.db.execSQL("UPDATE sms SET status=0 WHERE _id=" + mine);
        assertEquals("it arrived", List.of("changed " + bo), look());
        phone.db.execSQL("DELETE FROM sms WHERE thread_id=" + ann);
        assertEquals("deleted", List.of("changed " + ann), look());
    }

    @Test
    public void anIdGivenOutAgainIsANewText() throws Exception {
        long id = phone.came(ann, "one", now);
        look();
        phone.db.execSQL("DELETE FROM sms WHERE _id=" + id);
        assertEquals(List.of("changed " + ann), look());
        assertEquals("the same number again", id, phone.came(ann, "two", now + 5));
        assertEquals(List.of("new two"), look());
        // And with no look in between.
        phone.db.execSQL("DELETE FROM sms WHERE _id=" + id);
        assertEquals(id, phone.came(ann, "three", now + 10));
        assertEquals("and one is gone", List.of("new three", "changed " + ann), look());
        assertEquals(List.of(), look());
    }

    @Test
    public void aBackupPutBackIsNoNews() throws Exception {
        long bo = phone.thread(BO);
        for (int i = 0; i < 300; i++) phone.read(bo, "long ago " + i, now - 90L * 86_400_000 + i);
        assertEquals(List.of("changed " + bo), look());
    }

    @Test
    public void aClockInTheFutureBlocksNothing() throws Exception {
        phone.came(ann, "from 2099", now + 70L * 365 * 86_400_000);
        assertEquals(List.of("new from 2099"), look());
        phone.came(ann, "from today", now);
        assertEquals(List.of("new from today"), look());
    }

    @Test
    public void ofManyChangesNoneIsNamed() throws Exception {
        for (int i = 0; i < 12; i++) phone.read(phone.thread("+3160000010" + i), "x", now - 200_000_000);
        assertEquals(List.of("changed"), look());
    }

    @Test
    public void aPictureMessageIsSaidWhenItIsWhole() throws Exception {
        long all = phone.thread(ANN, BO, CAS);
        long id = phone.picture(all, null, now);
        phone.db.execSQL("UPDATE pdu SET msg_box=1 WHERE _id=" + id);
        assertEquals("nothing in it yet", List.of(), look());
        phone.parts(id, "text/plain", "look");
        assertEquals("not yet who of them", List.of(), look());
        assertEquals("nor to somebody who connects now", List.of(), brief(news.missed(new JSONObject())).stream().filter(s -> s.equals("new look")).toList());
        phone.by(id, CAS);
        assertEquals(List.of("new look"), look());
        assertEquals(CAS, said.get(0).getJSONObject("message").getJSONObject("from").getString("number"));
        assertEquals(List.of(), look());
    }

    @Test
    public void aPictureFromBeforeThePhoneWasOnAgain() throws Exception {
        phone.picture(ann, ANN, now - 3L * 86_400_000, "text/plain", "three days ago");
        assertEquals(List.of("new three days ago"), look());
    }

    @Test
    public void whatAConnectionMissed() throws Exception {
        JSONObject then = news.last();
        assertEquals(List.of(), brief(news.missed(then)));
        phone.came(ann, "one", now + 1);
        phone.picture(ann, ANN, now + 3000, "text/plain", "picture");
        phone.went(ann, "mine", now + 2000);
        assertEquals("not looked at yet: the look says it to all", List.of(), brief(news.missed(then)));
        look();
        assertEquals("the oldest first", List.of("new one", "new picture"), brief(news.missed(then)));
        assertEquals(List.of(), brief(news.missed(news.last())));
        assertEquals("one that knows no times", List.of("new one", "new picture"),
                brief(news.missed(new JSONObject().put("s", then.getLong("s")).put("m", then.getLong("m")))));
    }

    @Test
    public void missedWithAnIdGivenOutAgain() throws Exception {
        long id = phone.came(ann, "one", now + 1);
        look();
        JSONObject then = news.last();
        phone.db.execSQL("DELETE FROM sms WHERE _id=" + id);
        look();
        assertEquals(id, phone.came(ann, "two", now + 500));
        look();
        assertEquals(List.of("new two"), brief(news.missed(then)));
    }

    @Test
    public void ofVeryManyTheNewest() throws Exception {
        JSONObject then = news.last();
        for (int i = 0; i < 250; i++) phone.came(ann, "n" + i, now + i);
        List<String> l = look();
        assertEquals("the others are said to be there", 101, l.size());
        assertEquals("new n150", l.get(0));
        assertEquals("new n249", l.get(99));
        assertEquals("changed", l.get(100));
        assertEquals(100, news.missed(then).size());
        assertEquals(List.of(), look());
        assertFalse(news.waits());
    }

    /** Between the numbers and the words of one look the next text comes in. */
    @Test
    public void oneThatComesInDuringALookIsSaidOnce() throws Exception {
        phone.came(ann, "one", now);
        once("sms type=1 AND (", () -> phone.came(ann, "two", now + 1));
        assertEquals(List.of("new one"), look());
        assertEquals(List.of("new two"), look());
        assertEquals(List.of(), look());
    }

    /** And between any two of the questions about the numbers, of which each then saw another store. */
    @Test
    public void whicheverQuestionSeesItFirst() throws Exception {
        long[] when = {now};
        for (String question : new String[]{"sms/conversations ", "read=0 AND type=1", "content://sms null", "content://mms "}) {
            once(question, () -> phone.came(ann, "during " + question, when[0]++));
            List<String> l = new ArrayList<>(look());
            l.addAll(look());
            l.addAll(look());
            assertEquals(question, 1, Collections.frequency(l, "new during " + question));
        }
    }

    /** The next question that has {@code words} in it is asked after {@code what}. */
    private void once(String words, Runnable what) {
        meanwhile = q -> {
            if (!q.contains(words)) return;
            meanwhile = x -> { };
            what.run();
        };
    }

    /** The words were read, and then the conversation's line could not be. */
    @Test
    public void aLookThatFailsForgetsNothing() throws Exception {
        phone.came(ann, "important", now);
        phone.fails = q -> q.startsWith("content://sms _id IN (");
        try {
            look();
            throw new AssertionError("looked at what was not there");
        } catch (IOException e) {
            assertEquals("not half of it", List.of(), said());
        }
        phone.fails = null;
        assertEquals(List.of("new important"), look());
    }

    /** One that nobody can read is one text less, not the end of all news. */
    @Test
    public void aRowThatCannotBeRead() throws Exception {
        phone.picture(phone.thread(BO), BO, now, "text/plain", PretendStore.TOO_LONG);
        phone.came(ann, "one", now + 1);
        assertEquals("that there is something is said all the same", List.of("new […]", "new one"), look());
        phone.came(ann, "two", now + 2);
        assertEquals(List.of("new two"), look());
    }

    /** Texts and picture messages have numbers of their own, and the same one can be new in both. */
    @Test
    public void aTextWithTheNumberOfAHalfWrittenPicture() throws Exception {
        long bo = phone.thread(BO);
        while (phone.count("pdu") < phone.count("sms")) phone.picture(bo, BO, now - 90L * 86_400_000, "text/plain", "x");
        look();
        JSONObject then = news.last();
        long text = phone.came(ann, "a text", now), picture = phone.picture(bo, BO, now);
        assertEquals("the same number", text, picture);
        assertEquals(List.of("new a text"), look());
        assertEquals(List.of("new a text"), brief(news.missed(then)));
        phone.parts(picture, "text/plain", "whole");
        assertEquals(List.of("new whole"), look());
    }

    /** One that stays empty is no news, but there it is; and it is news when it has something in it after all. */
    @Test
    public void aPictureThatTakesItsTime() throws Exception {
        long bo = phone.thread(BO), id = phone.picture(bo, BO, now);
        assertEquals(List.of(), look());
        assertTrue(news.waits());
        Thread.sleep(4200);
        assertEquals(List.of("changed " + bo), look());
        assertFalse("nobody has to look again and again", news.waits());
        assertEquals(List.of(), look());
        phone.parts(id, "text/plain", "at last");
        assertEquals(List.of("new at last"), look());
        assertEquals(List.of(), look());
    }

    /** Who connects while it is half written hears of it as well, when it is whole. */
    @Test
    public void halfAPictureForWhoConnects() throws Exception {
        JSONObject then = news.last();
        long id = phone.picture(phone.thread(BO), BO, now);
        news.begin();
        assertEquals(List.of(), brief(news.missed(then)));
        assertTrue(news.waits());
        phone.parts(id, "text/plain", "look at this");
        assertTrue(look().contains("new look at this"));
    }

    /** An answer, and before it words of my own from the phone: with the new text alone the conversation would have a hole. */
    @Test
    public void whatElseHappenedInTheConversation() throws Exception {
        phone.went(ann, "sent on the phone", now);
        phone.came(ann, "the answer", now + 1);
        assertEquals(List.of("new the answer", "changed " + ann), look());
        long id = phone.came(ann, "one", now + 2);
        look();
        phone.db.execSQL("DELETE FROM sms WHERE _id<" + id);
        phone.came(ann, "two", now + 3);
        assertEquals(List.of("new two", "changed " + ann), look());
    }

    /** The clock stood ahead by three days when a text came in, and was put right. */
    @Test
    public void missedAfterTheClockWasPutBack() throws Exception {
        phone.read(ann, "came while the clock was ahead", now + 3L * 86_400_000);
        look();
        JSONObject then = news.last();
        phone.came(phone.thread(BO), "came while Linux was away", now + 1000);
        news.begin();
        assertEquals(List.of("new came while Linux was away"), brief(news.missed(then)));
    }
}
