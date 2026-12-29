package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.io.IOException;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;

/**
 * What is new since the last look: every text that came in is said once, any
 * other change by the name of its conversation.
 *
 * <p>The id of a text does not tell on its own: Android gives that of the
 * newest one out again once it is deleted. So a text is new by its id or by
 * its time, whichever says so.
 *
 * <p>The monitor is held while the phone is looked at and what was found is
 * said, and also while a connection that just said hello is told what it
 * missed: so each text reaches each connection one time, by the one or by the
 * other.
 */
final class News {

    /** One of a day ago with a new id was put back from a backup: a change, and no news. */
    private static final long OLD_MS = 24 * 3600_000L;
    /** A picture message has the time it was sent, and waits for the phone to be on again: unread, it may be older. */
    private static final long OLD_PICTURE_MS = 14 * OLD_MS;
    /** So many are said one by one; of more, the newest. */
    private static final int MOST = 100;
    /** So many changed conversations are named; more, and all are to be read again. */
    private static final int NAMED_MOST = 10;
    /** A picture message is written in pieces. This long nothing is said about it. */
    private static final long HALF_MS = 4000;

    private final Texts texts;
    private final People people;
    private final Consumer<JSONObject> tell;
    private Texts.Index last = new Texts.Index();
    /** Picture messages that were half written at the last look, and until when that is waited for in silence; 0: it was said that something changed. */
    private Map<Long, Long> half = new HashMap<>();
    /** The conversations of those waited for, as they were when the last word was said about them. */
    private Map<Long, Texts.Line> quiet = new HashMap<>();

    News(Texts texts, People people, Consumer<JSONObject> tell) {
        this.texts = texts;
        this.people = people;
        this.tell = tell;
    }

    /** From here on: what is there now is no news. */
    synchronized void begin() throws IOException {
        last = texts.index();
        half.clear();
        quiet.clear();
    }

    /** Where the phone's texts end now: given back as {@code since} with the next hello. */
    synchronized JSONObject last() throws JSONException {
        return new JSONObject().put("s", last.texts).put("m", last.pictures).put("t", last.newestText());
    }

    synchronized int unread() {
        return last.unread();
    }

    /** Something is half written: a look is wanted soon, without a notice. */
    synchronized boolean waits() {
        for (long until : half.values()) if (until > 0) return true;
        return false;
    }

    /** Looks, and says what is new. When the phone does not answer nothing is said and nothing forgotten: the next look has it all. */
    synchronized void look() throws IOException, JSONException {
        Texts.Index was = last, now = texts.index();
        long clock = System.currentTimeMillis();
        boolean later = now.newestText() > was.newestText();
        // Numbers are given out again, by a store that was made anew it may be. Then who is who is, too.
        if (later && now.texts <= was.texts || now.pictures < was.pictures) texts.forget();
        List<Msg> came = new ArrayList<>();
        if (now.texts > was.texts || later || now.pictures > was.pictures || !half.isEmpty()) {
            // Up to where the numbers end: what comes in between the two questions is the next look's, and is not told twice.
            came = texts.arrived(seen(now) + " AND (_id>" + was.texts + " AND date>" + (clock - OLD_MS) + " OR _id<=" + was.texts + " AND date>" + was.newestText() + ")",
                    "_id<=" + now.pictures + " AND (_id>" + was.pictures + " AND (date>" + (clock - OLD_MS) / 1000 + " OR read=0 AND date>" + (clock - OLD_PICTURE_MS) / 1000 + ")"
                            + (half.isEmpty() ? "" : " OR _id IN (" + Texts.join(half.keySet()) + ")") + ")", MOST + 1);
        }
        boolean many = came.size() > MOST;
        if (many) came = came.subList(1, came.size());
        Map<Long, Long> still = new HashMap<>();
        Set<Long> changed = new LinkedHashSet<>(), silent = new HashSet<>();
        // Those a conversation has more than when it was last spoken of are fewer than those that are news.
        List<Msg> whole = new ArrayList<>(), more = new ArrayList<>();
        for (Msg m : came) {
            long until = m.picture ? half.getOrDefault(m.id, now() + HALF_MS) : 1;
            if (!half(m)) {
                whole.add(m);
                if (until > 0) more.add(m);
            } else if (until > now()) {
                still.put(m.id, until);
                silent.add(m.thread);
            } else if (empty(m)) {
                // No news without a word or a picture in it. It is told when it has one, however long that takes.
                still.put(m.id, 0L);
                if (until > 0) changed.add(m.thread);
            } else {
                whole.add(m);
                more.add(m);
            }
        }
        List<JSONObject> news = say(whole, now);
        Map<Long, Texts.Line> waited = new HashMap<>();
        for (Texts.Line l : now.lines.values()) {
            Texts.Line before = quiet.containsKey(l.thread) ? quiet.get(l.thread) : was.lines.get(l.thread);
            // Whoever reads it now gets half.
            if (silent.contains(l.thread)) waited.put(l.thread, before);
            else if (l.other(before, more)) changed.add(l.thread);
        }
        for (long t : was.lines.keySet()) {
            if (now.lines.containsKey(t)) continue;
            changed.add(t);
            texts.forget(t);
        }
        changed.removeAll(silent);
        for (JSONObject n : news) tell.accept(n);
        if (many || changed.size() > NAMED_MOST) tell.accept(new JSONObject().put("t", "changed"));
        else for (long t : changed) tell.accept(new JSONObject().put("t", "changed").put("thread", t));
        last = now;
        half = still;
        quiet = waited;
    }

    /** The texts that were there when {@code i} was made, whatever its two questions saw of one that came in that moment. */
    private static String seen(Texts.Index i) {
        return "_id<=" + i.texts + " AND date<=" + i.newestText();
    }

    /** Time that no setting of the clock changes. */
    private static long now() {
        return TimeUnit.NANOSECONDS.toMillis(System.nanoTime());
    }

    private static boolean empty(Msg m) {
        return m.text.isEmpty() && m.parts.isEmpty();
    }

    /** Nothing in it yet, or not yet who of a group wrote it. */
    private boolean half(Msg m) throws IOException {
        return m.picture && (empty(m) || m.from == null && texts.who(m.thread).size() > 1);
    }

    /**
     * What came in after a connection's {@code since} (an earlier {@link #last}),
     * the oldest first, as far as the last look saw: later ones the next look
     * says to all, and so it does with one that is still half written.
     */
    synchronized List<JSONObject> missed(JSONObject since) throws IOException, JSONException {
        long s = since.optLong("s"), m = since.optLong("m"), t = since.optLong("t");
        if (last.texts <= s && last.pictures <= m && (t <= 0 || last.newestText() <= t)) return new ArrayList<>();
        // A text from a time when the clock was ahead does not make all that came since old.
        long old = Math.min(t, System.currentTimeMillis()) - OLD_MS;
        List<Msg> came = texts.arrived(seen(last) + " AND (_id>" + s + (t <= 0 ? ")" : " AND date>" + old + " OR date>" + t + ")"),
                "_id>" + m + " AND _id<=" + last.pictures, MOST);
        List<Msg> whole = new ArrayList<>();
        for (Msg x : came) {
            if (half(x)) half.putIfAbsent(x.id, now() + HALF_MS);
            else if (!x.picture || !half.containsKey(x.id)) whole.add(x);
        }
        return say(whole, last);
    }

    /** The wire's {@code new} for each, with its conversation's line as it is in {@code now}; one that is gone again is no news. */
    private List<JSONObject> say(List<Msg> came, Texts.Index now) throws IOException, JSONException {
        List<JSONObject> out = new ArrayList<>();
        Map<Long, Texts.Line> lines = new LinkedHashMap<>();
        for (Msg m : came) if (now.lines.containsKey(m.thread)) lines.put(m.thread, now.lines.get(m.thread));
        if (lines.isEmpty()) return out;
        Map<Long, JSONObject> of = new HashMap<>();
        JSONArray t = texts.lines(new ArrayList<>(lines.values()));
        for (int i = 0; i < t.length(); i++) of.put(t.getJSONObject(i).getLong("id"), t.getJSONObject(i));
        for (Msg m : came) {
            if (of.containsKey(m.thread)) out.add(new JSONObject().put("t", "new").put("message", m.json(people)).put("thread", of.get(m.thread)));
        }
        return out;
    }
}
