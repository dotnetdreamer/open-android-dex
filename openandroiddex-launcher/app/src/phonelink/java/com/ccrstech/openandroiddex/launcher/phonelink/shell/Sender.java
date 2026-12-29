package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import android.app.Activity;
import android.app.PendingIntent;
import android.content.Intent;
import android.net.Uri;
import android.os.Binder;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.Parcel;
import android.os.RemoteException;
import android.os.SystemClock;
import android.provider.Telephony;
import android.telephony.SmsManager;
import android.telephony.SmsMessage;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.io.File;
import java.io.IOException;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.function.Consumer;

/**
 * Texts going out through Android's own SmsManager, each once, and what
 * becomes of them.
 *
 * <p><b>Never twice.</b> Every text comes with an id of the guest's own
 * ({@code cid}). One that is known here is not sent again, only told about:
 * those of this process, and those of earlier ones from the {@link Journal}.
 * {@code again} on one nobody knows means the guest lost the connection before
 * it heard: it goes now if the journal says that it never did, and is not sent
 * again by itself when nobody can say ({@link #earlier}).
 *
 * <p><b>What Android answers.</b> It takes a PendingIntent for each part. Ours
 * is none that Android made: its binder is in this process, which has no
 * receiver an intent could go to, and Android calls it directly. When the
 * helper that handed a text over is gone, or the phone's own process with the
 * text in it, no answer comes any more: then it is looked for among the sent
 * ones for a while, and given up on after that. It is not sent again: nobody
 * can say that it did not go out.
 *
 * <p><b>When it says nothing.</b> For a short number that may cost extra
 * Android asks on the phone's screen, and some makers' phones do for every
 * text; no answer comes before somebody has tapped there. So a text that is
 * silent for a while is said to be one the phone may be asking about, and
 * after a longer one nobody can say. The answer counts whenever it comes.
 *
 * <p><b>Android 17</b> hides from the shell what the shell sent
 * ({@link Store#hides}): there is no conversation for somebody new, and the
 * sent text's row cannot be read. It is sent without the one, and told without
 * the other's id.
 */
final class Sender {

    /** Longer ones are letters: from the 31st part on Android asks at the phone, see {@link Pace}. */
    private static final int PARTS_MOST = 25;
    /** A text without an answer: after so long the phone may be asking, and after so long nobody can say. */
    private static final long ASKING_MS = 10_000, GIVE_UP_MS = 5 * 60_000;
    private static final long LOOK_AGAIN_MS = 60_000;
    private static final int KNOWN_MOST = 2000, FATES_MOST = 50;

    private final Store store;
    private final Sims sims;
    private final Marks marks;
    private final Journal journal;
    private final Pace pace;
    private final Consumer<JSONObject> tell;
    private final LinkedHashMap<String, Going> known = new LinkedHashMap<>();
    private final Map<Long, Going> rows = new HashMap<>();
    /** Handed over from here, with an answer to come: when Android had each, or last said something about it ({@link #now}). */
    private final Map<Going, Long> out = new HashMap<>();
    /** Without an answer to come, since when: those an earlier helper handed over, and those the phone's own process went with. */
    private final Map<Going, Long> missing = new HashMap<>();
    private final Handler later = new Handler(Looper.getMainLooper());
    private final Runnable lookAgain = this::changed;
    private IBinder phone;
    private boolean off;

    Sender(Store store, Sims sims, Marks marks, File journal, Consumer<JSONObject> tell) {
        this.store = store;
        this.sims = sims;
        this.marks = marks;
        this.tell = tell;
        this.journal = new Journal(journal);
        this.pace = new Pace(store.setting("global", "sms_outgoing_check_max_count"), store.setting("global", "sms_outgoing_check_interval_ms"));
        long now = System.currentTimeMillis();
        for (Going g : this.journal.read(now)) {
            keep(g);
            pace.went(g.segments, g.handed);
            if (!g.over()) miss(g);
        }
    }

    /** Time that goes on while the phone sleeps, and that no setting of the clock changes. */
    private static long now() {
        return SystemClock.elapsedRealtime();
    }

    private void keep(Going g) {
        known.put(g.cid, g);
        if (g.row > 0) rows.put(g.row, g);
        if (known.size() > KNOWN_MOST) {
            Going oldest = known.remove(known.keySet().iterator().next());
            rows.remove(oldest.row, oldest);
        }
    }

    /** {@code m} is a sent text from the phone's store: is it one of the guest's, and did it arrive? Its row does not say everything. */
    synchronized void knows(Msg m) {
        Going g = rows.get(m.id);
        if (g == null || g.thread > 0 && g.thread != m.thread || !g.is(m.when)) return;
        // It can be read here, so its id can be told from now on.
        g.hidden = false;
        m.cid = g.cid;
        if (g.over() && !g.state().equals(Going.FAILED) && m.state.equals(Going.SENT)) m.state = g.state();
    }

    /** Takes the guest's text {@code cid} off the phone. Nothing when nobody knows it, or where Android keeps it. */
    void delete(String cid) throws IOException, Refused {
        Going g;
        long row;
        String its;
        synchronized (this) {
            g = known.get(cid);
            if (g == null || g.row == 0) return;
            row = g.row;
            its = g.is();
        }
        marks.delete(row, its);
        synchronized (this) {
            if (known.get(cid) != g || g.row != row) return;
            rows.remove(row, g);
            g.at(0, 0);
            journal.write(g);
        }
    }

    /** Texts are switched off: nothing about them stays, and none goes out any more. */
    synchronized void forget() {
        off = true;
        known.clear();
        rows.clear();
        out.clear();
        missing.clear();
        later.removeCallbacksAndMessages(null);
        journal.delete();
    }

    // ── a text to send ──

    /**
     * {@code question}: the wire's send. Its answer's fields, once Android has
     * the text. Refused with "internal" it may have gone, nobody can say; with
     * any other word nothing was handed over.
     */
    synchronized JSONObject send(JSONObject question) throws JSONException, Refused {
        String cid = question.optString("cid"), to = question.optString("to"), text = question.optString("text");
        if (off) throw new Refused("nolink", "texts are switched off");
        if (!Journal.goodCid(cid)) throw new Refused("notsent", "no usable cid");
        long now = System.currentTimeMillis();
        boolean number = Numbers.isNumber(to), again = question.optBoolean("again");
        if (number) to = Numbers.dialled(to, sims.region());
        if (again) changed();
        Going g = known.get(cid);
        if (g == null && again) g = earlier(cid, to, text, question.optLong("at", now));
        if (g != null) {
            say(g);
            return answer(g);
        }
        if (text.isEmpty()) throw new Refused("empty", "no words");
        if (!number || to.isEmpty()) throw new Refused("badnumber", "no number");
        try {
            g = handOver(cid, to, text, question.optInt("sub", -1), question.optBoolean("report"), now);
        } catch (IOException | RuntimeException e) {
            throw new Refused("notsent", LinkShell.kind(e));
        }
        return answer(g);
    }

    private Going handOver(String cid, String to, String text, int sub, boolean report, long now) throws IOException, Refused {
        SmsManager sms = SmsManager.getSmsManagerForSubscriptionId(sims.toSendFrom(sub));
        ArrayList<String> parts = sms.divideMessage(text);
        if (parts.size() > PARTS_MOST) throw new Refused("toolong", parts.size() + " parts");
        long wait = pace.wait(parts.size(), now);
        if (wait > 0) throw new Refused("busy", "too many in one minute").with("wait", wait);
        watchPhone();
        Going g = new Going(cid, thread(to), parts.size(), now, Going.mark(cid, text));
        // What is not written down is not handed over: a later helper would send it a second time.
        if (!journal.write(g)) throw new Refused("full", "no room to write down that it goes");
        keep(g);
        out.put(g, now());
        try {
            hand(g, sms, to, parts, report);
        } catch (RuntimeException e) {
            // Nothing went out: as if it had never been asked.
            known.remove(cid);
            out.remove(g);
            journal.write(Going.known(cid, g.thread, g.segments, now, g.mark, Journal.REFUSED, null));
            throw new Refused(e instanceof SecurityException ? "noperm" : e instanceof IllegalArgumentException ? "badnumber"
                    : e instanceof UnsupportedOperationException ? "unsupported" : "notsent", "Android refused: " + e.getClass().getSimpleName());
        }
        pace.went(parts.size(), now);
        listen(g, ASKING_MS);
        return g;
    }

    private void hand(Going g, SmsManager sms, String to, ArrayList<String> parts, boolean report) {
        ArrayList<PendingIntent> sent = new ArrayList<>(), arrived = new ArrayList<>();
        for (int i = 0; i < parts.size(); i++) {
            int part = i;
            sent.add(direct((result, intent) -> sent(g, part, result, intent)));
            if (report) arrived.add(direct((result, intent) -> arrived(g, part, result, intent)));
        }
        if (parts.size() == 1) sms.sendTextMessage(to, null, parts.get(0), sent.get(0), report ? arrived.get(0) : null);
        else sms.sendMultipartTextMessage(to, null, parts, sent, report ? arrived : null);
    }

    /** The conversation with {@code to}. Android makes one when there is none yet; 0 where it does not do that for the shell. */
    private long thread(String to) throws IOException {
        long[] id = new long[1];
        store.rows(Uri.parse("content://mms-sms/threadID").buildUpon().appendQueryParameter("recipient", to).build(),
                new String[]{"_id"}, null, null, null, r -> id[0] = r.number("_id", 0));
        return id[0];
    }

    // ── what became of it ──

    private void sent(Going g, int part, int result, Intent i) {
        String why = result == Activity.RESULT_OK ? null : Reasons.of(result, "1".equals(store.setting("global", "airplane_mode_on")));
        long row = row(i);
        boolean hidden = row > 0 && why == null && !readable(row), other;
        synchronized (this) {
            // Switched off meanwhile: what is forgotten stays so.
            if (known.get(g.cid) != g) return;
            other = row > 0 && row != g.row;
            if (other) {
                g.at(row, System.currentTimeMillis());
                g.hidden = hidden;
                rows.put(row, g);
            }
            other |= g.part(part, why);
            out.computeIfPresent(g, (k, since) -> now());
            if (g.over()) {
                out.remove(g);
                // An answer that was under way when the phone's own process went.
                missing.remove(g);
            } else {
                listen(g, GIVE_UP_MS);
            }
            journal.write(g);
        }
        if (why != null) LinkShell.log("Android could not send a text: " + result);
        if (other) say(g);
    }

    private void arrived(Going g, int part, int result, Intent i) {
        byte[] pdu = i == null ? null : i.getByteArrayExtra("pdu");
        SmsMessage m = pdu == null ? null : SmsMessage.createFromPdu(pdu, i.getStringExtra("format"));
        // Android's own word where the network's report is not with it (17, for a text that went over the internet).
        int status = m != null ? m.getStatus() : result == Activity.RESULT_OK ? Telephony.Sms.STATUS_COMPLETE : Telephony.Sms.STATUS_FAILED;
        long row;
        String its;
        boolean there;
        synchronized (this) {
            if (known.get(g.cid) != g || !g.report(part, status)) return;
            journal.write(g);
            row = g.row;
            its = g.is();
            there = g.state().equals(Going.DELIVERED);
        }
        say(g);
        try {
            if (row > 0) marks.report(row, its, there);
        } catch (IOException | Refused e) {
            // The phone's own app shows it as sent, then.
        }
    }

    /** Android writes a text down once it went or failed, and says where with its last part; 0: it did not say. */
    private static long row(Intent i) {
        String uri = i == null ? null : i.getStringExtra("uri");
        try {
            return uri == null ? 0 : Long.parseLong(uri.substring(uri.lastIndexOf('/') + 1));
        } catch (NumberFormatException e) {
            return 0;
        }
    }

    private boolean readable(long row) {
        boolean[] there = new boolean[1];
        try {
            store.rows(Uri.withAppendedPath(Store.SMS, String.valueOf(row)), new String[]{"_id"}, null, null, null, r -> there[0] = true);
            return there[0];
        } catch (IOException e) {
            return !store.hides();
        }
    }

    /**
     * What became of these of the guest's texts, for one that lost the
     * connection while they were on their way: the fields of an answer, and
     * whether {@link #delete} would take the text off the phone. Nothing is
     * sent, and one that nobody knows is not in it.
     */
    synchronized JSONArray fate(JSONArray cids) throws JSONException {
        changed();
        JSONArray a = new JSONArray();
        for (int i = 0; i < cids.length() && i < FATES_MOST; i++) {
            Going g = known.get(cids.optString(i));
            if (g != null) a.put(answer(g).put("cid", g.cid).put("onPhone", g.row > 0));
        }
        return a;
    }

    private JSONObject answer(Going g) throws JSONException {
        return new JSONObject().put("thread", thread(g)).put("segments", g.segments).put("message", key(g)).put("state", g.state()).put("why", Msg.or(g.why()));
    }

    private void say(Going g) {
        try {
            tell.accept(new JSONObject().put("t", "state").put("cid", g.cid).put("id", key(g)).put("thread", thread(g))
                    .put("state", g.state()).put("why", Msg.or(g.why())));
        } catch (JSONException e) {
            throw new IllegalStateException(e);
        }
    }

    private static Object thread(Going g) {
        return g.thread > 0 ? g.thread : JSONObject.NULL;
    }

    /** With the id of a row that cannot be read the guest would look for it in vain, and take the text for gone. */
    private static Object key(Going g) {
        return g.row > 0 && !g.hidden ? "s" + g.row : JSONObject.NULL;
    }

    // ── texts that say nothing ──

    /** Looks in {@code ms} whether {@code g} is still silent. */
    private void listen(Going g, long ms) {
        later.removeCallbacksAndMessages(g);
        later.postDelayed(() -> silent(g), g, ms);
    }

    private void silent(Going g) {
        boolean other;
        synchronized (this) {
            Long since = out.get(g);
            if (since == null || g.over()) return;
            long silent = now() - since;
            // It stays among those with an answer to come: Android has it, and the answer counts whenever it comes.
            if (silent >= GIVE_UP_MS) {
                other = g.end(Going.FAILED, Going.UNKNOWN);
            } else {
                other = silent >= ASKING_MS && g.asking();
                listen(g, GIVE_UP_MS - silent);
            }
            // Asking is written down as well: whoever takes the phone off its cable to look at it may end this helper.
            if (other) journal.write(g);
        }
        if (other) say(g);
    }

    // ── texts whose answer will not come ──

    /** The process that sends the phone's texts: when it goes, so do its answers for those it had. */
    private void watchPhone() {
        try {
            IBinder b = (IBinder) Refl.callStatic(Refl.cls("android.os.ServiceManager"), "getService", new Class<?>[]{String.class}, "isms");
            if (b == null || b.equals(phone)) return;
            b.linkToDeath(this::phoneWent, 0);
            phone = b;
        } catch (Exception e) {
            // Gone this moment: the hand-over says so.
        }
    }

    private void phoneWent() {
        synchronized (this) {
            phone = null;
            for (Going g : new ArrayList<>(out.keySet())) miss(g);
        }
        changed();
    }

    /**
     * Looked for whenever the phone's texts change or somebody asks, and a
     * last time when it is given up, five minutes after it was handed over.
     */
    private void miss(Going g) {
        out.remove(g);
        missing.put(g, now());
        long left = GIVE_UP_MS - (System.currentTimeMillis() - g.handed);
        later.postDelayed(this::changed, Math.max(0, Math.min(GIVE_UP_MS, left)) + 1000);
    }

    /** The phone's texts changed, or time went by, or somebody asks: what is known now of the missing ones is said. */
    void changed() {
        List<Going> over;
        synchronized (this) {
            if (missing.isEmpty()) return;
            over = look();
            // The clock may have been put back since the last look was set: there is always another, as long as one is missing.
            later.removeCallbacks(lookAgain);
            if (!missing.isEmpty()) later.postDelayed(lookAgain, LOOK_AGAIN_MS);
        }
        for (Going g : over) say(g);
    }

    /** Those of the missing whose fate is known now. */
    private List<Going> look() {
        List<Going> over = new ArrayList<>();
        for (Map.Entry<Going, Long> e : new ArrayList<>(missing.entrySet())) {
            Going g = e.getKey();
            boolean other = found(g);
            if (!other) {
                if (System.currentTimeMillis() - g.handed <= GIVE_UP_MS && now() - e.getValue() <= GIVE_UP_MS) continue;
                other = g.end(Going.FAILED, Going.UNKNOWN);
            }
            missing.remove(g);
            if (!other) continue;
            keep(g);
            journal.write(g);
            over.add(g);
        }
        return over;
    }

    /**
     * Whether {@code g} is among the phone's sent texts by now: in its
     * conversation, since it was handed over, by its mark. When those cannot
     * be read it is not, this time.
     */
    private boolean found(Going g) {
        boolean[] there = new boolean[1];
        try {
            store.rows(Store.SMS, store.some(Store.SMS, "_id", "body", "status", "date"),
                    "type=2 AND thread_id=" + g.thread + " AND date>=" + (g.handed - Going.SLACK_MS), null, "date ASC, _id ASC", r -> {
                        long row = r.number("_id", 0), when = r.number("date", 0);
                        String words = r.text("body");
                        if (there[0] || Going.mark(g.cid, words) != g.mark || taken(row, when, g.thread, words, g)) return;
                        g.at(row, when);
                        g.end(Going.ofRow(r.number("status", -1)), null);
                        there[0] = true;
                    });
        } catch (IOException e) {
            LinkShell.log("no look for a text: " + LinkShell.kind(e));
        }
        return there[0];
    }

    /**
     * Whether this row of the phone's is one of the guest's texts, and not
     * {@code g}. Or may be one: the phone writes a text down a moment before
     * it says which row is the text's, so whatever still waits for that, with
     * the same words in the same conversation, comes first.
     */
    private boolean taken(long row, long when, long thread, String words, Going g) {
        Going other = rows.get(row);
        if (other != null && other != g && other.is(when)) return true;
        for (Going o : out.keySet()) {
            if (o.row == 0 && o.thread == thread && when >= o.handed - Going.SLACK_MS && Going.mark(o.cid, words) == o.mark) return true;
        }
        return false;
    }

    /**
     * One the guest asked for before, and nobody here knows. Null: it never
     * went. The journal goes back that far, so whatever has its words among
     * the phone's sent texts is another one.
     *
     * <p>From before the journal, it went if it is one of those, and is known
     * from now on. If it is not, nobody can say: Android writes a text down
     * only once it has gone, and one that somebody has to say yes to at the
     * phone waits there for as long as that takes; and Android 17 does not
     * show it at all.
     */
    private Going earlier(String cid, String to, String text, long at) throws Refused {
        if (journal.goesBackTo(at, System.currentTimeMillis())) return null;
        Going g;
        try {
            g = find(cid, to, text, at);
        } catch (IOException e) {
            throw new Refused("internal", "the sent texts cannot be read: " + LinkShell.kind(e));
        }
        if (g == null) throw new Refused("internal", "from before the journal, and not among the sent texts");
        keep(g);
        journal.write(g);
        return g;
    }

    /** The same words to the same number among the phone's sent texts since then, and none that is known to be another. */
    private Going find(String cid, String to, String text, long at) throws IOException {
        Going[] found = new Going[1];
        store.rows(Store.SMS, store.some(Store.SMS, "_id", "thread_id", "address", "status", "date"),
                "type=2 AND date>=" + (at - Going.SLACK_MS) + " AND body=?", new String[]{text}, "date ASC, _id ASC", r -> {
                    long row = r.number("_id", 0), when = r.number("date", 0);
                    long thread = r.number("thread_id", 0);
                    if (found[0] != null || taken(row, when, thread, text, null) || !Numbers.same(r.text("address"), to)) return;
                    found[0] = Going.known(cid, thread, 1, when, Going.mark(cid, text), Going.ofRow(r.number("status", -1)), null);
                    found[0].at(row, when);
                });
        return found[0];
    }

    // ── Android's answers, straight to this process ──

    private interface Answer {
        void got(int result, Intent intent);
    }

    private static PendingIntent direct(Answer to) {
        Binder b = new Binder() {
            @Override
            protected boolean onTransact(int code, Parcel data, Parcel reply, int flags) throws RemoteException {
                // IIntentSender.send(int code, Intent intent, …): the only call there is, and one way.
                if (code != IBinder.FIRST_CALL_TRANSACTION) return super.onTransact(code, data, reply, flags);
                data.enforceInterface("android.content.IIntentSender");
                int result = data.readInt();
                Intent i = data.readInt() != 0 ? Intent.CREATOR.createFromParcel(data) : null;
                try {
                    to.got(result, i);
                } catch (RuntimeException e) {
                    LinkShell.log("an answer from Android could not be read: " + e.getClass().getSimpleName());
                }
                return true;
            }
        };
        b.attachInterface(null, "android.content.IIntentSender");
        try {
            Object sender = Refl.callStatic(Refl.cls("android.content.IIntentSender$Stub"), "asInterface", new Class<?>[]{IBinder.class}, b);
            return (PendingIntent) Refl.make(PendingIntent.class, new Class<?>[]{Refl.cls("android.content.IIntentSender")}, sender);
        } catch (Exception e) {
            throw new IllegalStateException(e);
        }
    }
}
