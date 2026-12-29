package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import android.content.ContentValues;
import android.content.res.AssetFileDescriptor;
import android.database.ContentObserver;
import android.database.Cursor;
import android.database.CursorWrapper;
import android.database.sqlite.SQLiteBlobTooBigException;
import android.database.sqlite.SQLiteDatabase;
import android.database.sqlite.SQLiteException;
import android.database.sqlite.SQLiteQueryBuilder;
import android.net.Uri;
import android.os.ParcelFileDescriptor;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.Consumer;
import java.util.function.Predicate;

/**
 * The phone's stores for the tests, in memory: the tables as Android's
 * TelephonyProvider makes them (MmsSmsDatabaseHelper, Android 16; the columns
 * asked for here) and the questions put to them as it puts them for an app that
 * is not the texting one, which sees neither drafts nor failed texts. With
 * {@link #seventeen} it hides what Android 17 hides from such an app.
 */
class PretendStore extends Store {

    static final int MOBILE = 2;

    final SQLiteDatabase db = SQLiteDatabase.create(null);
    /** The text of every selection there was: Android 17 writes it to its log. */
    final List<String> selections = Collections.synchronizedList(new ArrayList<>());
    final Map<String, String> settings = new HashMap<>();
    /** The provider goes after so many rows of the next answer that has more; -1: it stays. */
    volatile int goesAfter = -1;
    /** These questions fail, whatever is asked: the uri and the selection of each are looked at. */
    volatile Predicate<String> fails;
    /** Android hands rows over in a window of this size. One that does not fit makes the whole question fail. */
    private static final int WINDOW = 2 << 20;
    static final String TOO_LONG = "x".repeat(WINDOW);
    private volatile boolean tooLong;
    /**
     * As Android 17 with its RCS and "message promotion" switched on (AOSP, cp2a): whatever another than the texting app
     * writes is not shown to the shell, nor a conversation that has nothing else in it, and the shell cannot begin one. What
     * it changes and deletes is not looked at that way.
     */
    boolean seventeen;
    /** How many rows were handed over so far, for all questions together. */
    volatile long given;
    /** Who holds a cursor open, and on whose rows. */
    private final Map<ContentObserver, String> watching = new ConcurrentHashMap<>();
    private volatile Consumer<String> went = authority -> { };
    /** The provider goes with its answer to the next delete, the deed done or not; and this is what the one after it does first. */
    Runnable after;
    boolean notDone;

    PretendStore() {
        this("subject TEXT,", "sub_id INTEGER DEFAULT -1,");
    }

    /** {@code columns}: some a maker may have left out of the table of texts. */
    PretendStore(String... columns) {
        super(null);
        db.execSQL("CREATE TABLE sms (_id INTEGER PRIMARY KEY,thread_id INTEGER,address TEXT,date INTEGER,date_sent INTEGER DEFAULT 0,read INTEGER DEFAULT 0,"
                + "status INTEGER DEFAULT -1,type INTEGER," + String.join("", columns) + "body TEXT,seen INTEGER DEFAULT 0,locked INTEGER DEFAULT 0,read_restriction INTEGER DEFAULT 0)");
        db.execSQL("CREATE VIEW sms_restricted AS SELECT * FROM sms WHERE type=1 OR type=2");
        db.execSQL("CREATE VIEW sms_shown AS SELECT * FROM sms_restricted WHERE read_restriction=0");
        db.execSQL("CREATE INDEX threadIdDateIndex ON sms (thread_id,date)");
        db.execSQL("CREATE TABLE pdu (_id INTEGER PRIMARY KEY AUTOINCREMENT,thread_id INTEGER,date INTEGER,date_sent INTEGER DEFAULT 0,msg_box INTEGER,"
                + "read INTEGER DEFAULT 0,sub TEXT,sub_cs INTEGER,m_type INTEGER,sub_id INTEGER DEFAULT -1,seen INTEGER DEFAULT 0,locked INTEGER DEFAULT 0)");
        db.execSQL("CREATE VIEW pdu_restricted AS SELECT * FROM pdu WHERE (msg_box=1 OR msg_box=2) AND (m_type!=130)");
        db.execSQL("CREATE TABLE part (_id INTEGER PRIMARY KEY AUTOINCREMENT,mid INTEGER,seq INTEGER DEFAULT 0,ct TEXT,name TEXT,fn TEXT,cl TEXT,text TEXT)");
        db.execSQL("CREATE TABLE addr (_id INTEGER PRIMARY KEY,msg_id INTEGER,address TEXT,type INTEGER)");
        db.execSQL("CREATE TABLE canonical_addresses (_id INTEGER PRIMARY KEY AUTOINCREMENT,address TEXT,read_restriction INTEGER DEFAULT 0)");
        db.execSQL("CREATE TABLE threads (_id INTEGER PRIMARY KEY AUTOINCREMENT,date INTEGER DEFAULT 0,recipient_ids TEXT,read_restriction INTEGER DEFAULT 0)");
        db.execSQL("CREATE TABLE phones (_id INTEGER PRIMARY KEY,contact_id INTEGER,lookup TEXT,display_name TEXT,data1 TEXT,data2 INTEGER,data3 TEXT,data4 TEXT,"
                + "photo_id INTEGER,photo_file_id INTEGER,starred INTEGER)");
    }

    void close() {
        db.close();
    }

    /** As Android does for a cursor that is held open, for every single row that changes. */
    private void changed(boolean people) {
        for (Map.Entry<ContentObserver, String> x : watching.entrySet()) if (x.getValue().startsWith("com.android") == people) x.getKey().dispatchChange(false, null);
    }

    @Override
    void whenOneGoes(Consumer<String> went) {
        this.went = went;
    }

    /** The texts' process ends: whoever held a cursor of it hears nothing any more, and that it went. */
    void dies() {
        watching.values().removeIf(authority -> !authority.startsWith("com.android"));
        went.accept("sms");
        went.accept("mms-sms");
    }

    /** What is behind a uri: "mms/part/7". Android keeps these in files of its own. */
    final Map<String, byte[]> files = new ConcurrentHashMap<>();

    @Override
    AssetFileDescriptor open(Uri uri) throws IOException {
        byte[] b = files.get(uri.getAuthority() + uri.getPath());
        if (b == null) return null;
        File f = File.createTempFile("pretend", null);
        f.deleteOnExit();
        try (FileOutputStream out = new FileOutputStream(f)) {
            out.write(b);
        }
        return new AssetFileDescriptor(ParcelFileDescriptor.open(f, ParcelFileDescriptor.MODE_READ_ONLY), 0, AssetFileDescriptor.UNKNOWN_LENGTH);
    }

    // ── what is on the phone ──

    long thread(String... numbers) {
        StringBuilder ids = new StringBuilder();
        for (String n : numbers) {
            ContentValues v = new ContentValues();
            v.put("address", n);
            tooLong |= n.length() >= WINDOW;
            ids.append(ids.length() == 0 ? "" : " ").append(db.insert("canonical_addresses", null, v));
        }
        ContentValues v = new ContentValues();
        v.put("recipient_ids", ids.toString());
        return db.insert("threads", null, v);
    }

    /** What Android's own process writes down when the shell has sent a text, into the conversation there is or a new one. */
    long sentByShell(String to, String body, long when) {
        long there = there(to, false), thread = there > 0 ? there : thread(to);
        if (there == 0 && seventeen) hide("threads", thread);
        if (there == 0 && seventeen) db.execSQL("UPDATE canonical_addresses SET read_restriction=1 WHERE _id=(SELECT recipient_ids FROM threads WHERE _id=" + thread + ")");
        long id = went(thread, body, when);
        if (seventeen) hide("sms", id);
        return id;
    }

    private void hide(String table, long id) {
        db.execSQL("UPDATE " + table + " SET read_restriction=1 WHERE _id=" + id);
    }

    private long text(long thread, int type, String body, long when, int read) {
        ContentValues v = new ContentValues();
        v.put("thread_id", thread);
        v.put("type", type);
        v.put("body", body);
        tooLong |= body.length() >= WINDOW;
        v.put("date", when);
        v.put("read", read);
        v.put("address", address(thread));
        long id = db.insert("sms", null, v);
        // With something of the texting app in it a conversation is shown (a trigger, in 17).
        if (type == 1) {
            db.execSQL("UPDATE threads SET read_restriction=0 WHERE _id=" + thread);
            db.execSQL("UPDATE canonical_addresses SET read_restriction=0 WHERE address=?", new Object[]{address(thread)});
        }
        changed(false);
        return id;
    }

    private String address(long thread) {
        try (Cursor c = db.rawQuery("SELECT address FROM canonical_addresses WHERE ' '||(SELECT recipient_ids FROM threads WHERE _id=" + thread
                + ")||' ' LIKE '% '||_id||' %'", null)) {
            return c.moveToFirst() ? c.getString(0) : null;
        }
    }

    long came(long thread, String body, long when) {
        return text(thread, 1, body, when, 0);
    }

    long read(long thread, String body, long when) {
        return text(thread, 1, body, when, 1);
    }

    long went(long thread, String body, long when) {
        return text(thread, 2, body, when, 1);
    }

    /** One Android could not send: its row is there, and an app like this one does not see it. */
    long failed(long thread, String body, long when) {
        return text(thread, 5, body, when, 1);
    }

    /** A picture message of {@code from} (null: of the phone's own) with these parts, each its type and its words or name. */
    long picture(long thread, String from, long when, String... parts) {
        ContentValues v = new ContentValues();
        v.put("thread_id", thread);
        v.put("date", when / 1000);
        v.put("msg_box", from == null ? 2 : 1);
        v.put("m_type", from == null ? 128 : 132);
        long id = db.insert("pdu", null, v);
        if (from != null) by(id, from);
        parts(id, parts);
        return id;
    }

    void by(long picture, String from) {
        ContentValues v = new ContentValues();
        v.put("msg_id", picture);
        v.put("address", from);
        v.put("type", 137);
        db.insert("addr", null, v);
    }

    void parts(long picture, String... parts) {
        for (int i = 0; i < parts.length; i += 2) {
            ContentValues v = new ContentValues();
            v.put("mid", picture);
            v.put("seq", i);
            v.put("ct", parts[i]);
            v.put(parts[i].equals("text/plain") ? "text" : "cl", parts[i + 1]);
            tooLong |= parts[i + 1].length() >= WINDOW;
            db.insert("part", null, v);
        }
        changed(false);
    }

    void person(long contact, String name, String number, int kind, boolean starred) {
        ContentValues v = new ContentValues();
        tooLong |= name != null && name.length() >= WINDOW;
        v.put("contact_id", contact);
        v.put("lookup", "key" + contact);
        v.put("display_name", name);
        v.put("data1", number);
        v.put("data2", kind);
        v.put("starred", starred ? 1 : 0);
        db.insert("phones", null, v);
        changed(true);
    }

    long count(String table) {
        try (Cursor c = db.rawQuery("SELECT COUNT(*) FROM " + table, null)) {
            return c.moveToFirst() ? c.getLong(0) : -1;
        }
    }

    // ── the providers ──

    @Override
    Cursor query(Uri uri, String[] projection, String where, String[] args, String sort) throws IOException {
        if (where != null) selections.add(where);
        Predicate<String> fail = fails;
        if (fail != null && fail.test(uri + " " + where)) throw new SQLiteException("no");
        SQLiteQueryBuilder q = new SQLiteQueryBuilder();
        List<String> path = uri.getPathSegments();
        String last = uri.getLastPathSegment(), texts = seventeen ? "sms_shown" : "sms_restricted";
        switch (uri.getAuthority() + "/" + String.join("/", path).replaceAll("\\d+", "#")) {
            case "sms/":
                q.setTables(texts);
                if (sort == null) sort = "date DESC";
                break;
            case "sms/#":
                q.setTables(texts);
                q.appendWhere("_id=" + last);
                break;
            case "sms/conversations":
                q.setTables(texts + ", (SELECT thread_id AS group_thread_id, MAX(date) AS group_date, COUNT(*) AS msg_count"
                        + " FROM " + texts + " GROUP BY thread_id) AS groups");
                q.appendWhere(texts + ".thread_id=groups.group_thread_id AND " + texts + ".date=groups.group_date");
                Map<String, String> known = new HashMap<>();
                known.put("snippet", texts + ".body AS snippet");
                known.put("thread_id", texts + ".thread_id AS thread_id");
                known.put("msg_count", "groups.msg_count AS msg_count");
                q.setProjectionMap(known);
                break;
            case "mms/":
                q.setTables("pdu_restricted");
                break;
            case "mms/part":
                q.setTables("part");
                break;
            case "mms/part/#":
                q.setTables("part");
                q.appendWhere("_id=" + last);
                break;
            case "mms/#/addr":
                q.setTables("addr");
                q.appendWhere("msg_id=" + path.get(0));
                break;
            case "mms-sms/conversations":
                q.setTables("threads");
                if (seventeen) q.appendWhere("read_restriction=0");
                break;
            case "mms-sms/canonical-addresses":
                q.setTables("canonical_addresses");
                if (seventeen) q.appendWhere("read_restriction=0");
                break;
            case "mms-sms/threadID":
                q.setTables("threads");
                q.appendWhere("_id=" + threadOf(uri.getQueryParameter("recipient")));
                break;
            case "com.android.contacts/data/phones":
                q.setTables("phones");
                break;
            default:
                throw new IOException("no such uri in the pretend phone: " + uri);
        }
        Cursor c;
        synchronized (db) {
            c = q.query(db, projection, where, args, null, null, sort);
            if (tooLong) fit(c);
            // Rows are read when asked for; the phone's come from another process, as they were at the question.
            given += c.getCount();
        }
        if ("1=0".equals(where)) return new CursorWrapper(c) {
            private ContentObserver mine;

            @Override
            public void registerContentObserver(ContentObserver o) {
                watching.put(mine = o, uri.getAuthority());
            }

            @Override
            public void close() {
                if (mine != null) watching.remove(mine);
                super.close();
            }
        };
        int go = goesAfter;
        if (go < 0 || c.getCount() <= go) return c;
        goesAfter = -1;
        return new CursorWrapper(c) {
            @Override
            public boolean moveToNext() {
                return getPosition() + 1 < go && super.moveToNext();
            }
        };
    }

    /** The tests' own database has no such window. */
    private static void fit(Cursor c) {
        while (c.moveToNext()) {
            for (int i = 0; i < c.getColumnCount(); i++) {
                if (c.getType(i) == Cursor.FIELD_TYPE_STRING && c.getString(i).length() >= WINDOW) {
                    c.close();
                    throw new SQLiteBlobTooBigException("Row too big to fit into CursorWindow requiredPos=0, totalRows=1");
                }
            }
        }
        c.moveToPosition(-1);
    }

    /** As Android does: the conversation there is, or a new one; 17 has none for the shell instead. */
    long threadOf(String number) {
        long there = there(number, seventeen);
        return there > 0 || seventeen ? there : thread(number);
    }

    private long there(String number, boolean shown) {
        try (Cursor c = db.rawQuery("SELECT t._id, a.address FROM threads t, canonical_addresses a WHERE t.recipient_ids=''||a._id"
                + (shown ? " AND t.read_restriction=0" : ""), null)) {
            while (c.moveToNext()) if (Numbers.same(c.getString(1), number)) return c.getLong(0);
        }
        return 0;
    }

    @Override
    boolean hides() {
        return seventeen;
    }

    @Override
    int update(Uri uri, ContentValues values, String where, String[] args) {
        int n = db.update(table(uri), values, these(uri, where), args);
        if (n > 0) changed(false);
        return n;
    }

    @Override
    int delete(Uri uri, String where, String[] args) throws IOException {
        Integer n = deletes(uri, where, args);
        // As Store does: once more, with the one that came after it.
        if (n == null) n = deletes(uri, where, args);
        if (n == null) throw new IOException("the provider went twice");
        return n;
    }

    @Override
    int deleteOnce(Uri uri) throws IOException {
        Integer n = deletes(uri, null, null);
        if (n == null) throw new IOException("the provider went");
        return n;
    }

    /** Null when the provider goes with the answer. */
    private Integer deletes(Uri uri, String where, String[] args) throws IOException {
        Runnable next = after;
        after = null;
        int n = next != null && notDone ? 0 : deleted(uri, where, args);
        if (next == null) return n;
        next.run();
        return null;
    }

    private int deleted(Uri uri, String where, String[] args) throws IOException {
        boolean nothing = uri.getAuthority().equals("mms-sms") && "1=0".equals(where), texts = uri.getAuthority().equals("sms");
        // As Android's does: by its id, a text goes whatever else was asked for.
        boolean one = texts && uri.getPathSegments().size() == 1;
        int n = nothing ? 0 : db.delete(table(uri), these(uri, one ? null : where), one ? null : args);
        // And empty conversations go with any text, not with a picture message.
        if (nothing || texts) db.delete("threads", "_id NOT IN (SELECT thread_id FROM sms UNION SELECT thread_id FROM pdu)", null);
        if (n > 0) changed(false);
        return n;
    }

    private static String table(Uri uri) {
        // "mms-sms/conversations/5" would change what Android hides from the shell as well, and nobody has seen that.
        if (uri.getAuthority().equals("mms-sms")) throw new AssertionError("a conversation as a whole: " + uri);
        return uri.getAuthority().equals("sms") ? "sms" : "pdu";
    }

    /** "sms/7" and "sms/conversations/5", put together with the rest as Android's does, without brackets. */
    private static String these(Uri uri, String where) {
        List<String> path = uri.getPathSegments();
        if (path.isEmpty()) return where;
        String of = (path.size() == 1 ? "_id=" : "thread_id=") + uri.getLastPathSegment();
        return where == null ? of : where + " AND " + of;
    }

    @Override
    String setting(String table, String name) {
        return settings.get(name);
    }
}
