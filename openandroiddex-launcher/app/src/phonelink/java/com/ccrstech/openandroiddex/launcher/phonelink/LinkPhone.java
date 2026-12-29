package com.ccrstech.openandroiddex.launcher.phonelink;

import android.content.Context;
import android.os.SystemClock;

import com.ccrstech.openandroiddex.launcher.PhoneLinkHost;

import org.json.JSONException;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.io.RandomAccessFile;
import java.net.Socket;
import java.nio.channels.FileLock;
import java.nio.channels.OverlappingFileLockException;
import java.nio.charset.StandardCharsets;
import java.security.SecureRandom;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * The phone as {@link LinkKeeper} asks for it: the helper's connections, a start
 * of the helper by the phone itself, and the pairing that makes that possible.
 *
 * <p><b>Pairing.</b> Android lets nobody in through Wireless debugging who was not
 * paired with it, and a person pairs a computer by typing a code. The helper may
 * open that door itself, under a name and a password we make up, and this app then
 * pairs with its own phone ({@link #pairIfNeeded}). So once a computer has started
 * the helper while the phone was on Wi-Fi, no computer is needed any more.
 */
final class LinkPhone implements LinkKeeper.Phone {

    /** The helper answers within this, or it hangs. */
    private static final int ANSWER_MS = 10_000;
    /** A start over Wireless debugging: finding it, the shell, and the helper's first answer. */
    private static final long START_MS = 45_000;
    /** Android opens its pairing door, and shows it on the network. */
    private static final int DOOR_MS = 25_000;
    private static final long FIND_MS = 15_000;
    /** From one pairing to the next, and after some that failed twice as long each time: it switches Wireless debugging on. */
    private static final long PAIR_AGAIN_MS = 10 * 60_000;
    private static final long PAIR_AGAIN_MOST_MS = 6 * 60 * 60_000;
    /** Wireless debugging that somebody allowed this long after our question was allowed for us. */
    private static final long ANSWER_MOST_MS = 24 * 60 * 60_000;
    /** A phone that said it does not know this app is asked again after this: it may say so again and again, or only once. */
    private static final long REFUSED_MS = 6 * 60 * 60_000;
    /** In its first seconds a Wi-Fi often goes again, or hands the phone on to another access point, and a start fails with it. */
    static final long SETTLES_MS = 30_000;
    private static final int LINE_MAX = 4096;

    private final Context ctx;
    private final LinkFiles files;
    private final LinkWifis wifis;

    LinkPhone(Context ctx) {
        this.ctx = ctx;
        this.files = LinkFiles.of(ctx);
        this.wifis = new LinkWifis(files);
    }

    @Override
    public boolean on() {
        return files.on();
    }

    // ── a connection ──

    @Override
    public LinkKeeper.Wire connect() throws IOException {
        if (PhoneLinkHost.helperOlderThan(ctx) != 0 && hindrance().isEmpty() && sendOldOneAway(ctx)) return null;
        Socket s = PhoneLinkHost.connect(ctx);
        if (s == null) return null;
        String said;
        try {
            said = ask(s, "link 1", ANSWER_MS);
        } catch (IOException e) {
            // It went in the middle of a word: none is there.
            PhoneLinkHost.close(s);
            return null;
        }
        if ("link ok".equals(said)) {
            pairSoon(ctx, false);
            return new Wired(s);
        }
        if (said.startsWith("error unknown")) {
            // One from before the texts, which an update of the app leaves running: today's takes its place.
            PhoneLinkHost.step("the helper on the phone is an older one: it goes");
            PhoneLinkHost.quit(s);
            return null;
        }
        PhoneLinkHost.close(s);
        throw new IOException(said.startsWith("link no ") ? said.substring("link no ".length()) : said);
    }

    /** For the log: a helper that does not know a line may say it back whole, and in one of them is a password. */
    static String plain(String said) {
        return said.startsWith("error unknown") ? "it does not know how" : said;
    }

    /**
     * A helper from before the app's last update goes, so that today's can take its
     * place: for a caller who knows that one can be started. Once for each update,
     * since a clock that was wrong when the helper started would make it go on for ever.
     */
    static boolean sendOldOneAway(Context ctx) {
        LinkFiles files = LinkFiles.of(ctx);
        long updated = PhoneLinkHost.helperOlderThan(ctx);
        if (updated == 0 || files.number(LinkFiles.REPLACED) == updated || !PhoneLinkHost.helperHere(ctx)) return false;
        files.write(LinkFiles.REPLACED, String.valueOf(updated));
        PhoneLinkHost.step("the helper on the phone is from before the app's update: it makes room for today's");
        PhoneLinkHost.sendHelperAway(ctx);
        return true;
    }

    private static final class Wired implements LinkKeeper.Wire {
        private final Socket s;
        private final InputStream in;
        private final OutputStream out;

        Wired(Socket s) throws IOException {
            this.s = s;
            in = s.getInputStream();
            out = s.getOutputStream();
        }

        @Override
        public InputStream in() {
            return in;
        }

        @Override
        public OutputStream out() {
            return out;
        }

        @Override
        public void close() throws IOException {
            s.close();
        }
    }

    /**
     * One line there and one back. Read byte by byte: after its answer the helper
     * may go on at once with what is not ours to read here.
     */
    private static String ask(Socket s, String line, int ms) throws IOException {
        s.getOutputStream().write((line + "\n").getBytes(StandardCharsets.UTF_8));
        s.getOutputStream().flush();
        s.setSoTimeout(ms);
        ByteArrayOutputStream got = new ByteArrayOutputStream();
        InputStream in = s.getInputStream();
        for (int b; (b = in.read()) != '\n'; ) {
            if (b < 0) throw new IOException("the helper closed the connection");
            if (got.size() >= LINE_MAX) throw new IOException("too long an answer");
            got.write(b);
        }
        s.setSoTimeout(0);
        return new String(got.toByteArray(), StandardCharsets.UTF_8).trim();
    }

    // ── a start by the phone itself ──

    /** As far as is known without a look around on the network: for a computer that asks every two seconds. */
    String hindrance() {
        if (!PhoneLinkHost.paired(ctx) || refusedLately()) return LinkKeeper.PC;
        if (!PhoneLinkHost.debuggingOn(ctx)) return LinkKeeper.DEV_OFF;
        PhoneLinkHost.Wifi wifi = PhoneLinkHost.wifi(ctx);
        if (wifi == null) return LinkKeeper.WIFI;
        return wifis.asks(wifi) ? LinkKeeper.ASK : "";
    }

    private boolean refusedLately() {
        long age = System.currentTimeMillis() - files.file(LinkFiles.UNPAIRED).lastModified();
        return files.has(LinkFiles.UNPAIRED) && age >= 0 && age < REFUSED_MS;
    }

    /** When Wi-Fi came last while Linux ran, by the clock that also goes on in the phone's sleep. */
    private static volatile long wifiCame = -SETTLES_MS;

    static void wifiCame(Context ctx) {
        wifiCame = SystemClock.elapsedRealtime();
        // What Android thinks of the last one says nothing about this one.
        provenAt = -PROVEN_MS;
        new LinkWifis(LinkFiles.of(ctx)).came(PhoneLinkHost.wifi(ctx));
    }

    @Override
    public long settling() {
        return Math.max(0, wifiCame + SETTLES_MS - SystemClock.elapsedRealtime());
    }

    /**
     * Android puts its question about a Wi-Fi over whatever is on the screen, each
     * time Wireless debugging is switched on there. So it comes seldom by itself
     * ({@link LinkWifis#asks}), and else only to a person who asks for it ("Try
     * again" in Messages).
     */
    @Override
    public String hindrance(boolean asked) {
        String what = hindrance();
        return LinkKeeper.ASK.equals(what) && (asked || PhoneLinkHost.wirelessRuns(ctx)) ? "" : what;
    }

    @Override
    public String start(boolean asked) {
        try (PhoneLinkHost.Awake awake = PhoneLinkHost.awake(ctx)) {
            PhoneLinkHost.Wifi wifi = PhoneLinkHost.wifi(ctx);
            if (LinkWifis.ASKED.equals(wifis.word(wifi)) && !lateYes(wifi) && PhoneLinkHost.wirelessOnLoan(ctx)) {
                PhoneLinkHost.letAndroidAskAgain(ctx);
            }
            return came(wifi, PhoneLinkHost.startHelper(ctx, START_MS));
        }
    }

    /**
     * Wireless debugging runs where Android had asked: a person has said yes since.
     * It was asked for this, so it is for us to switch it off again; not when the
     * question is long ago, because by then that person may have switched it on.
     */
    private boolean lateYes(PhoneLinkHost.Wifi wifi) {
        if (!PhoneLinkHost.wirelessRuns(ctx)) return false;
        if (System.currentTimeMillis() - wifis.askedAt(wifi) < ANSWER_MOST_MS) PhoneLinkHost.wirelessIsOurs(ctx);
        return true;
    }

    /** A start here would put no question to anybody, as far as is known. */
    boolean unasked() {
        return LinkWifis.GOOD.equals(wifis.word(PhoneLinkHost.wifi(ctx))) || PhoneLinkHost.wirelessOn(ctx);
    }

    /** Android has put its question here within a day, and an answer that comes would be for this app. */
    boolean askedLately() {
        return System.currentTimeMillis() - wifis.askedAt(PhoneLinkHost.wifi(ctx)) < ANSWER_MOST_MS;
    }

    /** One of the states for what a start on that Wi-Fi came to, and what is to be known of it the next time. */
    String came(PhoneLinkHost.Wifi wifi, PhoneLinkHost.Start start) {
        boolean here = PhoneLinkHost.HERE.equals(start.said);
        if (start.ran) wifis.ran(wifi, start.bySwitch);
        // It has done its work, or the texts were switched off meanwhile. After a failure it may still help the next try.
        if ((here || !files.on()) && PhoneLinkHost.wirelessOnLoan(ctx)) PhoneLinkHost.wirelessOff(ctx);
        if (!PhoneLinkHost.PAIRING_FORGOTTEN.equals(start.said)) refused = false;
        switch (start.said) {
            case PhoneLinkHost.HERE:
                // Through Wireless debugging, and so with this app's key.
                if (start.ran) files.remove(LinkFiles.UNPAIRED);
                return "";
            case PhoneLinkHost.PHONE_ASKS:
                if (wifis.closed(wifi)) return LinkKeeper.ASK;
                PhoneLinkHost.step("Wireless debugging went off again on a Wi-Fi where it had run: once more");
                return LinkKeeper.FAILED;
            case PhoneLinkHost.NO_WIFI:
                return LinkKeeper.WIFI;
            case PhoneLinkHost.DEBUGGING_OFF:
                return LinkKeeper.DEV_OFF;
            case PhoneLinkHost.PAIRING_FORGOTTEN:
                // The phone hung up on this app's key. So it does as well when adb ends on it in that
                // very second, so the first time is a failure like any other.
                if (!refused) {
                    refused = true;
                    PhoneLinkHost.step("the phone hung up on this app's key: once more");
                    return LinkKeeper.FAILED;
                }
                files.write(LinkFiles.UNPAIRED, "");
                return LinkKeeper.PC;
            case PhoneLinkHost.NOT_PAIRED:
            case PhoneLinkHost.TOO_OLD:
            case PhoneLinkHost.CANNOT_SWITCH:
                return LinkKeeper.PC;
            default:
                PhoneLinkHost.step("the phone could not start its helper: " + PhoneLinkHost.startFailure());
                return LinkKeeper.FAILED;
        }
    }

    /** The phone has hung up on this app's key at the last start. */
    private static volatile boolean refused;

    @Override
    public void stands(String state, String why) {
        try {
            files.write(LinkFiles.LINK, new JSONObject().put("state", state).put("why", why).toString());
        } catch (JSONException never) {
            // two words
        }
        if (LinkKeeper.READY.equals(state)) LinkNotice.gone(ctx);
    }

    // ── pairing, by itself ──

    private static final AtomicBoolean PAIRING = new AtomicBoolean();
    /** The last try: when it was over, and how many in a row have failed. */
    private static volatile long triedAt = -PAIR_AGAIN_MS;
    private static volatile int failed;

    /** A person has pressed the button: no wait is left over from before. */
    static void pairAnew() {
        failed = 0;
        triedAt = -PAIR_AGAIN_MS;
        provenAt = -PROVEN_MS;
    }

    /**
     * Pairs this app with its phone if that is still to be done and can be done now:
     * on a thread of its own. {@code computer}: one is asking at this very moment.
     */
    static void pairSoon(Context ctx, boolean computer) {
        if (!mayPair(ctx, computer) || !PAIRING.compareAndSet(false, true)) return;
        Thread t = new Thread(() -> {
            try (PhoneLinkHost.Awake awake = PhoneLinkHost.awake(ctx)) {
                pairIfNeeded(ctx, computer);
            } catch (RuntimeException e) {
                PhoneLinkHost.warn("pairing with the phone itself", e);
            } finally {
                PAIRING.set(false);
            }
        }, "phone-link-pair");
        t.setDaemon(true);
        t.start();
    }

    /** A helper that is there is asked for Android's lists as often as this. */
    private static final long PROVEN_MS = 60_000;
    private static volatile long provenAt = -PROVEN_MS;

    /**
     * The phone can start its helper with no computer: this app is paired with it
     * and may switch Wireless debugging on, and the phone has not said otherwise
     * since. The computer tells a person so, and it is to be true whenever it is
     * told: a person may have taken the key off the phone's list. So a helper that
     * is there is asked.
     */
    static boolean paired(Context ctx, boolean helper) {
        if (!PhoneLinkHost.canStartHelper(ctx)) return false;
        if (helper) readLists(ctx);
        LinkFiles files = LinkFiles.of(ctx);
        if (files.has(LinkFiles.UNPAIRED)) return false;
        // Nor alone where Android would put a question to a person first.
        LinkWifis wifis = new LinkWifis(files);
        PhoneLinkHost.Wifi wifi = PhoneLinkHost.wifi(ctx);
        return !wifis.asks(wifi) && (!LinkWifis.NO.equals(wifis.word(wifi)) || PhoneLinkHost.wirelessOn(ctx));
    }

    /** What Android has on its lists, by the helper's word: this app's key, and the access point. Once a minute at most. */
    private static void readLists(Context ctx) {
        long now = SystemClock.elapsedRealtime();
        if (now - provenAt < PROVEN_MS) return;
        provenAt = now;
        LinkFiles files = LinkFiles.of(ctx);
        Boolean known = PhoneLinkHost.paired(ctx) ? PhoneLinkHost.keyKnown(ctx) : null;
        if (Boolean.FALSE.equals(known)) files.write(LinkFiles.UNPAIRED, "");
        else if (Boolean.TRUE.equals(known)) files.remove(LinkFiles.UNPAIRED);
        PhoneLinkHost.Wifi wifi = PhoneLinkHost.wifi(ctx);
        Boolean trusted = wifi == null ? null : PhoneLinkHost.wifiTrusted(ctx);
        if (trusted != null) new LinkWifis(files).trusted(wifi, trusted);
    }

    /** Android 11 or newer, on Wi-Fi (Wireless debugging works nowhere else), and there is something to gain by it. */
    static boolean mayPair(Context ctx, boolean computer) {
        return canPairNow(ctx) && (keyNeedsIt(ctx) || pointNeedsIt(ctx, computer));
    }

    private static boolean canPairNow(Context ctx) {
        if (!LinkFiles.of(ctx).on() || !PhoneLinkHost.canPair() || !PhoneLinkHost.onWifi(ctx)) return false;
        // Also after one that went through: a full phone could not write that down, and would pair without end.
        long wait = Math.min(PAIR_AGAIN_MS << Math.min(Math.max(failed - 1, 0), 6), PAIR_AGAIN_MOST_MS);
        return SystemClock.elapsedRealtime() - triedAt >= wait;
    }

    private static boolean keyNeedsIt(Context ctx) {
        LinkFiles files = LinkFiles.of(ctx);
        return !PhoneLinkHost.paired(ctx) || files.has(LinkFiles.UNPAIRED)
                || ageing(ctx, LinkWifis.GOOD.equals(new LinkWifis(files).word(PhoneLinkHost.wifi(ctx))));
    }

    /**
     * A pairing also makes Android trust the access point it is made at. A home has
     * several, and the next start of the helper may find the phone at any of them, so
     * each is made good while a helper is there to do it: in every network where the
     * phone has done without a computer before, and where one stands now. A Wi-Fi
     * that the phone only comes by stays as it is, also when Android has asked there.
     *
     * <p>Not while Wireless debugging is on: up to Android 16 that is what makes
     * Android trust a place, the switching on, and there would be none.
     */
    private static boolean pointNeedsIt(Context ctx, boolean computer) {
        LinkWifis wifis = new LinkWifis(LinkFiles.of(ctx));
        PhoneLinkHost.Wifi wifi = PhoneLinkHost.wifi(ctx);
        return !LinkWifis.GOOD.equals(wifis.word(wifi)) && (computer || wifis.worked(wifi)) && !PhoneLinkHost.wirelessOn(ctx);
    }

    /**
     * Android drops a key from its list some time after it was paired, a week if
     * nobody has set anything else, however often it was used since. So it is paired
     * again when half of that is over. A pairing also makes Android trust the Wi-Fi
     * it is made on, so on one that it has not trusted so far it waits a little
     * longer, for the phone to come home.
     */
    private static boolean ageing(Context ctx, boolean trusted) {
        long lives = PhoneLinkHost.keyLives(ctx);
        long age = System.currentTimeMillis() - PhoneLinkHost.pairedAt(ctx);
        // Paired in the future: the clock was wrong then, or is now.
        return lives > 0 && (age < 0 || age > (trusted ? lives / 2 : lives / 4 * 3));
    }

    /**
     * Now and then: the pairing is mended, should the phone have forgotten it, and
     * made anew before the phone forgets it. A helper alone can do that. {@code start}:
     * when it is time and none is there, one is started for it.
     */
    static void keepPaired(Context ctx, boolean start) {
        LinkPhone phone = new LinkPhone(ctx);
        PhoneLinkHost.Wifi wifi = PhoneLinkHost.wifi(ctx);
        // A yes that came when nobody had a use for it any more would leave Wireless debugging on.
        if (LinkWifis.ASKED.equals(phone.wifis.word(wifi)) && !PhoneLinkHost.wirelessOnLoan(ctx) && phone.lateYes(wifi)) {
            phone.wifis.ran(wifi, false);
        }
        if (!PhoneLinkHost.helperHere(ctx)) {
            if (!start || !canPairNow(ctx) || !keyNeedsIt(ctx)
                    || !phone.hindrance(false).isEmpty() || !phone.start(false).isEmpty()) return;
        }
        // Left on by a helper that ended too early, and this app may not switch it itself.
        if (!PhoneLinkHost.canSwitch(ctx)) PhoneLinkHost.wirelessOffByHelper(ctx);
        readLists(ctx);
        pairSoon(ctx, false);
    }

    private static void pairIfNeeded(Context ctx, boolean computer) {
        LinkFiles files = LinkFiles.of(ctx);
        // The app's own process does this at "on", ":linux" when it runs: one of them at a time.
        try (RandomAccessFile f = new RandomAccessFile(files.file(".pairing"), "rw"); FileLock one = f.getChannel().tryLock()) {
            if (one == null || !PhoneLinkHost.helperHere(ctx)) return;
            // Android may know this place already, or this app may be off its list.
            readLists(ctx);
            if (!mayPair(ctx, computer)) return;
            boolean bySwitch = !PhoneLinkHost.wirelessOn(ctx);
            String no = pair(ctx, (name, password) -> PhoneLinkHost.pair(ctx, name, password, FIND_MS));
            triedAt = SystemClock.elapsedRealtime();
            if (no != null) PhoneLinkHost.step("not paired with the phone itself: " + no);
            failed = no == null && isPaired(ctx, bySwitch) ? 0 : failed + 1;
        } catch (IOException | OverlappingFileLockException e) {
            PhoneLinkHost.warn("pairing with the phone itself: " + e);
        }
    }

    /**
     * A pairing has gone through a moment ago, and Wireless debugging was switched on
     * for it, or was on already. False when that was to make this access point good
     * and has not: then it is not tried again so soon.
     */
    static boolean isPaired(Context ctx, boolean bySwitch) {
        LinkFiles files = LinkFiles.of(ctx);
        if (!files.on()) {
            // Switched off while it went on, and "off" found nothing to undo yet.
            files.write(LinkFiles.LEFT, "0");
            new LinkSetup(ctx).finishOff();
            return true;
        }
        files.remove(LinkFiles.UNPAIRED);
        // Android's own word for it, where the helper can tell. Android writes it down a moment later.
        Boolean said = PhoneLinkHost.wifiTrusted(ctx);
        for (int i = 0; i < 3 && bySwitch && Boolean.FALSE.equals(said); i++) {
            SystemClock.sleep(1_000);
            said = PhoneLinkHost.wifiTrusted(ctx);
        }
        boolean trusted = said == null ? bySwitch : said;
        new LinkWifis(files).paired(PhoneLinkHost.wifi(ctx), trusted);
        PhoneLinkHost.step("paired with the phone itself: from now on it starts its helper without a computer"
                + (trusted ? "" : ", but not on this Wi-Fi yet"));
        return trusted || !bySwitch;
    }

    /** The app's own half, once Android's door is open under this name: null when paired, else why not. */
    interface OwnHalf {
        String pair(String name, String password);
    }

    /** null once paired, else why not. */
    static String pair(Context ctx, OwnHalf app) throws IOException {
        Socket s = PhoneLinkHost.connect(ctx);
        if (s == null) return "no helper is there";
        boolean forAMoment = PhoneLinkHost.wirelessForAMoment(ctx);
        try {
            String name = "oadx-" + letters(8);
            String password = letters(12);
            // The number after "pair ok" is Wireless debugging's own port, not the door's.
            String said = ask(s, "pair " + name + " " + password, DOOR_MS);
            String failed = said.startsWith("pair ok") ? app.pair(name, password) : plain(said);
            if (said.startsWith("pair ok")) closeDoor(s);
            return failed;
        } finally {
            PhoneLinkHost.close(s);
            if (forAMoment) PhoneLinkHost.wirelessOff(ctx);
        }
    }

    /** The helper closes Android's door, and puts Wireless debugging back as it found it. */
    private static void closeDoor(Socket s) {
        try {
            ask(s, "unpair", ANSWER_MS);
        } catch (IOException gone) {
            // Android closes its door by itself, and the caller sees to the switch.
        }
    }

    private static String letters(int n) {
        String from = "abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";
        SecureRandom r = new SecureRandom();
        StringBuilder s = new StringBuilder(n);
        while (s.length() < n) s.append(from.charAt(r.nextInt(from.length())));
        return s.toString();
    }
}
