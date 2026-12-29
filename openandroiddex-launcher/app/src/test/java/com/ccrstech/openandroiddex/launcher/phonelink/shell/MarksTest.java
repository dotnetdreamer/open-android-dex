package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import android.app.AppOpsManager;
import android.content.ContentValues;
import android.content.Context;
import android.net.Uri;

import org.junit.After;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

import java.io.IOException;

/** The one app-op that lets the shell mark and delete: there while it is needed, and set back after. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 35)
public class MarksTest {

    private final Context ctx = RuntimeEnvironment.getApplication();
    private final AppOpsManager ops = (AppOpsManager) ctx.getSystemService(Context.APP_OPS_SERVICE);
    /** Android's own cleaning, which may take the op away between two changes. */
    private boolean cleaned;
    private final PretendStore phone = new PretendStore() {
        @Override
        int update(Uri uri, ContentValues values, String where, String[] args) {
            if (cleaned) op(AppOpsManager.MODE_IGNORED);
            cleaned = false;
            // Android's store changes nothing for somebody without the op, and says nothing either.
            return op() == AppOpsManager.MODE_ALLOWED ? super.update(uri, values, where, args) : 0;
        }
    };
    private final Marks marks = new Marks(ctx, phone);

    @After
    public void close() {
        phone.close();
    }

    private int op() {
        return ops.unsafeCheckOpNoThrow("android:write_sms", 2000, "com.android.shell");
    }

    private void op(int mode) {
        try {
            Refl.call(ops, "setMode", new Class<?>[]{String.class, int.class, String.class, int.class}, "android:write_sms", 2000, "com.android.shell", mode);
        } catch (Exception e) {
            throw new AssertionError(e);
        }
    }

    private long unread() throws Exception {
        long[] n = new long[1];
        phone.rows(Store.SMS, new String[]{"_id"}, "read=0", null, null, r -> n[0]++);
        return n[0];
    }

    @Test
    public void setAndSetBack() {
        op(AppOpsManager.MODE_IGNORED);
        assertTrue(marks.allow());
        assertEquals(AppOpsManager.MODE_ALLOWED, op());
        marks.putBack();
        assertEquals(AppOpsManager.MODE_IGNORED, op());
        assertFalse("for good: somebody may be in the middle of a question", marks.allow());
        assertEquals(AppOpsManager.MODE_IGNORED, op());
    }

    @Test
    public void takenAwayInBetween() throws Exception {
        long t = phone.thread("+31600000001");
        phone.came(t, "one", 1000);
        phone.came(t, "two", 2000);
        marks.allow();
        cleaned = true;
        marks.read(t);
        assertEquals(0, unread());
        cleaned = true;
        Msg m = new Msg(false, 2);
        marks.unread(m);
        assertEquals(1, unread());
        cleaned = true;
        marks.delete(false, 2, 2000);
        assertEquals(1, phone.count("sms"));
    }

    @Test
    public void aConversationWithSomethingLocked() throws Exception {
        long t = phone.thread("+31600000001"), other = phone.thread("+31600000002");
        phone.read(t, "one", 1000);
        long locked = phone.read(t, "two", 2000);
        phone.read(other, "three", 3000);
        phone.db.execSQL("UPDATE sms SET locked=1 WHERE _id=" + locked);
        phone.db.execSQL("UPDATE sms SET locked=NULL WHERE thread_id=" + other);
        assertEquals("one stays, and that is said", 1, marks.delete(t, 9, 0, 5000));
        assertEquals("the locked one and the other conversation's", 2, phone.count("sms"));
        marks.delete(false, locked, 2000);
        assertEquals("by itself it goes too", 1, phone.count("sms"));
        assertEquals(0, marks.delete(other, 9, 0, 5000));
        assertEquals("nothing said about it is not locked", 0, phone.count("sms"));
    }

    /** The guest's text failed and was deleted on the phone; then one came in, was given the same id, and its network's clock is behind. */
    @Test
    public void oneThatHasTheIdOfAnother() throws Exception {
        long t = phone.thread("+31600000001");
        Going g = new Going("cid-aaaaaaaa", t, 1, 1000, 0);
        g.at(phone.failed(t, "from Linux", 1500), 1500);
        phone.delete(Uri.parse("content://sms/" + g.row), null, null);
        for (long when : new long[]{1400, 9000}) {
            assertEquals(g.row, phone.came(t, "nobody has read this", when));
            marks.delete(g.row, g.is());
            assertEquals(1, phone.count("sms"));
            phone.delete(Uri.parse("content://sms/" + g.row), null, null);
        }
        assertEquals(g.row, phone.failed(t, "from Linux", 1500));
        marks.delete(g.row, g.is());
        assertEquals(0, phone.count("sms"));
    }

    /**
     * The phone's process deletes the text and goes before it can say so. The
     * one after it writes down what came in meanwhile, under the same id.
     */
    @Test
    public void theStoreWentWithItsAnswer() throws Exception {
        long t = phone.thread("+31600000001"), one = phone.read(t, "one", 1000);
        long[] other = new long[1];
        phone.after = () -> other[0] = phone.came(t, "nobody has read this", 2000);
        marks.delete(false, one, 1000);
        assertEquals("the id is given out again", one, other[0]);
        assertEquals(1, phone.count("sms"));
        assertEquals(1, unread());
        // And without anything new.
        phone.after = () -> { };
        marks.delete(false, one, 2000);
        assertEquals(0, phone.count("sms"));
    }

    /** It goes before it has done anything: then the text is asked for once more, and goes. */
    @Test
    public void theStoreWentBeforeIt() throws Exception {
        long t = phone.thread("+31600000001"), one = phone.read(t, "one", 1000);
        phone.notDone = true;
        phone.after = () -> { };
        marks.delete(false, one, 1000);
        assertEquals(0, phone.count("sms"));
        // Twice in a row is more than bad luck: that is said.
        long two = phone.read(t, "two", 2000);
        phone.after = () -> phone.after = () -> { };
        assertThrows(IOException.class, () -> marks.delete(false, two, 2000));
        assertEquals(1, phone.count("sms"));
    }

    /** Whether anything is locked cannot be asked for this moment: then nobody knows, and nothing is deleted. */
    @Test
    public void whenLocksCannotBeAskedFor() throws Exception {
        long t = phone.thread("+31600000001");
        phone.read(t, "one", 1000);
        phone.db.execSQL("UPDATE sms SET locked=1 WHERE _id=" + phone.read(t, "two", 2000));
        phone.fails = q -> q.contains("1=0");
        assertThrows(IOException.class, () -> marks.delete(t, 9, 0, 5000));
        assertEquals(2, phone.count("sms"));
        phone.fails = null;
        marks.delete(t, 9, 0, 5000);
        assertEquals("the locked one", 1, phone.count("sms"));
    }

    /** Android itself takes an empty conversation off its list with a deleted text, and leaves it there with a deleted picture message. */
    @Test
    public void noEmptyConversationStays() throws Exception {
        long all = phone.thread("+31600000001"), one = phone.thread("+31600000002"), other = phone.thread("+31600000003");
        phone.picture(all, "+31600000001", 1000);
        phone.picture(all, "+31600000001", 2000);
        long picture = phone.picture(one, "+31600000002", 3000);
        phone.read(other, "three", 4000);
        marks.delete(all, 0, 9, 5000);
        assertEquals("the first is gone", 2, phone.count("threads"));
        marks.delete(true, picture, 3000);
        assertEquals("the second too", 1, phone.count("threads"));
        assertEquals(0, phone.count("pdu"));
        assertEquals("and nothing of the third", 1, phone.count("sms"));
    }

    @Test
    public void deletedAlsoWhenItsConversationStays() throws Exception {
        PretendStore stubborn = new PretendStore() {
            @Override
            int delete(Uri uri, String where, String[] args) throws IOException {
                if (uri.getAuthority().equals("mms-sms")) throw new IOException();
                return super.delete(uri, where, args);
            }
        };
        long t = stubborn.thread("+31600000001");
        stubborn.picture(t, "+31600000001", 1000);
        new Marks(ctx, stubborn).delete(t, 0, 9, 5000);
        assertEquals(0, stubborn.count("pdu"));
        stubborn.close();
    }

    @Test
    public void aStoreThatKnowsNoLocks() throws Exception {
        PretendStore without = new PretendStore() {
            @Override
            boolean has(Uri uri, String column) throws IOException {
                return !column.equals("locked") && super.has(uri, column);
            }
        };
        long t = without.thread("+31600000001");
        without.read(t, "one", 1000);
        new Marks(ctx, without).delete(t, 9, 0, 5000);
        assertEquals(0, without.count("sms"));
        without.close();
    }
}
