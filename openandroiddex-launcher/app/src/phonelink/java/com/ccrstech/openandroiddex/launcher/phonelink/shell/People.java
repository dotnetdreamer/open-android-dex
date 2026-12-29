package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import android.content.res.Resources;
import android.net.Uri;
import android.provider.ContactsContract.CommonDataKinds.Phone;
import android.telephony.PhoneNumberUtils;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.io.IOException;
import java.text.Collator;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.function.Supplier;

/**
 * Who a number is: the address book, read once and kept until it changes. One
 * question for all of it takes about as long as Android's own look-up of two
 * numbers, and a list of conversations wants fifty.
 */
final class People {

    private static final Uri PHONES = Uri.parse("content://com.android.contacts/data/phones");
    private static final String[] WANT = {"contact_id", "lookup", "display_name", "data1", "data2", "data3", "data4", "photo_id", "photo_file_id", "starred"};

    /** One number of somebody's. */
    static final class Entry {
        long contact;
        String name, key, number, label, photo;
        /** With its country, "+31612…"; null where that cannot be said. */
        String full;
        boolean starred;

        private String all() {
            return contact + "\n" + name + "\n" + key + "\n" + number + "\n" + label + "\n" + photo + "\n" + starred;
        }
    }

    /** Of a group: whoever invites to one decides how many are in it. */
    private static final int MOST = 100;

    private final Store store;
    /** The country whose way of writing numbers the phone uses, "NL". */
    private final Supplier<String> region;
    /** By the end of their numbers ({@link Numbers#tail}); null: not read, or it could not be. */
    private Map<String, List<Entry>> book;
    /** Somebody wanted names, and may have got numbers without them. */
    private boolean wanted;

    People(Store store, Supplier<String> region) {
        this.store = store;
        this.region = region;
    }

    /**
     * Read it, if nobody wanted it yet. Tried once and not for every number of
     * a list: when it cannot be read, its provider is not there, and there is a
     * look as soon as that is back.
     */
    synchronized Void read() {
        if (!wanted) book = load();
        wanted = true;
        return null;
    }

    /** Android says it changed, or can be read again: read, and true when that shows; much that changes there is no name, number or photo. */
    boolean changed() {
        synchronized (this) {
            // Nobody has to be told.
            if (!wanted) return false;
        }
        Map<String, List<Entry>> now = load();
        synchronized (this) {
            if (now == null || !wanted) return false;
            boolean other = book == null || !all(book).equals(all(now));
            book = now;
            return other;
        }
    }

    synchronized void forget() {
        book = null;
        wanted = false;
    }

    private static List<String> all(Map<String, List<Entry>> book) {
        List<String> l = new ArrayList<>();
        for (List<Entry> some : book.values()) for (Entry e : some) l.add(e.all());
        l.sort(null);
        return l;
    }

    private Map<String, List<Entry>> load() {
        Map<String, List<Entry>> b = new HashMap<>();
        try {
            for (Entry e : store.each(PHONES, null, null, null, this::entries, (where, args, sort) -> List.of())) {
                List<Entry> same = b.computeIfAbsent(Numbers.tail(e.number), k -> new ArrayList<>());
                // Messengers write everybody's number into the address book once more.
                if (same.stream().noneMatch(o -> o.contact == e.contact && same(o, e.number, e.full))) same.add(e);
            }
        } catch (IOException | RuntimeException e) {
            LinkShell.log("no address book: " + LinkShell.kind(e));
            return null;
        }
        return b;
    }

    private List<Entry> entries(String where, String[] args, String sort) throws IOException {
        List<Entry> l = new ArrayList<>();
        Resources words = Resources.getSystem();
        store.rows(PHONES, WANT, where, args, sort, r -> {
            Entry e = new Entry();
            e.number = r.text("data1");
            if (e.number == null || e.number.isEmpty()) return;
            String full = r.text("data4");
            e.full = full == null || full.isEmpty() ? full(e.number) : full;
            e.contact = r.number("contact_id", 0);
            e.key = r.text("lookup");
            String name = r.text("display_name");
            e.name = name == null ? e.number : name;
            e.label = String.valueOf(Phone.getTypeLabel(words, (int) r.number("data2", Phone.TYPE_OTHER), r.text("data3")));
            // Its file changes with the picture, its row does not.
            long photo = r.number("photo_id", 0);
            e.photo = photo == 0 ? null : photo + "." + r.number("photo_file_id", 0);
            e.starred = r.number("starred", 0) != 0;
            l.add(e);
        });
        return l;
    }

    private synchronized List<Entry> with(String tail) {
        read();
        return book == null ? null : book.get(tail);
    }

    private Entry of(String number) {
        if (!Numbers.isNumber(number)) return null;
        List<Entry> some = with(Numbers.tail(number));
        if (some == null) return null;
        String full = full(number);
        for (Entry e : some) if (same(e, number, full)) return e;
        return null;
    }

    /** By their countries where both have one: 06 1234 in one's own country is not +49 6 1234. */
    private static boolean same(Entry e, String number, String full) {
        return e.full != null && full != null ? e.full.equals(full) : Numbers.same(e.number, number);
    }

    private String full(String number) {
        String d = Numbers.digits(number);
        return d.startsWith("+") ? d : PhoneNumberUtils.formatNumberToE164(number, region.get());
    }

    /** P of the wire. */
    JSONObject json(String number) throws JSONException {
        Entry e = of(number);
        return new JSONObject().put("number", Msg.name(number)).put("shown", Msg.or(shown(number))).put("name", Msg.or(e == null ? null : Msg.name(e.name)))
                .put("key", Msg.or(e == null ? null : e.key)).put("photo", Msg.or(e == null ? null : e.photo));
    }

    JSONArray json(List<String> numbers) throws JSONException {
        JSONArray a = new JSONArray();
        for (String n : numbers) if (a.length() < MOST) a.put(json(n));
        return a;
    }

    /** A number as people write it in the SIM's country; null for what is none. */
    private String shown(String number) {
        return Numbers.isNumber(number) ? PhoneNumberUtils.formatNumber(number, null, region.get()) : null;
    }

    // ── people to write to ──

    /**
     * By pieces of their name or their number: those with a word that begins
     * so first, then those with it anywhere. Without a piece the starred ones
     * first, then all by name.
     */
    JSONObject find(String piece, int limit) throws IOException, JSONException {
        Search typed = new Search(piece);
        Map<Long, List<Entry>> found = new LinkedHashMap<>();
        Map<Long, Integer> rank = new HashMap<>();
        List<Entry> all = new ArrayList<>();
        Map<String, List<Entry>> now;
        synchronized (this) {
            read();
            // Not kept: whoever got numbers without names is told by the look that finds them ({@link #changed}).
            now = book != null ? book : load();
        }
        // "Nobody of that name" would be a wrong answer.
        if (now == null) throw new IOException("no address book");
        for (List<Entry> l : now.values()) all.addAll(l);
        for (Entry e : all) found.computeIfAbsent(e.contact, k -> new ArrayList<>()).add(e);
        for (Map.Entry<Long, List<Entry>> p : found.entrySet()) rank.put(p.getKey(), rank(p.getValue(), typed, piece));
        List<List<Entry>> sorted = new ArrayList<>();
        for (Map.Entry<Long, List<Entry>> p : found.entrySet()) if (rank.get(p.getKey()) < NOT_IT) sorted.add(p.getValue());
        Collator by = Collator.getInstance();
        sorted.sort((a, b) -> {
            int r = Integer.compare(rank.get(a.get(0).contact), rank.get(b.get(0).contact));
            if (r == 0) r = Boolean.compare(b.get(0).starred, a.get(0).starred);
            return r != 0 ? r : by.compare(a.get(0).name, b.get(0).name);
        });
        JSONArray out = new JSONArray();
        for (List<Entry> l : sorted.size() > limit ? sorted.subList(0, limit) : sorted) {
            JSONArray n = new JSONArray();
            l.sort((a, b) -> a.number.compareTo(b.number));
            for (Entry e : l) {
                // A number with letters in it is not for a text: left as it is, it is refused, and not dialled without them.
                String number = Numbers.isNumber(e.number) ? Numbers.dialled(e.number, region.get()) : e.number, shown = shown(e.number);
                n.put(new JSONObject().put("number", number).put("shown", shown == null ? e.number : shown).put("label", e.label));
            }
            Entry one = l.get(0);
            out.put(new JSONObject().put("name", one.name).put("key", Msg.or(one.key)).put("photo", Msg.or(one.photo)).put("numbers", n));
        }
        return new JSONObject().put("people", out);
    }

    private static final int NOT_IT = 3;

    private static int rank(List<Entry> person, Search typed, String piece) {
        String name = person.get(0).name;
        if (typed.begins(name)) return 0;
        for (Entry e : person) if (Numbers.holds(e.number, piece)) return 1;
        return typed.in(name) ? 2 : NOT_IT;
    }
}
