package com.ccrstech.openandroiddex.wmd;

import android.content.ClipData;
import android.content.ClipDescription;
import android.content.ClipboardManager;
import android.content.Context;
import android.net.Uri;
import android.os.Build;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.PersistableBundle;
import android.os.SystemClock;

import java.lang.reflect.Constructor;
import java.util.ArrayList;
import java.util.List;

/**
 * The phone's clipboard, for the computer's app windows: what the phone copies
 * goes up, what the computer copied comes down.
 *
 * <p>Only a process like this one can do it in the background. An app reads
 * the clipboard only while it has focus (Android 10 and later); the shell holds
 * READ_CLIPBOARD_IN_BACKGROUND, the permission that exists for exactly this.
 * Through the framework's ClipboardManager, made with {@link PhoneContext}: the
 * clipboard service's calls gained an argument in nearly every release, and each
 * release's ClipboardManager makes them the way that release wants.
 *
 * <p>One for the phone, not one per window: there is one clipboard. When to hand
 * what over is the computer's decision; this only says what the phone copied,
 * and sets what it is given. What it set itself is not said back.
 *
 * <p>It also lends itself to typing ({@link #lend}): characters no key types
 * reach an app as a paste, and the clipboard is given back what it held.
 *
 * <p>A picture or a file copied — a clip of content URIs: a gallery's "Copy
 * to clipboard", the share sheet's Copy — is said as what it is, for the
 * computer to take (AppOffers). Whoever reads a clip is granted its URIs by
 * the clipboard as it is handed over, and this process reads it as the
 * shell's package, so the shell may read them. Nothing is set the other way:
 * a file copied on the computer stays there.
 */
final class AppClipboard {

    interface Listener {
        void copied(String text);

        /** Pictures or files copied, by their content URIs: the shell's to read now. */
        void copied(List<AppOffers.Item> files);
    }

    /** The label a computer's text carries on the phone, where any app may read it. */
    private static final String LABEL = "Open Android DeX";
    /**
     * Said in the description of every clip set here: nobody copied this on the
     * phone. It is a computer's text, typed text on loan, or what the clipboard
     * held before that. Another server on this phone (AppServers) hears of each
     * change too, and must not take it for a copy: its computer would put it on
     * its own clipboard, over what the person has there.
     */
    private static final String NOT_COPIED = "com.ccrstech.openandroiddex.NOT_COPIED";
    /** Android's own name for a clip nobody should see on the screen: ClipDescription.EXTRA_IS_SENSITIVE, from Android 13 on. */
    private static final String SECRET = "android.content.extra.IS_SENSITIVE";
    /**
     * How long after this side sets the clipboard the same text is its own
     * arrival, not a copy. Only that long: the same text copied again later,
     * in an app, is a copy, and the computer's clipboard may hold something
     * else by then.
     */
    private static final long ECHO_MS = 2000;
    /**
     * How long typed text stays on the clipboard after its paste: a web page
     * takes its paste a moment after the key, from its own process.
     */
    private static final long LOAN_MS = 1000;

    private final ClipboardManager clipboard;
    private final Handler handler;
    private volatile Listener listener;
    /** What this side set last, and when, so its arrival is not sent back up as a copy. */
    private volatile String given;
    private volatile long givenAt;
    /** Typed text on loan to a paste, what the clipboard held before, and when it is given back. */
    private String lent;
    private ClipData lentFrom;
    private long loanEndsAt;

    private AppClipboard(ClipboardManager clipboard, Handler handler) {
        this.clipboard = clipboard;
        this.handler = handler;
    }

    /** Null on a phone where the shell may not use the clipboard; the windows then have none. */
    static AppClipboard open() {
        try {
            HandlerThread thread = new HandlerThread("apps-clipboard");
            thread.start();
            Handler handler = new Handler(thread.getLooper());
            Constructor<ClipboardManager> make =
                    ClipboardManager.class.getDeclaredConstructor(Context.class, Handler.class);
            make.setAccessible(true);
            AppClipboard c = new AppClipboard(make.newInstance(PhoneContext.get(), handler), handler);
            c.clipboard.addPrimaryClipChangedListener(c::changed);
            return c;
        } catch (Throwable t) {
            AppServer.log("no clipboard (" + t + ")");
            return null;
        }
    }

    void listen(Listener l) {
        listener = l;
    }

    private void changed() {
        ClipData clip = clip();
        if (clip != null && says(clip.getDescription(), NOT_COPIED)) return;
        List<AppOffers.Item> files = files(clip);
        if (!files.isEmpty()) {
            given = null;
            Listener l = listener;
            if (l != null) l.copied(files);
            return;
        }
        String text = read();
        if (text == null) return;
        // Every word of it within the window, not only the first: One UI tells
        // a listener of one set twice (seen on a Galaxy A13).
        if (text.equals(given) && SystemClock.uptimeMillis() - givenAt < ECHO_MS) return;
        given = null;
        Listener l = listener;
        if (l != null) l.copied(text);
    }

    String read() {
        try {
            ClipData clip = clipboard.getPrimaryClip();
            if (clip == null || clip.getItemCount() == 0) return null;
            CharSequence text = clip.getItemAt(0).getText();
            return text == null ? null : text.toString();
        } catch (Throwable t) {
            AppServer.log("cannot read the clipboard (" + t + ")");
            return null;
        }
    }

    /**
     * The computer's text, for the next paste. A {@code secret} one, which a
     * password manager there marked, keeps such a mark on the phone: Android 13
     * and later show nothing of it, and a keyboard can leave it out of what it
     * remembers.
     */
    synchronized void set(String text, boolean secret) {
        if (text == null || text.isEmpty()) return;
        // What the person copied replaces any loan: it is not given back over.
        lent = null;
        lentFrom = null;
        ClipData there = clip();
        if (there != null && text.equals(textOf(there)) && (!secret || says(there.getDescription(), SECRET))) return;
        ClipData clip = ClipData.newPlainText(LABEL, text);
        if (secret) mark(clip.getDescription(), SECRET);
        put(clip, text);
    }

    /**
     * Hold {@code text} for one paste — {@code paste} injects it — then give
     * the clipboard back what it held. Neither change goes up to the computer,
     * and a run of loans gives back what was there before the first.
     */
    synchronized void lend(String text, Runnable paste) {
        if (lent == null) lentFrom = clip();
        lent = text;
        put(ClipData.newPlainText(LABEL, text), text);
        paste.run();
        loanEndsAt = SystemClock.uptimeMillis() + LOAN_MS;
        handler.postDelayed(this::giveBackWhenDue, LOAN_MS);
    }

    /** The person pastes: what they copied, not text still on loan. */
    synchronized void giveBackNow() {
        if (lent != null) giveBack();
    }

    private synchronized void giveBackWhenDue() {
        if (lent != null && SystemClock.uptimeMillis() >= loanEndsAt) giveBack();
    }

    private void giveBack() {
        String was = lent;
        ClipData from = lentFrom;
        lent = null;
        lentFrom = null;
        // Copied over meanwhile, on the phone: that stays.
        if (!was.equals(read())) return;
        if (from != null) {
            put(from, textOf(from));
        } else if (Build.VERSION.SDK_INT >= 28) {
            try {
                clipboard.clearPrimaryClip();
            } catch (Throwable t) {
                AppServer.log("cannot clear the clipboard (" + t + ")");
            }
        }
    }

    private static boolean says(ClipDescription d, String mark) {
        return d != null && d.getExtras() != null && d.getExtras().getBoolean(mark);
    }

    private static void mark(ClipDescription d, String mark) {
        PersistableBundle extras = d.getExtras() == null ? new PersistableBundle() : new PersistableBundle(d.getExtras());
        extras.putBoolean(mark, true);
        d.setExtras(extras);
    }

    /** Set the clipboard without saying so: {@code text} is not sent back up as a copy, by this server or another. */
    private void put(ClipData clip, String text) {
        try {
            mark(clip.getDescription(), NOT_COPIED);
            given = text;
            givenAt = SystemClock.uptimeMillis();
            clipboard.setPrimaryClip(clip);
        } catch (Throwable t) {
            AppServer.log("cannot set the clipboard (" + t + ")");
        }
    }

    private ClipData clip() {
        try {
            return clipboard.getPrimaryClip();
        } catch (Throwable t) {
            return null;
        }
    }

    /** A clip's content URIs, each with what its item says besides, if any; none for text alone. */
    private static List<AppOffers.Item> files(ClipData clip) {
        List<AppOffers.Item> out = new ArrayList<>();
        for (int i = 0; clip != null && i < clip.getItemCount(); i++) {
            ClipData.Item item = clip.getItemAt(i);
            Uri uri = item.getUri();
            if (uri == null || !"content".equals(uri.getScheme())) continue;
            AppOffers.Item it = new AppOffers.Item();
            it.uri = uri.toString();
            CharSequence text = item.getText();
            if (text != null) it.text = text.toString();
            out.add(it);
        }
        return out;
    }

    private static String textOf(ClipData clip) {
        if (clip.getItemCount() == 0) return null;
        CharSequence text = clip.getItemAt(0).getText();
        return text == null ? null : text.toString();
    }
}
