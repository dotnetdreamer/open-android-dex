package com.ccrstech.openandroiddex.launcher.phonelink.shell;

/**
 * A place in a conversation, between two messages: where the next page of
 * older ones begins. Texts and picture messages are counted apart and lie in
 * two tables, so it holds the message it comes after, not a number of rows:
 * one more text at the bottom then moves nothing.
 */
final class Place {

    final long when, id;
    final boolean picture;

    Place(long when, boolean picture, long id) {
        this.when = when;
        this.picture = picture;
        this.id = id;
    }

    /** The place right before {@code m}. */
    static Place before(Msg m) {
        return new Place(m.when, m.picture, m.id);
    }

    /** From the wire; null for anything this class did not write. */
    static Place read(String s) {
        int dot = s == null ? -1 : s.indexOf('.');
        if (dot < 1 || s.length() < dot + 3) return null;
        char kind = s.charAt(dot + 1);
        if (kind != 's' && kind != 'm') return null;
        try {
            return new Place(Long.parseLong(s.substring(0, dot)), kind == 'm', Long.parseLong(s.substring(dot + 2)));
        } catch (NumberFormatException e) {
            return null;
        }
    }

    @Override
    public String toString() {
        return when + (picture ? ".m" : ".s") + id;
    }

    /** The texts before it (Msg.order: at the same moment a text comes after a picture message). */
    String texts() {
        return picture ? "date<" + when : "(date<" + when + " OR (date=" + when + " AND _id<" + id + "))";
    }

    /** The picture messages before it: their table counts in seconds. */
    String pictures() {
        long s = Math.floorDiv(when, 1000L);
        if (when % 1000 != 0) return "date<=" + s;
        return picture ? "(date<" + s + " OR (date=" + s + " AND _id<" + id + "))" : "date<=" + s;
    }
}
