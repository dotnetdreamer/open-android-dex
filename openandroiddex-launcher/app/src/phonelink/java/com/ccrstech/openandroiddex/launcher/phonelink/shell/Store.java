package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import android.content.ContentValues;
import android.content.res.AssetFileDescriptor;
import android.database.Cursor;
import android.net.Uri;
import android.os.Binder;
import android.os.Build;
import android.os.Bundle;
import android.os.DeadObjectException;
import android.os.IBinder;
import android.os.IInterface;

import java.io.IOException;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.Callable;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.Future;
import java.util.concurrent.FutureTask;
import java.util.concurrent.SynchronousQueue;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;

/**
 * The phone's own stores (texts, picture messages, the address book), asked as
 * the shell. This process is no app the activity manager knows, so a provider
 * is reached as an external one, as adb's {@code content} tool reaches it, and
 * its calls are bound by their parameters' types: the first ones changed from
 * release to release (the caller's package, then its tag, then an
 * AttributionSource). From openandroiddex-wmd's Content and Providers.
 *
 * <p>Names, numbers and words go into a query's ARGUMENTS only, never into the
 * text of its selection: Android 17's provider writes that text to the log.
 */
class Store {

    static final Uri SMS = Uri.parse("content://sms");
    static final Uri MMS = Uri.parse("content://mms");
    private static final int AT_ONCE = 6;
    /** Android 17 (its number has no name in the SDK this is built with). */
    private static final int SEVENTEEN = 37;

    /** The provider's process went while it was answering: what came of it is not all there is. */
    static final class Went extends IOException {
        Went(String authority) {
            super(authority + " went");
        }
    }

    /** One provider, held from the first question on: a round trip to the activity manager saved each time. */
    private static final class Held {
        Object provider;
        /** Kept for as long as the provider is: Android lets go of the one when the other is gone. */
        IBinder token;
    }

    private final ShellContext ctx;
    private final Map<String, Held> held = new HashMap<>();
    private final Map<String, Set<String>> columns = new HashMap<>();
    private volatile Consumer<String> went = authority -> { };
    private final ThreadPoolExecutor askers = new ThreadPoolExecutor(0, AT_ONCE, 5, TimeUnit.SECONDS, new SynchronousQueue<>(), r -> {
        Thread t = new Thread(r, "link-ask");
        t.setDaemon(true);
        return t;
    }, new ThreadPoolExecutor.CallerRunsPolicy());

    Store(ShellContext ctx) {
        this.ctx = ctx;
    }

    /** Told a provider's name each time its process went. */
    void whenOneGoes(Consumer<String> went) {
        this.went = went;
    }

    // ── questions ──

    interface Row {
        void read(Columns row);
    }

    /** {@code uri}'s rows, each given to {@code each}: all there are, or an IOException, whatever went wrong. */
    void rows(Uri uri, String[] projection, String where, String[] args, String sort, Row each) throws IOException {
        try (Cursor c = query(uri, projection, where, args, sort)) {
            Columns row = new Columns(c);
            int n = 0;
            for (; c.moveToNext(); n++) each.read(row);
            // Rows come in portions, and a provider that went between two of them looks like the end.
            if (n < c.getCount()) throw new Went(uri.getAuthority());
        } catch (RuntimeException e) {
            throw io(uri.getAuthority(), "rows", e);
        }
    }

    interface Find<T> {
        List<T> find(String where, String[] args, String sort) throws IOException;
    }

    /**
     * What {@code whole} finds among {@code uri}'s rows. One that cannot be
     * read, too long for the window Android hands rows over in or damaged,
     * makes the whole question fail, and strangers can write such a one. Then
     * they are asked for in halves, and halves of those, until it is alone:
     * only that one is what {@code bare} finds of it, without its words.
     */
    <T> List<T> each(Uri uri, String where, String[] args, String sort, Find<T> whole, Find<T> bare) throws IOException {
        try {
            return whole.find(where, args, sort);
        } catch (IOException e) {
            if (gone(e)) throw e;
            List<Long> ids = new ArrayList<>();
            rows(uri, new String[]{"_id"}, where, args, sort, r -> ids.add(r.number("_id", 0)));
            List<T> out = new ArrayList<>();
            halves(ids, whole, bare, out);
            return out;
        }
    }

    private static <T> void halves(List<Long> ids, Find<T> whole, Find<T> bare, List<T> out) throws IOException {
        if (ids.isEmpty()) return;
        String these = "_id IN (" + Texts.join(ids) + ")";
        try {
            out.addAll(whole.find(these, null, null));
        } catch (IOException e) {
            if (gone(e)) throw e;
            if (ids.size() == 1) {
                LinkShell.log("one row cannot be read: " + LinkShell.kind(e));
                out.addAll(bare.find(these, null, null));
                return;
            }
            halves(ids.subList(0, ids.size() / 2), whole, bare, out);
            halves(ids.subList(ids.size() / 2, ids.size()), whole, bare, out);
        }
    }

    /** Whether it was the provider that went, and not a row. */
    private static boolean gone(IOException e) {
        return e instanceof Went || e.getCause() instanceof DeadObjectException;
    }

    /**
     * Whether Android keeps messages from the shell. From 17 on it does: with
     * those the texting app marks (its chats over the internet), and with all
     * that another than the texting app writes down, which is what the phone's
     * own process does with a text the shell sent. An app-op would open them;
     * they are closed on purpose, so this does without.
     */
    boolean hides() {
        return Build.VERSION.SDK_INT >= SEVENTEEN;
    }

    /**
     * A question on a thread of its own, to be asked together with others. A
     * small phone takes 15 ms for each, whatever it asks (it looks up who is
     * asking and which SIMs are theirs): four in a row are what a person
     * notices, four at once are not.
     */
    <T> Future<T> ask(Callable<T> question) {
        FutureTask<T> f = new FutureTask<>(question);
        askers.execute(f);
        return f;
    }

    static <T> T of(Future<T> asked) throws IOException {
        try {
            return asked.get();
        } catch (ExecutionException e) {
            Throwable t = e.getCause();
            if (t instanceof IOException) throw (IOException) t;
            if (t instanceof RuntimeException) throw (RuntimeException) t;
            throw new IOException(t.getClass().getSimpleName(), t);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            throw new IOException(e);
        }
    }

    /** {@code uri}'s rows; never null: a store that has no answer is an IOException. */
    Cursor query(Uri uri, String[] projection, String where, String[] args, String sort) throws IOException {
        Bundle q = sql(where, args);
        if (sort != null) q.putString("android:query-arg-sql-sort-order", sort);
        Cursor c = (Cursor) call(uri, "query", new Object[]{uri, projection, q, null});
        if (c == null) throw new IOException("no rows from " + uri.getAuthority());
        return c;
    }

    int update(Uri uri, ContentValues values, String where, String[] args) throws IOException {
        Object n = Build.VERSION.SDK_INT >= 30
                ? call(uri, "update", new Object[]{uri, values, sql(where, args)})
                : call(uri, "update", new Object[]{uri, values, where, args});
        return n == null ? 0 : (Integer) n;
    }

    int delete(Uri uri, String where, String[] args) throws IOException {
        Object n = call(uri, "delete", deleting(uri, where, args));
        return n == null ? 0 : (Integer) n;
    }

    /**
     * What {@code uri} names, whatever stands there by now: so it is never
     * asked for a second time by itself. A provider whose process went may
     * have done it before that, and the one after it may have written
     * something else under the same id.
     */
    int deleteOnce(Uri uri) throws IOException {
        try {
            Object n = ask(uri.getAuthority(), "delete", deleting(uri, null, null));
            return n == null ? 0 : (Integer) n;
        } catch (Exception e) {
            throw io(uri.getAuthority(), "delete", e);
        }
    }

    private static Object[] deleting(Uri uri, String where, String[] args) {
        return Build.VERSION.SDK_INT >= 30 ? new Object[]{uri, sql(where, args)} : new Object[]{uri, where, args};
    }

    /** A file behind {@code uri}, null when there is none. */
    AssetFileDescriptor open(Uri uri) throws IOException {
        return (AssetFileDescriptor) call(uri, "openAssetFile", new Object[]{uri, "r", null});
    }

    /** One of Android's settings, null when it was never set. */
    String setting(String table, String name) {
        try (Cursor c = query(Uri.parse("content://settings/" + table + "/" + name), new String[]{"value"}, null, null, null)) {
            return c.moveToFirst() ? c.getString(0) : null;
        } catch (IOException | RuntimeException e) {
            return null;
        }
    }

    private static Bundle sql(String where, String[] args) {
        Bundle b = new Bundle();
        if (where != null) b.putString("android:query-arg-sql-selection", where);
        if (args != null) b.putStringArray("android:query-arg-sql-selection-args", args);
        return b;
    }

    /** Of {@code wanted}, the columns {@code uri}'s table has on this phone: makers add some and leave some out. */
    String[] some(Uri uri, String... wanted) {
        Set<String> have;
        try {
            have = columns(uri);
        } catch (IOException e) {
            return wanted;
        }
        List<String> out = new ArrayList<>();
        for (String w : wanted) if (have.contains(w)) out.add(w);
        return out.toArray(new String[0]);
    }

    /** Whether {@code uri}'s table has this column. When that cannot be asked it is an IOException, and no "no": something may be deleted by it. */
    boolean has(Uri uri, String column) throws IOException {
        return columns(uri).contains(column);
    }

    private Set<String> columns(Uri uri) throws IOException {
        synchronized (columns) {
            Set<String> have = columns.get(uri.toString());
            if (have != null) return have;
        }
        Set<String> have = new HashSet<>();
        try (Cursor c = query(uri, null, "1=0", null, null)) {
            for (String s : c.getColumnNames()) have.add(s);
        } catch (RuntimeException e) {
            throw io(uri.getAuthority(), "columns", e);
        }
        synchronized (columns) {
            columns.put(uri.toString(), have);
        }
        return have;
    }

    // ── providers ──

    private Object call(Uri uri, String what, Object[] rest) throws IOException {
        String authority = uri.getAuthority();
        try {
            return ask(authority, what, rest);
        } catch (DeadObjectException gone) {
            // Its process went (a crash, an update, memory): once more, with the one that came after it.
            try {
                return ask(authority, what, rest);
            } catch (Exception e) {
                throw io(authority, what, e);
            }
        } catch (Exception e) {
            throw io(authority, what, e);
        }
    }

    private Object ask(String authority, String what, Object[] rest) throws Exception {
        Held h = held(authority);
        try {
            return invoke(h.provider, what, rest);
        } catch (DeadObjectException gone) {
            over(authority, h);
            throw gone;
        }
    }

    /** The kind of failure only: a provider's own message may quote what it was asked. */
    private static IOException io(String authority, String what, Exception e) {
        return new IOException(authority + " " + what + ": " + e.getClass().getSimpleName(), e);
    }

    /** {@code what} with who is asking in front of {@code rest}, in the shape this release has. */
    private Object invoke(Object provider, String what, Object[] rest) throws Exception {
        for (Method m : provider.getClass().getMethods()) {
            if (!m.getName().equals(what)) continue;
            Class<?>[] p = m.getParameterTypes();
            int front = p.length - rest.length;
            if (front < 1 || front > 2 || p[front] != Uri.class) continue;
            Object[] a = new Object[p.length];
            if (front == 1 && p[0].getName().equals("android.content.AttributionSource")) a[0] = ctx.getAttributionSource();
            else if (p[0] == String.class) a[0] = ShellContext.SHELL;
            else continue;
            boolean fits = true;
            for (int i = 0; i < rest.length; i++) {
                a[front + i] = rest[i];
                fits &= rest[i] == null || p[front + i].isInstance(rest[i]);
            }
            if (fits) return Refl.invoke(m, provider, a);
        }
        throw new NoSuchMethodException(what);
    }

    private Held held(String authority) throws Exception {
        synchronized (held) {
            Held h = held.get(authority);
            if (h != null) return h;
        }
        Object am = manager();
        IBinder token = new Binder();
        Object holder = null;
        for (Method m : am.getClass().getMethods()) {
            if (!m.getName().equals("getContentProviderExternal")) continue;
            int n = m.getParameterTypes().length;
            if (n == 4) holder = Refl.invoke(m, am, authority, 0, token, "openandroiddex-phone");
            else if (n == 3) holder = Refl.invoke(m, am, authority, 0, token);
            if (holder != null) break;
        }
        if (holder == null) throw new IOException("no provider " + authority);
        Held h = new Held();
        h.provider = Refl.get(holder, "provider");
        h.token = token;
        synchronized (held) {
            // Two first questions at once both came here: one of the two is enough.
            Held other = held.get(authority);
            if (other != null) {
                release(authority, h);
                return other;
            }
            held.put(authority, h);
        }
        ((IInterface) h.provider).asBinder().linkToDeath(() -> over(authority, h), 0);
        return h;
    }

    private static Object manager() throws Exception {
        return Refl.callStatic(Refl.cls("android.app.ActivityManager"), "getService", new Class<?>[]{});
    }

    /** Android's own process, by the handle on its activity manager, which this process has as long as it lives. */
    static IBinder android() throws Exception {
        return ((IInterface) manager()).asBinder();
    }

    /** {@code h}'s process went: said once, whether a question or Android noticed it first. */
    private void over(String authority, Held h) {
        synchronized (held) {
            if (h == null || !held.remove(authority, h)) return;
        }
        synchronized (columns) {
            // An update may have brought others.
            columns.clear();
        }
        went.accept(authority);
    }

    /** Nobody asks for now: the phone need not keep the providers' processes for this one. */
    void rest() {
        Map<String, Held> all;
        synchronized (held) {
            all = new HashMap<>(held);
            held.clear();
        }
        for (Map.Entry<String, Held> h : all.entrySet()) release(h.getKey(), h.getValue());
    }

    private static void release(String authority, Held h) {
        try {
            Refl.call(manager(), "removeContentProviderExternal", new Class<?>[]{String.class, IBinder.class}, authority, h.token);
        } catch (Exception e) {
            // Android lets go of it when this process ends.
        }
    }
}
