package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import android.net.Uri;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.io.IOException;
import java.util.ArrayList;
import java.util.Collection;
import java.util.Collections;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.Future;

/**
 * The phone's texts as conversations and messages.
 *
 * <p>A conversation's line is made from its own rows, not from Android's table
 * of conversations: that one carries the time a row was written instead of the
 * text's own, counts drafts and failed texts only the texting app may see, and
 * differs from maker to maker. Only who a conversation is with comes from it.
 */
final class Texts {

    private static final Uri THREADS = Uri.parse("content://mms-sms/conversations?simple=true");
    private static final Uri ADDRESSES = Uri.parse("content://mms-sms/canonical-addresses");
    /** The newest text of every conversation, and how many it has: one question, grouped by the phone. */
    private static final Uri NEWEST = Uri.parse("content://sms/conversations");
    static final int RECEIVED = 1;
    /** A page ends early rather than become a line too long for the wire. */
    private static final int PAGE_BYTES = 1_400_000;
    /** Of a conversation's newest message its line shows the beginning. */
    private static final int LINE_LETTERS = 300;

    /** One conversation in numbers: enough to order them, and to see that something in one changed. */
    static final class Line {
        final long thread;
        long when;
        /** Its newest text and picture message, 0: none. */
        long sms, mms;
        long smsWhen;
        /** The network's report about its newest text. */
        long status;
        int count, unread;

        Line(long thread) {
            this.thread = thread;
        }

        /** Whether it is something else than {@code before} (null: there was none) and these new messages of its own, which are told one by one. */
        boolean other(Line before, List<Msg> told) {
            int more = 0, moreUnread = 0;
            for (Msg m : told) {
                if (m.thread != thread) continue;
                more++;
                if (!m.read) moreUnread++;
            }
            if (before == null) return count != more || unread != moreUnread;
            if (count != before.count + more || unread != before.unread + moreUnread) return true;
            return more == 0 && (when != before.when || sms != before.sms || mms != before.mms || status != before.status);
        }

        boolean newestIsPicture() {
            return mms > 0 && (sms == 0 || when > smsWhen);
        }
    }

    /** All there is at one moment, in numbers. */
    static final class Index {
        final Map<Long, Line> lines = new HashMap<>();
        /** The highest ids of texts and of picture messages. */
        long texts, pictures;

        int unread() {
            int n = 0;
            for (Line l : lines.values()) n += l.unread;
            return n;
        }

        /** The time of the newest text there is. */
        long newestText() {
            long t = 0;
            for (Line l : lines.values()) t = Math.max(t, l.smsWhen);
            return t;
        }

        private Line line(long thread) {
            return lines.computeIfAbsent(thread, Line::new);
        }
    }

    private final Store store;
    private final People people;
    private final Sender sender;
    private final Mms mms;
    private final Pictures pictures;
    private final Map<Long, String> addresses = new HashMap<>();
    private final Map<Long, List<Long>> recipients = new HashMap<>();
    private final Set<Long> gone = new HashSet<>();
    private volatile boolean forget;

    Texts(Store store, People people, Sender sender, Pictures pictures) {
        this.store = store;
        this.people = people;
        this.sender = sender;
        this.mms = new Mms(store);
        this.pictures = pictures;
    }

    /** What was remembered by an id is asked again: after the phone's texts were cleared the same id is somebody else's. */
    void forget() {
        // Not here: whoever is reading them now may wait for the thread that brings this news.
        forget = true;
        mms.forget();
        pictures.forget();
    }

    /** This conversation is gone. In a store that is made anew the numbers begin again, and the next one with this is somebody else's. */
    void forget(long thread) {
        synchronized (gone) {
            gone.add(thread);
        }
    }

    // ── conversations ──

    /** Every conversation that has something in it: four questions at once, and none of them reads a word. */
    Index index() throws IOException {
        // "x AS x": the phone's own list of columns for this question has three, and lets others through written so.
        String[] newest = {"thread_id AS thread_id", "_id AS _id", "date AS date", "status AS status", "msg_count"};
        Future<List<long[]>> texts = numbers(NEWEST, newest, null, null, "thread_id", "_id", "date", "status", "msg_count");
        Future<List<long[]>> unread = numbers(Store.SMS, new String[]{"thread_id"}, "read=0 AND type=" + RECEIVED, null, "thread_id");
        Future<List<long[]>> last = numbers(Store.SMS, new String[]{"_id"}, null, "_id DESC LIMIT 1", "_id");
        Index all = new Index();
        for (long[] m : mms.index()) {
            Line l = all.line(m[1]);
            if (l.mms == 0) {
                // They come newest first.
                l.mms = m[0];
                l.when = m[2] * 1000;
            }
            l.count++;
            if (m[3] == 0 && m[4] == RECEIVED) l.unread++;
            all.pictures = Math.max(all.pictures, m[0]);
        }
        for (long[] t : Store.of(texts)) {
            Line l = all.line(t[0]);
            // Two texts of the same moment are both the newest: the later one is, and they count once.
            if (l.sms == 0) l.count += (int) t[4];
            if (t[1] > l.sms) {
                l.sms = t[1];
                l.status = t[3];
            }
            l.smsWhen = t[2];
            l.when = Math.max(l.when, t[2]);
        }
        for (long[] t : Store.of(unread)) all.line(t[0]).unread++;
        for (long[] t : Store.of(last)) all.texts = t[0];
        return all;
    }

    /** A question about numbers alone, asked beside others. */
    private Future<List<long[]>> numbers(Uri uri, String[] projection, String where, String sort, String... names) {
        return store.ask(() -> {
            List<long[]> l = new ArrayList<>();
            store.rows(uri, projection, where, null, sort, r -> {
                long[] n = new long[names.length];
                for (int i = 0; i < n.length; i++) n[i] = r.number(names[i], -1);
                l.add(n);
            });
            return l;
        });
    }

    JSONObject threads(int limit, long before) throws IOException, JSONException {
        List<Line> lines = new ArrayList<>();
        for (Line l : index().lines.values()) if (l.when > 0 && (before <= 0 || l.when < before)) lines.add(l);
        lines.sort((a, b) -> a.when != b.when ? Long.compare(b.when, a.when) : Long.compare(b.thread, a.thread));
        int n = Math.min(limit, lines.size());
        // The next page is asked for by this one's last moment alone, and good wishes to everybody have one moment: they stay together.
        while (n > 0 && n < lines.size() && lines.get(n).when == lines.get(n - 1).when) n++;
        JSONArray page = lines(lines.subList(0, n));
        return new JSONObject().put("threads", page).put("more", page.length() < lines.size());
    }

    /** One conversation's line, or none when it is gone. */
    JSONObject thread(long thread) throws IOException, JSONException {
        Line l = index().lines.get(thread);
        return new JSONObject().put("threads", l == null ? new JSONArray() : lines(Collections.singletonList(l))).put("more", false);
    }

    /** T of the wire for each, with its newest message's words. */
    JSONArray lines(List<Line> lines) throws IOException, JSONException {
        List<Long> texts = new ArrayList<>(), pictures = new ArrayList<>();
        for (Line l : lines) {
            if (l.newestIsPicture()) pictures.add(l.mms);
            else texts.add(l.sms);
        }
        Future<List<Msg>> some = store.ask(() -> texts.isEmpty() ? new ArrayList<>() : sms("_id IN (" + join(texts) + ")", null, null));
        // Names and numbers are read now, so that they are there by the time the words are.
        Future<Object> names = store.ask(people::read);
        if (!lines.isEmpty()) who(lines.get(0).thread);
        Map<Long, Msg> newest = new HashMap<>();
        if (!pictures.isEmpty()) for (Msg m : mms.find("_id IN (" + join(pictures) + ")", null, null)) newest.put(m.thread, m);
        for (Msg m : Store.of(some)) newest.put(m.thread, m);
        Store.of(names);
        return page(lines.size(), i -> {
            Line l = lines.get(i);
            // Gone since: that is told as a change of its own. Until then the conversation is there, without words.
            Msg m = newest.get(l.thread);
            return json(l, m != null ? m : new Msg(l.newestIsPicture(), l.newestIsPicture() ? l.mms : l.sms));
        });
    }

    private interface Each {
        JSONObject json(int i) throws IOException, JSONException;
    }

    /** {@code n} things as far as they fit a line, one at least: a page of none would be the last. */
    private static JSONArray page(int n, Each of) throws IOException, JSONException {
        JSONArray a = new JSONArray();
        for (int i = 0, bytes = 0; i < n; i++) {
            JSONObject o = of.json(i);
            bytes += Wire.line(o).length;
            if (bytes > PAGE_BYTES && i > 0) break;
            a.put(o);
        }
        return a;
    }

    private JSONObject json(Line l, Msg m) throws IOException, JSONException {
        List<String> who = who(l.thread);
        boolean group = who.size() > 1, number = who.size() == 1 && Numbers.isNumber(who.get(0));
        return new JSONObject().put("id", l.thread).put("people", people.json(who)).put("when", l.when).put("last", m.key())
                .put("text", Msg.beginning(m.text.isEmpty() && m.subject != null ? m.subject : m.text, LINE_LETTERS)).put("mine", m.mine)
                .put("unread", l.unread).put("count", l.count).put("attach", Msg.or(m.attach()))
                .put("reply", number).put("why", number ? JSONObject.NULL : group ? "group" : "sender")
                .put("sub", m.sub).put("state", m.state).put("stateWhy", Msg.or(m.why));
    }

    // ── who a conversation is with ──

    /** The numbers (or names of senders) of a conversation. */
    List<String> who(long thread) throws IOException {
        synchronized (recipients) {
            if (forget) {
                forget = false;
                recipients.clear();
                addresses.clear();
            }
            synchronized (gone) {
                recipients.keySet().removeAll(gone);
                gone.clear();
            }
            List<Long> ids = recipients.get(thread);
            if (ids == null || !addresses.keySet().containsAll(ids)) {
                readWho();
                // One the phone has no answer for is not asked about again and again.
                ids = recipients.computeIfAbsent(thread, t -> new ArrayList<>());
                for (long id : ids) addresses.putIfAbsent(id, "");
            }
            List<String> out = new ArrayList<>();
            for (long id : ids) if (!addresses.get(id).isEmpty()) out.add(addresses.get(id));
            return out;
        }
    }

    private void readWho() throws IOException {
        Future<Map<Long, List<Long>>> of = store.ask(() -> {
            Map<Long, List<Long>> all = new HashMap<>();
            store.rows(THREADS, new String[]{"_id", "recipient_ids"}, null, null, null, r -> all.put(r.number("_id", 0), numbers(r.text("recipient_ids"))));
            return all;
        });
        // One that cannot be read is nobody's number, and the others keep theirs.
        store.each(ADDRESSES, null, null, null, (where, args, sort) -> {
            store.rows(ADDRESSES, null, where, args, sort, r -> addresses.put(r.number("_id", 0), String.valueOf(r.text("address")).trim()));
            return Collections.emptyList();
        }, (where, args, sort) -> Collections.emptyList());
        recipients.putAll(Store.of(of));
    }

    /** "3 17"; none for a row that has something else there, as a maker's own conversations may. */
    private static List<Long> numbers(String s) {
        List<Long> l = new ArrayList<>();
        try {
            if (s != null && !s.trim().isEmpty()) for (String n : s.trim().split("\\s+")) l.add(Long.parseLong(n));
        } catch (NumberFormatException e) {
            l.clear();
        }
        return l;
    }

    // ── messages ──

    /** A page of a conversation, the oldest first, and where the one before it begins. */
    JSONObject messages(long thread, int limit, Place before) throws IOException, JSONException {
        String in = "thread_id=" + thread;
        // One more than asked, to know whether there is more.
        String newest = "date DESC, _id DESC LIMIT " + (limit + 1);
        Future<List<Msg>> pictures = store.ask(() -> mms.find(before == null ? in : in + " AND " + before.pictures(), null, newest));
        List<Msg> l = sms(before == null ? in : in + " AND " + before.texts(), null, newest);
        l.addAll(Store.of(pictures));
        l.sort((a, b) -> Msg.order(b, a));
        List<Msg> asked = l.size() > limit ? l.subList(0, limit) : l;
        more(asked);
        JSONArray page = page(asked.size(), i -> asked.get(i).json(people)), a = new JSONArray();
        int n = page.length();
        for (int i = n - 1; i >= 0; i--) a.put(page.get(i));
        return new JSONObject().put("messages", a).put("more", n < l.size())
                .put("cursor", n == 0 ? JSONObject.NULL : Place.before(asked.get(n - 1)).toString());
    }

    /** What picture messages do not say in their own rows: how big the pictures are, and who of a group wrote each. */
    private void more(List<Msg> l) throws IOException {
        List<Msg> asked = new ArrayList<>();
        for (Msg m : l) if (m.picture && !m.mine && who(m.thread).size() > 1) asked.add(m);
        mms.senders(asked);
        pictures.measure(l);
    }

    /** What came in, by {@code texts} and {@code pictures} (selections), the oldest first; of too many the newest. */
    List<Msg> arrived(String texts, String pictures, int most) throws IOException {
        String newest = "_id DESC LIMIT " + most;
        Future<List<Msg>> p = store.ask(() -> mms.find("msg_box=" + RECEIVED + " AND (" + pictures + ")", null, newest));
        List<Msg> l = sms("type=" + RECEIVED + " AND (" + texts + ")", null, newest);
        l.addAll(Store.of(p));
        l.sort(Msg::order);
        if (l.size() > most) l = l.subList(l.size() - most, l.size());
        more(l);
        return l;
    }

    /** The newest message somebody wrote in it. */
    Msg lastReceived(long thread) throws IOException {
        String newest = "date DESC, _id DESC LIMIT 1";
        List<Msg> l = sms("thread_id=" + thread + " AND type=" + RECEIVED, null, newest);
        l.addAll(mms.find("thread_id=" + thread + " AND msg_box=" + RECEIVED, null, newest));
        return l.isEmpty() ? null : Collections.max(l, Msg::order);
    }

    /** Messages with these words in them ({@link Search}), the newest first, each with who it is from or to. */
    JSONObject search(String words, int limit) throws IOException, JSONException {
        Search typed = new Search(words);
        if (typed.empty()) return new JSONObject().put("messages", new JSONArray());
        Future<List<Msg>> pictures = store.ask(() -> mms.search(typed, limit));
        List<Long> ids = typed.rows(store, Store.SMS, null, "date DESC, _id DESC", "_id", "body", limit);
        List<Msg> l = ids.isEmpty() ? new ArrayList<>() : sms("_id IN (" + join(ids) + ")", null, null);
        l.addAll(Store.of(pictures));
        l.sort((a, b) -> Msg.order(b, a));
        List<Msg> found = l.size() > limit ? l.subList(0, limit) : l;
        more(found);
        return new JSONObject().put("messages", page(found.size(), i -> found.get(i).json(people).put("people", people.json(who(found.get(i).thread)))));
    }

    /** The texts a selection finds. */
    List<Msg> sms(String where, String[] args, String sort) throws IOException {
        return store.each(Store.SMS, where, args, sort, (w, a, s) -> rows(true, w, a, s), (w, a, s) -> rows(false, w, a, s));
    }

    private List<Msg> rows(boolean words, String where, String[] args, String sort) throws IOException {
        String[] want = words ? store.some(Store.SMS, "_id", "thread_id", "date", "date_sent", "type", "status", "read", "sub_id", "body", "subject")
                : store.some(Store.SMS, "_id", "thread_id", "date", "date_sent", "type", "status", "read", "sub_id");
        List<Msg> out = new ArrayList<>();
        store.rows(Store.SMS, want, where, args, sort, r -> {
            Msg m = new Msg(false, r.number("_id", 0));
            m.thread = r.number("thread_id", 0);
            m.when = r.number("date", 0);
            m.sentWhen = r.number("date_sent", 0);
            m.mine = r.number("type", RECEIVED) != RECEIVED;
            m.read = m.mine || r.number("read", 1) != 0;
            String body = r.text("body"), subject = r.text("subject");
            m.text = !words ? Msg.CUT : body == null ? "" : body;
            m.subject = subject == null || subject.isEmpty() ? null : subject;
            m.sub = (int) r.number("sub_id", -1);
            if (m.mine) {
                m.state = Going.ofRow(r.number("status", -1));
                sender.knows(m);
            }
            out.add(m);
        });
        return out;
    }

    static String join(Collection<Long> ids) {
        StringBuilder b = new StringBuilder();
        for (long i : ids) b.append(b.length() == 0 ? "" : ",").append(i);
        return b.toString();
    }
}
