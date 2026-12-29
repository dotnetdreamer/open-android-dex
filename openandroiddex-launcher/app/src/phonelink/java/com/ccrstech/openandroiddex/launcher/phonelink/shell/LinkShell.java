package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import android.content.Context;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.RemoteException;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.io.File;
import java.io.FileDescriptor;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.io.PrintStream;
import java.util.ArrayDeque;
import java.util.Collections;
import java.util.List;
import java.util.Locale;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.Future;
import java.util.concurrent.FutureTask;
import java.util.concurrent.TimeUnit;

/**
 * The phone's texts for the phone's own Linux, done as the shell inside the
 * phone's helper (PhoneHelper): no app of ours asks for a texting permission,
 * and the phone's own texting app stays the one it has.
 *
 * <p>While a Linux program is connected the phone's stores are held and
 * watched; while none is, nothing is, and only the texts still on their way
 * out keep what is needed for their answers.
 */
public final class LinkShell implements Wire.Answers, Watch.Look {

    /** So many connections at once; each gets every event. */
    private static final int WIRES_MOST = 4;
    /** A place is promised with "link ok" and taken a moment later. One nobody came for is free again after this. */
    private static final long PROMISED_MS = 10_000;
    private static final long HALF_AGAIN_MS = 300, FAILED_AGAIN_MS = 10_000;

    private static final Pairing PAIRING = new Pairing();
    private static LinkShell instance;

    private final Store store;
    private final Phone phone;
    private final People people;
    private final Sims sims;
    private final Marks marks;
    private final Pictures pictures;
    private final Sender sender;
    private final Texts texts;
    private final News news;
    private final List<Wire> wires = new CopyOnWriteArrayList<>();
    /** When the places were promised that nobody took yet; under the class's monitor, like {@link #awake}. */
    private final ArrayDeque<Long> promised = new ArrayDeque<>();
    private boolean awake;
    private volatile Watch watch;
    /** The SIMs and the time zone as they were said last. */
    private String saidSims = "", saidZone = "";

    LinkShell(Store store, Context ctx, File journal) throws Exception {
        this.store = store;
        phone = new Phone(ctx, store);
        sims = new Sims(ctx);
        marks = new Marks(ctx, store);
        people = new People(store, sims::region);
        pictures = new Pictures(store);
        sender = new Sender(store, sims, marks, journal, this::tell);
        texts = new Texts(store, people, sender, pictures);
        news = new News(texts, people, this::tell);
    }

    // ── from the helper ──

    /** One of the helper's lines that are about texts (PhoneHelper, "The wire"): its answer. */
    public static String verb(String pkg, String line) {
        String[] w = line.split(" ");
        String why;
        switch (w[0]) {
            case "link":
                why = open(pkg);
                return why == null ? "link ok" : "link no " + why;
            case "unlink":
                close(pkg);
                return "unlink ok";
            case "pair":
                return w.length == 3 ? PAIRING.open(w[1], w[2]) : "pair no a name and a password";
            case "unpair":
                PAIRING.close();
                return "unpair ok";
            case "wireless-off":
                return PAIRING.wirelessOff();
            case "wifi-trusted":
                return PAIRING.wifiTrusted();
            case "unpair-key":
                return w.length == 2 ? PAIRING.unpairKey(w[1]) : "unpair-key no a fingerprint";
            case "has-key":
                return w.length == 2 ? PAIRING.hasKey(w[1]) : "has-key ? a fingerprint";
            default:
                return "error unknown " + w[0];
        }
    }

    /** A place for one connection, which {@link #serve} then takes; or why there is none. */
    public static synchronized String open(String pkg) {
        try {
            if (instance == null) {
                ShellContext ctx = context();
                endWith(Store.android(), () -> {
                    log("Android starts itself anew");
                    System.exit(0);
                });
                instance = new LinkShell(new Store(ctx), ctx, journal(pkg));
            }
            if (instance.there() >= WIRES_MOST) return "too many connections";
            if (!instance.awake) instance.wake();
            instance.promised.add(now());
            return null;
        } catch (Throwable t) {
            log("not ready: " + kind(t));
            if (instance != null && instance.there() == 0) instance.rest();
            return t.getClass().getSimpleName();
        }
    }

    /** Connections there are, and those promised one. */
    private int there() {
        promised.removeIf(at -> now() - at > PROMISED_MS);
        return wires.size() + promised.size();
    }

    private static long now() {
        return TimeUnit.NANOSECONDS.toMillis(System.nanoTime());
    }

    /** One connection, until it ends. */
    public static void serve(InputStream in, OutputStream out) {
        LinkShell s;
        Wire w;
        synchronized (LinkShell.class) {
            s = instance;
            if (s == null) return;
            s.promised.poll();
            s.wires.add(w = new Wire(in, out, s));
        }
        try {
            w.run();
        } finally {
            synchronized (LinkShell.class) {
                s.wires.remove(w);
                if (s.there() == 0) s.rest();
            }
        }
    }

    /** Texts are switched off: every connection ended, nothing kept, and the phone as it was found. */
    private static synchronized void close(String pkg) {
        LinkShell s = instance;
        instance = null;
        try {
            if (s == null) {
                // An earlier helper may have left something.
                new Marks(context(), null).putBack();
                new Journal(journal(pkg)).delete();
                return;
            }
        } catch (Exception e) {
            log("nothing put back: " + e.getClass().getSimpleName());
            return;
        }
        for (Wire w : s.wires) w.end();
        s.promised.clear();
        if (s.there() == 0) s.rest();
        s.marks.putBack();
        s.sender.forget();
    }

    private static File journal(String pkg) {
        return new File("/data/local/tmp/" + pkg + ".texts-sent");
    }

    /**
     * Who this process is to Android, made on a main looper of its own: the
     * helper's first thread waits for connections, and Android's notices want
     * a looper that turns. It turns also when the rest fails, while the phone
     * is still starting, say: then the next one who asks finds it, and all of
     * this is tried again.
     */
    private static ShellContext context() throws Exception {
        if (Looper.getMainLooper() == null) {
            CountDownLatch up = new CountDownLatch(1);
            Thread t = new Thread(() -> {
                Looper.prepareMainLooper();
                up.countDown();
                // Android ends a process for an exception nobody catches, and this one does more than texts.
                while (true) {
                    try {
                        Looper.loop();
                    } catch (RuntimeException | LinkageError e) {
                        log("a notice: " + kind(e));
                    }
                }
            }, "link-main");
            t.setDaemon(true);
            t.start();
            up.await();
        }
        FutureTask<ShellContext> made = new FutureTask<>(ShellContext::get);
        if (Looper.getMainLooper().isCurrentThread()) made.run();
        else new Handler(Looper.getMainLooper()).post(made);
        return Store.of(made);
    }

    /**
     * Android can start itself anew without the phone going off, when its own
     * process {@code android} crashes. The apps end with that one and are
     * started again; this process is nobody's and lives on, with handles that
     * stay dead: it could not read a text any more, and nobody would start
     * another helper while this one answers. So it goes, and the app finds
     * none, as after any restart.
     */
    static void endWith(IBinder android, Runnable end) {
        try {
            android.linkToDeath(end::run, 0);
        } catch (RemoteException e) {
            end.run();
        }
    }

    /** Somebody connects: from here on the phone is watched. */
    private void wake() throws IOException {
        awake = true;
        Phone.speak();
        // The people are wanted a moment later, and take their time the first time.
        Future<?> names = store.ask(people::read);
        // Watched first, looked at after: what changes in between is seen by the next look.
        watch = new Watch(store, this);
        news.begin();
        Store.of(names);
        sims.watch(this::settings);
    }

    /** Nobody is connected any more. */
    private void rest() {
        awake = false;
        Watch w = watch;
        watch = null;
        if (w != null) w.stop();
        sims.rest();
        people.forget();
        texts.forget();
        store.rest();
    }

    // ── questions ──

    @Override
    public boolean slow(String what) {
        return what.equals("part") || what.equals("photo");
    }

    @Override
    public JSONObject answer(Wire w, String what, JSONObject q) throws Exception {
        try {
            return ask(w, what, q);
        } catch (Store.Went e) {
            // The phone's own process went in the middle of it. Asked once more; a text is never sent once more.
            if (what.equals("send")) throw e;
            return ask(w, what, q);
        }
    }

    private JSONObject ask(Wire w, String what, JSONObject q) throws Exception {
        switch (what) {
            case "hello":
                greet(w, q);
                return null;
            case "ping":
                return new JSONObject();
            case "threads":
                if (q.has("thread")) return texts.thread(q.getLong("thread"));
                return texts.threads(most(q, 50, 200), q.optLong("before"));
            case "messages":
                return texts.messages(q.getLong("thread"), most(q, 40, 200), q.isNull("before") ? null : place(q.getString("before")));
            case "read":
                return read(q.getLong("thread"), q.optBoolean("read", true));
            case "delete":
                return delete(q);
            case "photo":
                return pictures.photo(q.getString("photo"), between(q.optInt("size", 96), 16, 720));
            case "part":
                return pictures.part(number(q.getString("part"), 'p'), between(q.optInt("max"), 0, 4096));
            case "people":
                return people.find(q.isNull("find") ? "" : q.getString("find"), most(q, 30, 200));
            case "search":
                return texts.search(q.optString("q"), most(q, 50, 200));
            case "send":
                return sender.send(q);
            case "fate":
                return new JSONObject().put("fate", sender.fate(q.getJSONArray("cid")));
            default:
                throw new Refused("unsupported", "not a question this one knows");
        }
    }

    private JSONObject read(long thread, boolean read) throws IOException, Refused {
        if (read) {
            marks.read(thread);
        } else {
            Msg m = texts.lastReceived(thread);
            if (m == null) throw new Refused("gone", "nothing received there");
            marks.unread(m);
        }
        return new JSONObject();
    }

    /**
     * Messages by their ids, or a conversation up to where somebody saw it.
     * An id alone says too little: Android gives that of a deleted newest text
     * out again. So each comes with the time it had ({@code when}), or for a
     * text of the guest's own, whose time or even id it may never have been
     * told, with its {@code cid}. A question that names one without either
     * deletes nothing. Of a conversation the answer says how many stay
     * because somebody locked them.
     */
    private JSONObject delete(JSONObject q) throws IOException, JSONException, Refused {
        JSONArray ids = q.optJSONArray("messages"), when = q.optJSONArray("when"), cid = q.optJSONArray("cid");
        if (ids == null) {
            JSONObject to = q.optJSONObject("upto");
            if (to == null || to.optLong("t") <= 0) throw new Refused("internal", "a conversation, and not up to where");
            return new JSONObject().put("left", marks.delete(q.getLong("thread"), to.optLong("s"), to.optLong("m"), to.getLong("t")));
        }
        for (int i = 0; i < ids.length(); i++) {
            if (at(when, i) <= 0 && (cid == null || cid.isNull(i))) throw new Refused("internal", "a message, and neither its time nor its cid");
        }
        for (int i = 0; i < ids.length(); i++) {
            long at = at(when, i);
            if (at <= 0) {
                sender.delete(cid.getString(i));
                continue;
            }
            String key = ids.getString(i);
            boolean picture = key.startsWith("m");
            marks.delete(picture, number(key, picture ? 'm' : 's'), at);
        }
        return new JSONObject();
    }

    private static long at(JSONArray when, int i) {
        return when == null ? 0 : when.optLong(i);
    }

    private static Place place(String s) throws Refused {
        Place p = Place.read(s);
        // The newest texts in its stead would be taken for older ones, and the asking would never end.
        if (p == null) throw new Refused("internal", "no such place in a conversation");
        return p;
    }

    /** "p17" is 17, of what this gave out. */
    private static long number(String key, char kind) throws Refused {
        try {
            if (key.charAt(0) == kind) return Long.parseLong(key.substring(1));
        } catch (RuntimeException e) {
            // as below
        }
        throw new Refused("gone", "no such thing here");
    }

    private static int most(JSONObject q, int usual, int most) {
        return between(q.optInt("limit", usual), 1, most);
    }

    private static int between(int n, int least, int most) {
        return Math.max(least, Math.min(most, n));
    }

    /**
     * What came in since the guest heard last goes first, and the answer after
     * it: that one says where the guest goes on from the next time, so nothing
     * may be before it that was not told. When the phone cannot say what came
     * in, there is no answer either, and the guest asks again.
     *
     * <p>All under the news' own monitor: a look says what comes from now on,
     * this what came before.
     */
    private void greet(Wire w, JSONObject q) throws Exception {
        JSONObject hello = hello(), since = q.optJSONObject("since");
        synchronized (news) {
            if (since != null) for (JSONObject n : news.missed(since)) w.say(n);
            w.answer(q.optLong("id"), hello.put("unread", news.unread()).put("last", news.last()));
            w.greeted = true;
        }
        soon();
    }

    private JSONObject hello() throws Exception {
        Locale l = Phone.speak();
        // The texting app's name lies in its own files: read beside the rest.
        Future<String> app = store.ask(phone::smsApp);
        boolean mark = marks.allow();
        JSONObject can = new JSONObject().put("read", phone.may("READ_SMS")).put("send", phone.may("SEND_SMS")).put("mark", mark).put("delete", mark)
                .put("people", phone.may("READ_CONTACTS")).put("mms", true).put("calls", false);
        // "id", not Java's "in": the language as everybody else writes it.
        String lang = l.toLanguageTag().split("-")[0];
        JSONObject o = new JSONObject().put("v", 1).put("model", Build.MODEL).put("android", Build.VERSION.SDK_INT)
                .put("lang", lang).put("region", l.getCountry()).put("clock24", phone.clock24(l))
                .put("now", System.currentTimeMillis()).put("can", can).put("smsApp", Msg.or(Store.of(app)));
        return Zone.put(sims.json(o), Phone.zone());
    }

    @Override
    public void answered(Wire w, String what, JSONObject q) {
        if (what.equals("threads")) settings();
    }

    // ── events ──

    private void tell(JSONObject event) {
        for (Wire w : wires) {
            // One too long for a line says at least that there is something to read.
            if (w.greeted && !w.say(event)) w.say(new JSONObject(Collections.singletonMap("t", "changed")));
        }
    }

    @Override
    public void texts() {
        sender.changed();
        settings();
        try {
            news.look();
            soon();
        } catch (Exception e) {
            // Its provider went, most likely, and there is a look when that is back. If it did not go, nobody else says when.
            log("no look at the texts: " + kind(e));
            Watch w = watch;
            if (w != null) w.textsIn(FAILED_AGAIN_MS);
        }
    }

    /** Another look without a notice, while something is half written. */
    private void soon() {
        Watch w = watch;
        if (w != null && news.waits()) w.textsIn(HALF_AGAIN_MS);
    }

    @Override
    public void people() {
        try {
            if (people.changed()) tell(new JSONObject().put("t", "peopleChanged"));
        } catch (JSONException e) {
            throw new IllegalStateException(e);
        }
    }

    @Override
    public void gone() {
        texts.forget();
    }

    /**
     * The SIMs and the time zone, said when they are others than last time.
     * Android gives no notice of which SIM is the usual one, nor of the zone
     * to a process like this: so they are looked at whenever something else is
     * going on, which costs next to nothing.
     */
    private void settings() {
        try {
            JSONObject s = sims.json(new JSONObject().put("t", "sims"));
            String zone = Phone.zone();
            boolean otherSims, otherZone;
            synchronized (this) {
                otherSims = !saidSims.isEmpty() && !saidSims.equals(s.toString());
                otherZone = !saidZone.isEmpty() && !saidZone.equals(zone);
                saidSims = s.toString();
                saidZone = zone;
            }
            if (otherSims) tell(s);
            if (otherZone) tell(Zone.put(new JSONObject().put("t", "zone"), zone));
        } catch (JSONException e) {
            throw new IllegalStateException(e);
        }
    }

    // ── small things ──

    /** What went wrong: never a word, a name or a number of a text. */
    static void log(String line) {
        System.out.println("helper: texts: " + line);
    }

    /** What kind of failure, for the log: only an IOException's own words, which name a store, others may quote more. */
    static String kind(Throwable e) {
        return e.getClass().getSimpleName() + (e instanceof IOException ? " " + e.getMessage() : "");
    }

    /** The wire on stdin and stdout, without the rest of the helper: for the tests on a phone. */
    public static void main(String[] args) {
        PrintStream out = new PrintStream(new FileOutputStream(FileDescriptor.out), false);
        System.setOut(System.err);
        String why = open(args.length > 0 ? args[0] : "test");
        if (why != null) {
            log("no: " + why);
            System.exit(1);
        }
        serve(new FileInputStream(FileDescriptor.in), out);
        System.exit(0);
    }
}
