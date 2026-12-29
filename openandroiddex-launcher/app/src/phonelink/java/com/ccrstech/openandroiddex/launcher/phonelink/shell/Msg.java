package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

/**
 * One message of a conversation, a text or a picture message: M of the wire.
 * A stranger decides what is in it, so there is a most to everything: what is
 * cut is still on the phone, and one message always fits a line of the wire.
 */
final class Msg {

    /** Nobody writes a book in a text message. */
    static final int WORDS_MOST = 100_000;
    /** In the place of words that are left out, whatever language they are in. */
    static final String CUT = "[…]";
    static final int PARTS_MOST = 100;
    private static final int NAME_MOST = 300;

    /** A picture message's picture, sound or file. */
    static final class Part {
        long id;
        String type, name;
        /** What its file says; null: not known. */
        Pictures.Is is;

        /** What it is shown as: a picture that cannot be is a file one can save, whatever the message calls it. */
        private String shown() {
            return is != null && is.head == null && "image".equals(kind(type)) ? "application/octet-stream" : name(type);
        }
    }

    /** A picture message: its ids are counted apart from the texts'. */
    final boolean picture;
    final long id;
    long thread, when, sentWhen;
    boolean mine, read = true;
    String text = "", subject, state = "received", why, cid;
    /** Who wrote it, where a conversation has several people. */
    String from;
    int sub = -1;
    final List<Part> parts = new ArrayList<>();

    Msg(boolean picture, long id) {
        this.picture = picture;
        this.id = id;
    }

    String key() {
        return (picture ? "m" : "s") + id;
    }

    /** In the order they are shown: by time; at the same moment picture messages first, then by id. */
    static int order(Msg a, Msg b) {
        if (a.when != b.when) return Long.compare(a.when, b.when);
        if (a.picture != b.picture) return a.picture ? -1 : 1;
        return Long.compare(a.id, b.id);
    }

    /** The beginning of {@code s}, never cut within a letter that takes two places (an emoji). */
    static String beginning(String s, int most) {
        if (s == null || s.length() <= most) return s;
        return s.substring(0, Character.isHighSurrogate(s.charAt(most - 1)) ? most - 1 : most);
    }

    /** A name, a number, a kind of file: as much of it as anybody reads. */
    static String name(String s) {
        return beginning(s, NAME_MOST);
    }

    /** What the first part is, for a conversation's line; null: words only. */
    String attach() {
        return parts.isEmpty() ? null : kind(parts.get(0).type);
    }

    static String kind(String type) {
        String t = type == null ? "" : type.toLowerCase(Locale.ROOT);
        if (t.startsWith("image/")) return "image";
        if (t.startsWith("video/")) return "video";
        if (t.startsWith("audio/") || t.equals("application/ogg")) return "audio";
        if (t.contains("vcard")) return "contact";
        return "file";
    }

    JSONObject json(People people) throws JSONException {
        JSONArray p = new JSONArray();
        for (Part x : parts) {
            Head head = x.is == null ? null : x.is.head;
            p.put(new JSONObject().put("id", "p" + x.id).put("type", or(x.shown())).put("name", or(name(x.name)))
                    .put("size", x.is == null ? 0 : x.is.bytes).put("w", head == null ? 0 : head.width).put("h", head == null ? 0 : head.height));
        }
        JSONObject o = new JSONObject().put("id", key()).put("thread", thread).put("mine", mine).put("when", when)
                .put("sentWhen", sentWhen > 0 ? sentWhen : JSONObject.NULL)
                .put("text", text.length() <= WORDS_MOST ? text : beginning(text, WORDS_MOST) + " " + CUT).put("subject", or(name(subject)))
                .put("state", state).put("why", or(why)).put("read", read).put("sub", sub)
                .put("from", from == null ? JSONObject.NULL : people.json(from)).put("parts", p);
        if (cid != null) o.put("cid", cid);
        return o;
    }

    /** What is not there is said to be null: a field JSONObject is given null for would be missing. */
    static Object or(String s) {
        return s == null ? JSONObject.NULL : s;
    }
}
