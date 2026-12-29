package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import android.app.AppOpsManager;
import android.content.ContentValues;
import android.content.Context;
import android.net.Uri;
import android.os.Process;
import android.provider.Telephony;

import java.io.IOException;
import java.util.ArrayList;
import java.util.List;

/**
 * Reading marks and deleting: the changes this makes to the phone's own texts.
 *
 * <p>Android lets only the texting app write there. For anybody else a change
 * does nothing, and says nothing either, unless the app-op WRITE_SMS allows it:
 * the shell may set that for itself ({@code com.android.shell}), and does so
 * while texts are switched on. No other op and no other app is ever touched.
 * Android's own cleaning can take it away again, so a change that should have
 * found rows and did not sets it once more and tries again.
 */
final class Marks {

    private static final String OP = "android:write_sms";
    private static final Uri NO_CONVERSATION = Uri.parse("content://mms-sms/conversations/0");
    /** So many ids go with one call: a change has to fit what a call may carry. */
    private static final int AT_ONCE = 1000;

    private final Store store;
    private final AppOpsManager ops;
    private boolean off;

    Marks(Context ctx, Store store) {
        this.store = store;
        this.ops = (AppOpsManager) ctx.getSystemService(Context.APP_OPS_SERVICE);
    }

    /** The op set; false when Android would not, or when it was put back for good. */
    synchronized boolean allow() {
        if (off) return false;
        if (allowed()) return true;
        set(AppOpsManager.MODE_ALLOWED);
        return allowed();
    }

    /**
     * Back to how the phone had it, for good: a question that is being
     * answered this moment must not set it again. Ignored is this op's own
     * default; "default" would be kept as a mode of its own.
     */
    synchronized void putBack() {
        off = true;
        if (allowed()) set(AppOpsManager.MODE_IGNORED);
    }

    private boolean allowed() {
        try {
            return ops.unsafeCheckOpNoThrow(OP, Process.SHELL_UID, ShellContext.SHELL) == AppOpsManager.MODE_ALLOWED;
        } catch (RuntimeException e) {
            return false;
        }
    }

    private void set(int mode) {
        try {
            Refl.call(ops, "setMode", new Class<?>[]{String.class, int.class, String.class, int.class}, OP, Process.SHELL_UID, ShellContext.SHELL, mode);
        } catch (Exception e) {
            LinkShell.log("the app-op for texts was not set: " + e.getClass().getSimpleName());
        }
    }

    private interface Change {
        int make() throws IOException;
    }

    /** Made, and made again when it changed nothing though {@code expected} to: the op may have gone in between. */
    private boolean change(boolean expected, Change c) throws IOException, Refused {
        if (!allow()) throw new Refused("noperm", "the app-op was not set");
        if (c.make() > 0) return true;
        if (!expected) return false;
        if (!allow()) throw new Refused("noperm", "the app-op was not set again");
        return c.make() > 0;
    }

    /**
     * A conversation read: every text and picture message in it that can be
     * seen here, by its id. Named as a whole, those that Android hides from
     * the shell ({@link Store#hides}) would be marked too, and nobody has read
     * them here.
     */
    void read(long thread) throws IOException, Refused {
        ContentValues v = new ContentValues();
        v.put("read", 1);
        v.put("seen", 1);
        String unread = "thread_id=" + thread + " AND read=0";
        for (String some : ids(Store.SMS, unread + " AND type=" + Texts.RECEIVED)) change(true, () -> store.update(Store.SMS, v, some, null));
        for (String some : ids(Store.MMS, unread + " AND msg_box=" + Texts.RECEIVED)) change(true, () -> store.update(Store.MMS, v, some, null));
    }

    /** The rows a selection finds, as selections of so many ids each that a call can carry. */
    private List<String> ids(Uri uri, String where) throws IOException {
        List<Long> all = new ArrayList<>();
        store.rows(uri, new String[]{"_id"}, where, null, null, r -> all.add(r.number("_id", 0)));
        List<String> some = new ArrayList<>();
        for (int i = 0; i < all.size(); i += AT_ONCE) some.add("_id IN (" + Texts.join(all.subList(i, Math.min(all.size(), i + AT_ONCE))) + ")");
        return some;
    }

    /** One message unread again. */
    void unread(Msg m) throws IOException, Refused {
        ContentValues v = new ContentValues();
        v.put("read", 0);
        change(true, () -> store.update(message(m.picture, m.id), v, null, null));
    }

    /**
     * What the network said about a text sent from here, where the phone's own
     * app looks for it. That can take days, and by then the text may be
     * deleted and its row another one's: {@code its} is {@link Going#is()}.
     */
    void report(long row, String its, boolean arrived) throws IOException, Refused {
        ContentValues v = new ContentValues();
        v.put("status", arrived ? Telephony.Sms.STATUS_COMPLETE : Telephony.Sms.STATUS_FAILED);
        change(true, () -> store.update(message(false, row), v, its, null));
    }

    /**
     * A conversation as somebody saw it who asked for its end: its texts up to
     * the id {@code texts} and its picture messages up to {@code pictures},
     * all of them from {@code until} or before. What came in while they were
     * asked "Delete?" stays, and so does what this phone does not show here.
     *
     * <p>What somebody locked in it at the phone (Samsung's app can, Android's
     * own could) is not meant with the rest there, so it is not here: it
     * stays. One by one it goes too.
     *
     * @return how many stay for that: without a word about it a conversation
     *         that was deleted would be there again
     */
    int delete(long thread, long texts, long pictures, long until) throws IOException, Refused {
        String then = " AND date<=" + until, seen = "thread_id=" + thread + " AND _id<=" + texts + then;
        String seenPictures = "thread_id=" + thread + " AND _id<=" + pictures + " AND date<=" + until / 1000;
        int left = locked(Store.SMS, seen) + locked(Store.MMS, seenPictures);
        for (String some : ids(Store.SMS, seen + open(Store.SMS))) {
            change(true, () -> store.delete(Uri.withAppendedPath(Store.SMS, "conversations/" + thread), some + then, null));
        }
        List<String> found = ids(Store.MMS, seenPictures + open(Store.MMS));
        for (String some : found) change(true, () -> store.delete(Store.MMS, some, null));
        if (!found.isEmpty()) tidy();
        return left;
    }

    private int locked(Uri table, String where) throws IOException {
        int[] n = new int[1];
        if (store.has(table, "locked")) store.rows(table, new String[]{"_id"}, where + " AND locked<>0", null, null, r -> n[0]++);
        return n[0];
    }

    /**
     * Android takes a conversation with nothing left in it off the phone's
     * list whenever a text is deleted, and not when a picture message is. A
     * delete that is about no message at all makes it look.
     */
    private void tidy() {
        try {
            store.delete(NO_CONVERSATION, "1=0", null);
        } catch (IOException e) {
            // An empty line in the phone's own list, until the next text is deleted.
        }
    }

    private String open(Uri table) throws IOException {
        return store.has(table, "locked") ? " AND (locked IS NULL OR locked=0)" : "";
    }

    /** One message, if it is still the one of {@code when}: one that is not there is as good as deleted. */
    void delete(boolean picture, long id, long when) throws IOException, Refused {
        if (!picture) delete(id, "date=" + when);
        else if (change(false, () -> store.delete(message(true, id), "date=" + when / 1000, null))) tidy();
    }

    /**
     * One text, if {@code its} finds it: Android gives the id of a deleted
     * newest text to the next one that comes, and nobody means that one.
     *
     * <p>A text is deleted by its id alone, whatever else is asked for, and
     * the texts that failed are shown to nobody but the texting app: so what
     * tells whether it is the right one is a small change made to it.
     */
    void delete(long id, String its) throws IOException, Refused {
        if (!gone(id, its) && !gone(id, its)) throw new IOException("a text may still be there");
    }

    /**
     * Whether the text is gone now. The second half is asked for once: when it
     * has no answer the text may be gone all the same, and the id another
     * one's by then. Only the first half can tell.
     */
    private boolean gone(long id, String its) throws IOException, Refused {
        ContentValues v = new ContentValues();
        v.put("seen", 1);
        if (!change(true, () -> store.update(message(false, id), v, its, null))) return true;
        try {
            return store.deleteOnce(message(false, id)) > 0;
        } catch (IOException e) {
            LinkShell.log("no answer to a delete: " + LinkShell.kind(e));
            return false;
        }
    }

    private static Uri message(boolean picture, long id) {
        return Uri.parse((picture ? "content://mms/" : "content://sms/") + id);
    }
}
