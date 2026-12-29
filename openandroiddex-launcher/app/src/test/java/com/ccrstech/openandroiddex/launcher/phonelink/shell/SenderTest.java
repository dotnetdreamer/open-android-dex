package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.app.Activity;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.Parcel;
import android.provider.Telephony;
import android.telephony.SmsManager;
import android.telephony.SubscriptionManager;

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
import org.robolectric.shadows.ShadowSmsManager;
import org.robolectric.shadows.ShadowSubscriptionManager;

import java.io.File;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.StandardOpenOption;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.TimeUnit;

/** A text goes to Android once, whatever happens to whoever asked for it, to this process or to the phone's own. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 35)
public class SenderTest {

    private static final String BO = "+31600000002", CID = "0f8fad5b-d9cb-469f-a165-70867728950e";

    @Rule
    public final TemporaryFolder folder = new TemporaryFolder();

    private final Context ctx = RuntimeEnvironment.getApplication();
    private final PretendStore phone = new PretendStore();
    private final List<JSONObject> said = new ArrayList<>();
    private File journal;
    private Sender sender;
    private ShadowSmsManager sms;

    @Before
    public void aPhoneWithOneSim() throws Exception {
        ShadowSubscriptionManager.setDefaultSmsSubscriptionId(1);
        sms = shadowOf(SmsManager.getSmsManagerForSubscriptionId(1));
        journal = new File(folder.getRoot(), "texts-sent");
        sender = helper();
    }

    @After
    public void close() {
        phone.close();
    }

    /** A helper as it starts, with what the one before it left on the disk: that one is gone, and what it wanted to do later. */
    private Sender helper() throws Exception {
        if (sender != null) {
            Field later = Sender.class.getDeclaredField("later");
            later.setAccessible(true);
            ((Handler) later.get(sender)).removeCallbacksAndMessages(null);
        }
        return new Sender(phone, oneSim(new Sims(ctx)), new Marks(ctx, phone), journal, said::add);
    }

    /** What the guest is told that lost the connection while its text was on its way. It does not offer it again. */
    private JSONObject fate() throws Exception {
        return sender.fate(new JSONArray().put(CID)).getJSONObject(0);
    }

    /** A pretended SubscriptionManager knows only the SIMs it was told itself, and Sims makes its own. */
    static Sims oneSim(Sims sims) throws Exception {
        Field manager = Sims.class.getDeclaredField("manager");
        manager.setAccessible(true);
        shadowOf((SubscriptionManager) manager.get(sims)).setActiveSubscriptionInfos(ShadowSubscriptionManager.SubscriptionInfoBuilder.newBuilder()
                .setId(1).setSimSlotIndex(0).setCountryIso("nl").setDisplayName("KPN").buildSubscriptionInfo());
        return sims;
    }

    private static JSONObject text(String words) throws Exception {
        return new JSONObject().put("cid", CID).put("to", BO).put("text", words).put("sub", 1).put("at", System.currentTimeMillis());
    }

    private String refused(JSONObject q) throws Exception {
        sms.clearLastSentTextMessageParams();
        try {
            sender.send(q);
        } catch (Refused e) {
            assertNull("refused and sent all the same", sms.getLastSentTextMessageParams());
            return e.code;
        }
        return "sent";
    }

    /** What Android does with what it was given: IIntentSender.send, one way, from its own process. */
    static void androidSays(PendingIntent to, int result, Intent i) throws Exception {
        IBinder b = (IBinder) Refl.call(Refl.call(to, "getTarget", new Class<?>[]{}), "asBinder", new Class<?>[]{});
        Parcel p = Parcel.obtain();
        p.writeInterfaceToken("android.content.IIntentSender");
        p.writeInt(result);
        p.writeInt(i == null ? 0 : 1);
        if (i != null) i.writeToParcel(p, 0);
        p.setDataPosition(0);
        b.transact(IBinder.FIRST_CALL_TRANSACTION, p, null, IBinder.FLAG_ONEWAY);
        p.recycle();
    }

    static Intent row(long id) {
        return new Intent().putExtra("uri", "content://sms/" + id);
    }

    private String last(String field) throws Exception {
        return said.get(said.size() - 1).getString(field);
    }

    @Test
    public void onceAndWhatBecomesOfIt() throws Exception {
        JSONObject a = sender.send(text("hello").put("to", "+31 6 00-00 00 02"));
        ShadowSmsManager.TextSmsParams p = sms.getLastSentTextMessageParams();
        assertEquals("a number as it is dialled", BO, p.getDestinationAddress());
        assertEquals("hello", p.getText());
        assertNull("nobody asked for a report", p.getDeliveryIntent());
        assertEquals("sending", a.getString("state"));
        assertEquals(1, a.getInt("segments"));
        assertTrue(a.isNull("message"));
        long t = a.getLong("thread");
        assertEquals(List.of(), said);

        // The answer got lost on the way: asked again, told again, not sent again.
        sms.clearLastSentTextMessageParams();
        assertEquals("sending", sender.send(text("hello").put("again", true)).getString("state"));
        assertNull(sms.getLastSentTextMessageParams());

        long row = phone.went(t, "hello", System.currentTimeMillis());
        androidSays(p.getSentIntent(), Activity.RESULT_OK, row(row));
        assertEquals("sent", last("state"));
        assertEquals("s" + row, last("id"));
        assertEquals(CID, last("cid"));
        assertEquals("s" + row, sender.send(text("hello")).getString("message"));
        assertNull(sms.getLastSentTextMessageParams());
    }

    @Test
    public void whatNeverGoesOut() throws Exception {
        assertEquals("empty", refused(text("")));
        assertEquals("badnumber", refused(text("x").put("to", "SHOP")));
        assertEquals("badnumber", refused(text("x").put("to", "")));
        assertEquals("nosim", refused(text("x").put("sub", 9)));
        assertEquals("toolong", refused(text("x".repeat(153 * 26))));
        assertEquals("notsent", refused(text("x").put("cid", "no id at all")));
        assertEquals("none of them was remembered as sent", "sent", refused(text("x")));
    }

    /** A full disk: a later helper would not know that it went, and send it again. */
    @Test
    public void notWithoutWritingItDown() throws Exception {
        journal = new File(folder.getRoot(), "not there/texts-sent");
        sender = helper();
        assertEquals("full", refused(text("hello")));
        assertNull(sms.getLastSentTextMessageParams());
    }

    /** With "internal" the guest tells a person that nobody can say: not where it is certain that nothing went. */
    @Test
    public void nothingWasHandedOver() throws Exception {
        phone.fails = q -> q.contains("threadID");
        assertEquals("notsent", refused(text("hello")));
        phone.fails = null;
        assertEquals("sent", refused(text("hello")));
    }

    /** The address book of somebody in Britain has it so, and gives it to the guest. */
    @Test
    public void aNumberWithAZeroInBrackets() throws Exception {
        String to = "+447700900123";
        phone.person(1, "Ann", "+44 (0)7700 900123", PretendStore.MOBILE, false);
        JSONObject n = new People(phone, () -> "GB").find("ann", 5).getJSONArray("people").getJSONObject(0).getJSONArray("numbers").getJSONObject(0);
        assertEquals(to, n.getString("number"));
        long there = phone.thread(to);
        assertEquals("the conversation there is", there, sender.send(text("hello").put("to", "+44 (0)7700 900123")).getLong("thread"));
        assertEquals(to, sms.getLastSentTextMessageParams().getDestinationAddress());
    }

    /** Nobody at the phone, which asks whether to send it. */
    @Test
    public void androidSaysNothing() throws Exception {
        sender.send(text("PARK 12-AB-3").put("to", "7275"));
        PendingIntent p = sms.getLastSentTextMessageParams().getSentIntent();
        turn(9);
        assertEquals(List.of(), said);
        turn(2);
        assertEquals("asking", last("state"));
        assertEquals("the answer is the same", "asking", sender.send(text("PARK 12-AB-3").put("again", true)).getString("state"));
        said.clear();
        turn(4 * 60);
        assertEquals(List.of(), said);
        turn(60);
        assertEquals("failed", last("state"));
        assertEquals("unknown", last("why"));
        // Ten minutes later somebody taps "Send" there. That is the truth, and whoever is asked next knows it.
        turn(600);
        long row = phone.went(phone.thread("7275"), "PARK 12-AB-3", System.currentTimeMillis());
        androidSays(p, Activity.RESULT_OK, row(row));
        assertEquals("sent", last("state"));
        assertTrue(said.get(said.size() - 1).isNull("why"));
        sender = helper();
        assertEquals("sent", sender.fate(new JSONArray().put(CID)).getJSONObject(0).getString("state"));
    }

    /** One part of three went, and then nothing more: that is no question at the phone. */
    @Test
    public void halfOfALongOneAndNoMore() throws Exception {
        sender.send(text("x".repeat(400)));
        List<PendingIntent> p = sms.getLastSentMultipartTextMessageParams().getSentIntents();
        turn(8);
        androidSays(p.get(0), Activity.RESULT_OK, null);
        turn(280);
        assertEquals(List.of(), said);
        turn(30);
        assertEquals("unknown", last("why"));
        androidSays(p.get(1), Activity.RESULT_OK, null);
        androidSays(p.get(2), Activity.RESULT_OK, null);
        assertEquals("sent", last("state"));
    }

    private static void turn(int seconds) {
        shadowOf(Looper.getMainLooper()).idleFor(seconds, TimeUnit.SECONDS);
    }

    @Test
    public void whatBecameOfThem() throws Exception {
        long t = sender.send(text("hello")).getLong("thread");
        JSONObject f = sender.fate(new JSONArray().put(CID).put("nobody-knows-it")).getJSONObject(0);
        assertEquals("sending", f.getString("state"));
        assertEquals(t, f.getLong("thread"));
        assertFalse(f.getBoolean("onPhone"));
        long row = phone.went(t, "hello", System.currentTimeMillis());
        androidSays(sms.getLastSentTextMessageParams().getSentIntent(), Activity.RESULT_OK, row(row));
        sender = helper();
        JSONArray l = sender.fate(new JSONArray().put(CID).put("nobody-knows-it"));
        assertEquals("one that nobody knows is not in it", 1, l.length());
        f = l.getJSONObject(0);
        assertEquals("sent", f.getString("state"));
        assertEquals("s" + row, f.getString("message"));
        assertTrue(f.getBoolean("onPhone"));
        assertEquals(CID, f.getString("cid"));
    }

    /** The clock was ahead when it went, and was put right before the next helper came. */
    @Test
    public void aClockThatWasPutBack() throws Exception {
        long ahead = System.currentTimeMillis() + 3L * 86_400_000;
        new Journal(journal).write(new Going(CID, 5, 1, ahead, 0));
        sender = helper();
        assertEquals("sending", sender.send(text("hello").put("again", true).put("at", ahead)).getString("state"));
        assertNull("it went once already", sms.getLastSentTextMessageParams());
        turn(6 * 60);
        assertEquals("and three days are not waited for", "unknown", last("why"));
    }

    /** It went a minute before this helper came, and then the clock was put back: the five minutes are not over when they should be. */
    @Test
    public void aClockThatWasPutBackMeanwhile() throws Exception {
        new Journal(journal).write(new Going(CID, 5, 1, System.currentTimeMillis() - 60_000, 0));
        sender = helper();
        // Here the clock on the wall stands still, which is as good as putting it back.
        turn(4 * 60 + 2);
        assertEquals("sending", fate().getString("state"));
        said.clear();
        turn(3 * 60);
        assertEquals("unknown", last("why"));
        said.clear();
        turn(600);
        assertEquals("and nobody looks for it any more", List.of(), said);
    }

    /** What the network says about a text that did not arrive comes without its report where the text went over the internet (17). */
    @Test
    public void aReportThatSaysNo() throws Exception {
        long t = sender.send(text("hello").put("report", true)).getLong("thread");
        ShadowSmsManager.TextSmsParams p = sms.getLastSentTextMessageParams();
        long row = phone.went(t, "hello", System.currentTimeMillis());
        androidSays(p.getSentIntent(), Activity.RESULT_OK, row(row));
        androidSays(p.getDeliveryIntent(), Activity.RESULT_CANCELED, null);
        assertEquals("undelivered", last("state"));
        assertEquals(Telephony.Sms.STATUS_FAILED, status(row));
    }

    /** As the network sends it (3GPP TS 23.040, a STATUS-REPORT: TP-Status 0x00, "received by the SME"). */
    @Test
    public void aReportAsItComes() throws Exception {
        sender.send(text("hello").put("report", true));
        ShadowSmsManager.TextSmsParams p = sms.getLastSentTextMessageParams();
        long row = phone.went(phone.thread(BO), "hello", System.currentTimeMillis());
        androidSays(p.getSentIntent(), Activity.RESULT_OK, row(row));
        androidSays(p.getDeliveryIntent(), Activity.RESULT_OK, report(0x20));
        assertEquals("still trying", "sent", last("state"));
        androidSays(p.getDeliveryIntent(), Activity.RESULT_OK, report(0));
        assertEquals("delivered", last("state"));
        assertEquals(Telephony.Sms.STATUS_COMPLETE, status(row));
    }

    /** The service centre's address left out, reference 1, to +31600000002, both times 2026-12-26 03:00:00. */
    private static Intent report(int status) {
        byte[] pdu = {0, 0x06, 0x01, 0x0B, (byte) 0x91, 0x13, 0x06, 0x00, 0x00, 0x00, (byte) 0xF2,
                0x62, 0x21, 0x62, 0x30, 0x00, 0x00, 0x00, 0x62, 0x21, 0x62, 0x30, 0x00, 0x00, 0x00, (byte) status};
        return new Intent().putExtra("pdu", pdu).putExtra("format", "3gpp");
    }

    /** A report can take days: by then the row's id may be another text's. */
    @Test
    public void aReportForATextThatIsGone() throws Exception {
        long t = sender.send(text("hello").put("report", true)).getLong("thread");
        ShadowSmsManager.TextSmsParams p = sms.getLastSentTextMessageParams();
        long row = phone.went(t, "hello", System.currentTimeMillis());
        androidSays(p.getSentIntent(), Activity.RESULT_OK, row(row));
        phone.delete(Uri.parse("content://sms/" + row), null, null);
        assertEquals(row, phone.came(t, "somebody else's words", System.currentTimeMillis() + 3_600_000));
        androidSays(p.getDeliveryIntent(), Activity.RESULT_OK, null);
        assertEquals("delivered", last("state"));
        assertEquals("nothing is written into it", -1, status(row));
    }

    private int status(long row) {
        try (Cursor c = phone.db.rawQuery("SELECT status FROM sms WHERE _id=" + row, null)) {
            return c.moveToFirst() ? c.getInt(0) : 99;
        }
    }

    @Test
    public void aFailedOneSaysWhy() throws Exception {
        sender.send(text("hello"));
        phone.settings.put("airplane_mode_on", "1");
        long t = phone.thread(BO);
        androidSays(sms.getLastSentTextMessageParams().getSentIntent(), SmsManager.RESULT_ERROR_RADIO_OFF, row(phone.failed(t, "hello", 1)));
        assertEquals("failed", last("state"));
        assertEquals("airplane", last("why"));
        // Its own answer once more, and nothing is sent: a new try has a new id.
        sms.clearLastSentTextMessageParams();
        assertEquals("failed", sender.send(text("hello")).getString("state"));
        assertNull(sms.getLastSentTextMessageParams());
    }

    @Test
    public void aLongOneWithAReport() throws Exception {
        JSONObject a = sender.send(text("x".repeat(400)).put("report", true));
        assertEquals(3, a.getInt("segments"));
        ShadowSmsManager.TextMultipartParams p = sms.getLastSentMultipartTextMessageParams();
        assertEquals(3, p.getSentIntents().size());
        long row = phone.went(a.getLong("thread"), "x".repeat(400), System.currentTimeMillis());
        androidSays(p.getSentIntents().get(0), Activity.RESULT_OK, null);
        androidSays(p.getSentIntents().get(2), Activity.RESULT_OK, null);
        assertEquals("not all of it went", List.of(), said);
        androidSays(p.getSentIntents().get(1), Activity.RESULT_OK, row(row));
        assertEquals("sent", last("state"));
        for (PendingIntent i : p.getDeliveryIntents()) androidSays(i, Activity.RESULT_OK, null);
        assertEquals("delivered", last("state"));

        // Read from the phone it is the guest's own, and arrived.
        Msg m = TextsTest.texts(phone, new People(phone, () -> "NL")).sms("_id=" + row, null, null).get(0);
        assertEquals("written down where the phone's own app looks", "delivered", m.state);
        sender.knows(m);
        assertEquals(CID, m.cid);
    }

    /** The helper went with the answer to come: the next one looks for the text and does not send it. */
    @Test
    public void theHelperWentWithTheAnswer() throws Exception {
        long t = sender.send(text("hello")).getLong("thread");
        sms.clearLastSentTextMessageParams();
        sender = helper();
        assertEquals("nobody knows yet", "sending", sender.send(text("hello").put("again", true)).getString("state"));
        long row = phone.went(t, "hello", System.currentTimeMillis());
        sender.changed();
        assertEquals("sent", last("state"));
        assertEquals("s" + row, last("id"));
        assertNull(sms.getLastSentTextMessageParams());
        // And the one after that knows it at once.
        sender = helper();
        assertEquals("sent", sender.send(text("hello").put("again", true)).getString("state"));
        assertNull(sms.getLastSentTextMessageParams());
    }

    /** The same for a guest that asks what became of it, and nobody has the words any more. */
    @Test
    public void theHelperWentAndTheTextWent() throws Exception {
        long now = System.currentTimeMillis(), t = sender.send(text("hello")).getLong("thread");
        phone.went(t, "typed on the phone", now);
        phone.went(phone.thread("+31600000003"), "hello", now);
        sender = helper();
        assertEquals("nobody knows yet", "sending", fate().getString("state"));
        long row = phone.went(t, "hello", now);
        sender.changed();
        assertEquals("sent", last("state"));
        assertEquals("s" + row, last("id"));
        assertEquals("sent", fate().getString("state"));
    }

    /** Two on their way, and the row of the first is there before the next helper is. */
    @Test
    public void whatIsThereWhenTheNextHelperStarts() throws Exception {
        long t = sender.send(text("one")).getLong("thread");
        sender.send(text("two").put("cid", CID + "-2"));
        phone.went(t, "one", System.currentTimeMillis());
        sender = helper();
        assertEquals("sent", fate().getString("state"));
        assertEquals("the other is asked for, and the first is said", CID, last("cid"));
        assertEquals("sending", sender.send(text("two").put("cid", CID + "-2").put("again", true)).getString("state"));
    }

    /** It never went: the phone was switched off, or the network said no when nobody listened any more. */
    @Test
    public void theHelperWentAndTheTextDidNot() throws Exception {
        sender.send(text("hello"));
        turn(11);
        assertEquals("asking", last("state"));
        sender = helper();
        said.clear();
        assertEquals("somebody may be tapping there", "asking", fate().getString("state"));
        turn(4 * 60);
        assertEquals(List.of(), said);
        turn(62);
        assertEquals("nobody has asked", "failed", last("state"));
        assertEquals("unknown", last("why"));
        sender = helper();
        said.clear();
        assertEquals("unknown", fate().getString("why"));
        turn(600);
        assertEquals("and that is the end of it", List.of(), said);
    }

    private void thePhoneGoes() throws Exception {
        Method went = Sender.class.getDeclaredMethod("phoneWent");
        went.setAccessible(true);
        went.invoke(sender);
    }

    /** The phone's own process wrote the text down and went before it could answer. */
    @Test
    public void thePhoneWentWithTheAnswer() throws Exception {
        long t = sender.send(text("hello")).getLong("thread");
        phone.went(t, "hello", System.currentTimeMillis());
        thePhoneGoes();
        assertEquals("sent", last("state"));
    }

    /** Or with half of it: the last part's answer names the row, and the first one's never comes. */
    @Test
    public void thePhoneWentWithHalfOfTheAnswer() throws Exception {
        String words = "long words ".repeat(20);
        long t = sender.send(text(words)).getLong("thread");
        List<PendingIntent> parts = sms.getLastSentMultipartTextMessageParams().getSentIntents();
        long row = phone.went(t, words, System.currentTimeMillis());
        androidSays(parts.get(parts.size() - 1), Activity.RESULT_OK, row(row));
        assertEquals("sending", fate().getString("state"));
        thePhoneGoes();
        assertEquals("sent", last("state"));
        assertEquals("s" + row, last("id"));
    }

    /** The answer was under way when the process went: it counts, and nobody gives the text up after it. */
    @Test
    public void anAnswerAfterThePhoneWent() throws Exception {
        sender.send(text("hello"));
        thePhoneGoes();
        androidSays(sms.getLastSentTextMessageParams().getSentIntent(), SmsManager.RESULT_ERROR_NO_SERVICE, null);
        assertEquals("noservice", last("why"));
        said.clear();
        turn(600);
        assertEquals(List.of(), said);
        assertEquals("noservice", fate().getString("why"));
    }

    /** The disk was full in the middle of a line, or a helper ended in it; then there is room, a text goes, and its helper ends as well. */
    @Test
    public void aLineThatWasCutBeforeIt() throws Exception {
        String cut = Journal.line(new Going(CID + "-1", 5, 1, System.currentTimeMillis(), 0)).substring(0, 46);
        Files.write(journal.toPath(), cut.getBytes(StandardCharsets.UTF_8), StandardOpenOption.APPEND);
        sender.send(text("hello"));
        assertNotNull(sms.getLastSentTextMessageParams());
        sms.clearLastSentTextMessageParams();
        sender = helper();
        sender.send(text("hello").put("again", true));
        assertNull("it went once", sms.getLastSentTextMessageParams());
    }

    @Test
    public void neverHeardOfAgain() throws Exception {
        new Journal(journal).write(new Going(CID, 5, 1, System.currentTimeMillis() - 6 * 60_000, 0));
        sender = helper();
        JSONObject a = sender.send(text("hello").put("again", true).put("at", System.currentTimeMillis() - 6 * 60_000));
        assertEquals("failed", a.getString("state"));
        assertEquals("unknown", a.getString("why"));
        assertNull(sms.getLastSentTextMessageParams());
    }

    /**
     * The journal is gone, and the text is not among the sent ones. Android
     * writes it down when it has gone, and somebody may still have to say yes
     * to it at the phone: whatever the time, nobody can say that it never will.
     */
    @Test
    public void androidMayStillHaveIt() throws Exception {
        long now = System.currentTimeMillis();
        for (long ago : new long[]{20_000, 6 * 60_000, 86_400_000}) {
            assertEquals("internal", refused(text("hello").put("again", true).put("at", now - ago)));
        }
    }

    /** It never went, says the journal: the same words, typed on the phone or known to nobody, do not make it one that did. */
    @Test
    public void itNeverWentAndTheSameWordsDid() throws Exception {
        long now = System.currentTimeMillis();
        phone.went(phone.thread(BO), "hello", now + 100);
        sender.send(text("hello").put("again", true).put("at", now));
        assertEquals("hello", sms.getLastSentTextMessageParams().getText());
    }

    /**
     * The same words twice. The first never went, and its helper is gone; the
     * second goes, and the phone's texts change a moment before Android says
     * which row is the second one's: that row is not the first one's.
     */
    @Test
    public void theSameWordsOnceMore() throws Exception {
        long t = sender.send(text("ok")).getLong("thread");
        sender = helper();
        sms.clearLastSentTextMessageParams();
        sender.send(text("ok").put("cid", CID + "-2"));
        PendingIntent second = sms.getLastSentTextMessageParams().getSentIntent();
        long row = phone.went(t, "ok", System.currentTimeMillis());
        sender.changed();
        assertEquals(List.of(), said);
        androidSays(second, Activity.RESULT_OK, row(row));
        assertEquals("sent", last("state"));
        assertEquals("s" + row, last("id"));
        assertEquals(CID + "-2", last("cid"));
        sender.changed();
        assertEquals("sending", fate().getString("state"));
        // The first one went after all, and Android was slow to write it down.
        long other = phone.went(t, "ok", System.currentTimeMillis());
        sender.changed();
        assertEquals(CID, last("cid"));
        assertEquals("s" + other, last("id"));
    }

    /** Whatever else is still out does not keep a text from its row: other words, or somebody else. */
    @Test
    public void whileOthersAreOut() throws Exception {
        long t = sender.send(text("ok")).getLong("thread");
        sender = helper();
        sender.send(text("something else").put("cid", CID + "-2"));
        sender.send(text("ok").put("cid", CID + "-3").put("to", "+31600000003"));
        long row = phone.went(t, "ok", System.currentTimeMillis());
        sender.changed();
        assertEquals("s" + row, last("id"));
        assertEquals(CID, last("cid"));
    }

    /** A row from before the second one went is not the second one's, and no other is once Android has said which one it has. */
    @Test
    public void theSameWordsAndWhoseRowItIs() throws Exception {
        String words = "long words ".repeat(20);
        long now = System.currentTimeMillis(), t = phone.thread(BO);
        for (String one : new String[]{"-a", "-b"}) new Journal(journal).write(new Going(CID + one, t, 2, now - 10_000, Going.mark(CID + one, words)));
        sender = helper();
        sender.send(text(words));
        long before = phone.went(t, words, now - 5000);
        sender.changed();
        assertEquals("s" + before, last("id"));
        List<PendingIntent> parts = sms.getLastSentMultipartTextMessageParams().getSentIntents();
        androidSays(parts.get(parts.size() - 1), Activity.RESULT_OK, row(phone.went(t, words, now)));
        assertEquals("the other part has no answer yet", "sending", fate().getString("state"));
        long after = phone.went(t, words, now);
        sender.changed();
        assertEquals("s" + after, last("id"));
    }

    /** And asked for once more by a guest that lost the connection, with the journal gone as well. */
    @Test
    public void theSameWordsOnceMoreAndNoJournal() throws Exception {
        sender.send(text("ok").put("cid", CID + "-2"));
        phone.went(phone.threadOf(BO), "ok", System.currentTimeMillis());
        assertEquals("internal", refused(text("ok").put("again", true).put("at", System.currentTimeMillis() - 20_000)));
    }

    /** A helper that knows nothing (its file is gone) finds the text among the sent ones. */
    @Test
    public void foundAmongTheSentOnes() throws Exception {
        long before = System.currentTimeMillis() - 60_000, t = phone.thread(BO), other = phone.thread("+31600000003");
        phone.went(t, "hello", before - 60_000);
        phone.went(other, "hello", before);
        long row = phone.went(t, "hello", before + 100);
        JSONObject a = sender.send(text("hello").put("again", true).put("at", before));
        assertEquals("not the one of a minute earlier, nor somebody else's", "s" + row, a.getString("message"));
        assertNull(sms.getLastSentTextMessageParams());
        // The same words once more, on purpose: that row is taken, and of this one nobody knows anything.
        assertEquals("internal", refused(text("hello").put("cid", CID + "-2").put("again", true).put("at", before)));
    }

    @Test
    public void anIdGivenOutAgainIsNotTheGuests() throws Exception {
        long t = sender.send(text("hello")).getLong("thread"), row = phone.went(t, "hello", System.currentTimeMillis());
        androidSays(sms.getLastSentTextMessageParams().getSentIntent(), Activity.RESULT_OK, row(row));
        Msg later = new Msg(false, row);
        later.thread = t;
        later.mine = true;
        later.when = System.currentTimeMillis() + 3_600_000;
        sender.knows(later);
        assertNull(later.cid);
    }

    @Test
    public void anOutboxThatWaits() throws Exception {
        for (int i = 0; i < 27; i++) sender.send(text("n" + i).put("cid", CID + i));
        JSONObject one = text("one more").put("cid", CID + "last");
        assertEquals("busy", refused(one));
        try {
            sender.send(one);
        } catch (Refused e) {
            assertEquals("wait", e.field);
            assertTrue((Long) e.value > 50_000);
        }
        // Whoever starts next counts them too.
        sender = helper();
        assertEquals("busy", refused(one));
    }

    @Test
    public void switchedOff() throws Exception {
        sender.send(text("hello"));
        assertTrue(journal.exists());
        PendingIntent p = sms.getLastSentTextMessageParams().getSentIntent();
        sender.forget();
        androidSays(p, Activity.RESULT_OK, row(5));
        assertFalse("nothing is written down any more", journal.exists());
        assertEquals(List.of(), said);
        sms.clearLastSentTextMessageParams();
        assertEquals("nolink", refused(text("one that was asked for that moment").put("cid", "another-id")));
        assertNull(sms.getLastSentTextMessageParams());
        assertFalse(journal.exists());
    }
}
