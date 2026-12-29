package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import android.net.Uri;

import java.io.IOException;
import java.nio.charset.Charset;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.concurrent.Future;

/**
 * Picture messages: a table of messages, one of their parts (words, pictures,
 * files) and one of who wrote and got each. They count time in seconds.
 */
final class Mms {

    static final Uri PARTS = Uri.parse("content://mms/part");
    /** Those that hold something: received ones that were fetched, and sent ones. */
    private static final String REAL = "m_type IN (128,132)";
    /** The kind of address that says who wrote it, and what Android puts there until the network has said it. */
    private static final int FROM = 137;
    private static final String NOBODY = "insert-address-token";
    private static final int UTF_8 = 106;
    private static final int SENDERS_MOST = 2000;

    private final Store store;
    /** Who wrote which one never changes. */
    private final Map<Long, String> senders = new LinkedHashMap<Long, String>() {
        @Override
        protected boolean removeEldestEntry(Map.Entry<Long, String> eldest) {
            return size() > SENDERS_MOST;
        }
    };

    Mms(Store store) {
        this.store = store;
    }

    void forget() {
        synchronized (senders) {
            senders.clear();
        }
    }

    /** All of them in numbers, the newest first: id, conversation, time, read, box. */
    List<long[]> index() throws IOException {
        List<long[]> all = new ArrayList<>();
        store.rows(Store.MMS, new String[]{"_id", "thread_id", "date", "read", "msg_box"}, REAL, null, "date DESC, _id DESC", r -> all.add(new long[]{
                r.number("_id", 0), r.number("thread_id", 0), r.number("date", 0), r.number("read", 1), r.number("msg_box", 1)}));
        return all;
    }

    /** The messages a selection finds, with their parts. */
    List<Msg> find(String where, String[] args, String sort) throws IOException {
        return store.each(Store.MMS, REAL + " AND " + where, args, sort, (w, a, s) -> rows(true, w, a, s), (w, a, s) -> rows(false, w, a, s));
    }

    private List<Msg> rows(boolean words, String where, String[] args, String sort) throws IOException {
        List<Msg> out = new ArrayList<>();
        Map<Long, Msg> byId = new HashMap<>();
        String[] want = words ? store.some(Store.MMS, "_id", "thread_id", "date", "date_sent", "msg_box", "read", "sub_id", "sub", "sub_cs")
                : store.some(Store.MMS, "_id", "thread_id", "date", "date_sent", "msg_box", "read", "sub_id");
        store.rows(Store.MMS, want, where, args, sort, r -> {
            Msg m = new Msg(true, r.number("_id", 0));
            m.thread = r.number("thread_id", 0);
            m.when = r.number("date", 0) * 1000;
            m.sentWhen = r.number("date_sent", 0) * 1000;
            m.mine = r.number("msg_box", 1) != 1;
            m.state = m.mine ? Going.SENT : m.state;
            m.read = m.mine || r.number("read", 1) != 0;
            m.subject = words(r.text("sub"), (int) r.number("sub_cs", UTF_8));
            m.sub = (int) r.number("sub_id", -1);
            if (!words) m.text = Msg.CUT;
            out.add(m);
            byId.put(m.id, m);
        });
        if (words && !out.isEmpty()) parts(byId);
        return out;
    }

    private void parts(Map<Long, Msg> byId) throws IOException {
        String[] want = store.some(PARTS, "_id", "mid", "ct", "name", "fn", "cl", "text", "seq");
        store.rows(PARTS, want, "mid IN (" + Texts.join(byId.keySet()) + ")", null, "mid, seq, _id", r -> {
            Msg m = byId.get(r.number("mid", 0));
            String type = r.text("ct"), words = r.text("text");
            // The order things are shown in is a part of its own, and nothing to see.
            if (m == null || type == null || type.equalsIgnoreCase("application/smil")) return;
            if (type.equalsIgnoreCase("text/plain") && words != null) {
                if (!words.isEmpty() && m.text.length() <= Msg.WORDS_MOST) m.text = m.text.isEmpty() ? words : m.text + "\n" + words;
                return;
            }
            if (m.parts.size() == Msg.PARTS_MOST) return;
            Msg.Part p = new Msg.Part();
            p.id = r.number("_id", 0);
            p.type = type.toLowerCase(Locale.ROOT);
            p.name = first(r.text("name"), r.text("fn"), r.text("cl"));
            m.parts.add(p);
        });
    }

    /** Those with these words in one of their parts, the newest first. */
    List<Msg> search(Search typed, int limit) throws IOException {
        List<Long> ids = typed.rows(store, PARTS, "ct='text/plain'", "mid DESC", "mid", "text", limit);
        return ids.isEmpty() ? new ArrayList<>() : find("_id IN (" + Texts.join(ids) + ")", null, "date DESC, _id DESC");
    }

    /** Who wrote each of {@code l}; one the phone does not say stays without. */
    void senders(List<Msg> l) {
        Map<Msg, Future<String>> asked = new HashMap<>();
        for (Msg m : l) {
            synchronized (senders) {
                m.from = senders.get(m.id);
            }
            if (m.from == null) asked.put(m, store.ask(() -> sender(m.id)));
        }
        for (Map.Entry<Msg, Future<String>> e : asked.entrySet()) {
            Msg m = e.getKey();
            try {
                m.from = Store.of(e.getValue());
            } catch (IOException | RuntimeException x) {
                continue;
            }
            if (m.from == null) continue;
            synchronized (senders) {
                senders.put(m.id, m.from);
            }
        }
    }

    private String sender(long id) throws IOException {
        String[] found = new String[1];
        store.rows(Uri.parse("content://mms/" + id + "/addr"), new String[]{"address"}, "type=" + FROM, null, null, r -> {
            String a = r.text("address");
            if (a != null && !a.isEmpty() && !a.equals(NOBODY)) found[0] = a;
        });
        return found[0];
    }

    static String first(String... some) {
        for (String s : some) if (s != null && !s.trim().isEmpty()) return s.trim();
        return null;
    }

    /** A subject as the table keeps it: the bytes of its own charset, each as one letter. */
    static String words(String raw, int charset) {
        if (raw == null || raw.isEmpty()) return null;
        // Some makers' stores have it as words already.
        for (int i = 0; i < raw.length(); i++) if (raw.charAt(i) > 0xff) return raw;
        Charset c = charset == 4 ? StandardCharsets.ISO_8859_1 : charset == 1015 ? StandardCharsets.UTF_16
                : charset == 1000 ? StandardCharsets.UTF_16BE : StandardCharsets.UTF_8;
        return new String(raw.getBytes(StandardCharsets.ISO_8859_1), c);
    }
}
