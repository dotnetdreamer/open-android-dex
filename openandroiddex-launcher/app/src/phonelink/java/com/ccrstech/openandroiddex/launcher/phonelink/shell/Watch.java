package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import android.database.ContentObserver;
import android.database.Cursor;
import android.net.Uri;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;

import java.io.IOException;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.Future;

/**
 * What wakes the look at the phone's texts and people: Android's own notices,
 * so that nothing is asked while nothing happens.
 *
 * <p>The usual one, a ContentObserver, never hears a thing in this process:
 * ContentService takes it for a process the activity manager started, does not
 * find it there ("Failed to find PID") and drops the registration without a
 * word. (An app in the background would hear everything ten seconds late.) But
 * a Cursor that is held open is told by the provider itself, in the moment
 * something it is about changes: its own process watches for that. So each
 * store has one here, with no rows in it, for its notices alone.
 */
final class Watch {

    /** One change is several notices, and a burst of texts many: the first is looked at right away, the others share a look. */
    private static final long TEXTS_GAP_MS = 200;
    /** Address books are synced in hundreds of small steps. */
    private static final long PEOPLE_GAP_MS = 3000;
    /** A provider that went is asked for again after this long, then ever later. */
    private static final long AGAIN_MS = 250, AGAIN_MOST_MS = 60_000;

    interface Look {
        void texts();

        void people();

        /** The process that has the texts went. The one after it may have others: its owner can clear them, or put a backup back. */
        void gone();
    }

    /** A look to come; notices until then change nothing about it. */
    private final class Coming implements Runnable {
        private final Runnable look;
        private final long gap;
        private long last, due;

        Coming(Runnable look, long gap) {
            this.look = look;
            this.gap = gap;
            this.last = -gap;
        }

        void soon() {
            in(Math.max(0, last + gap - SystemClock.uptimeMillis()));
        }

        /** Not later than that; one that comes sooner already will do. */
        synchronized void in(long ms) {
            long at = SystemClock.uptimeMillis() + ms;
            if (h.hasCallbacks(this)) {
                if (due <= at) return;
                h.removeCallbacks(this);
            }
            due = at;
            h.postAtTime(this, at);
        }

        @Override
        public void run() {
            look.run();
            last = SystemClock.uptimeMillis();
        }
    }

    private final class Held {
        final Uri uri;
        final Coming look;
        Cursor cursor;

        Held(String uri, Coming look) {
            this.uri = Uri.parse(uri);
            this.look = look;
        }

        Void open() throws IOException {
            close();
            cursor = store.query(uri, new String[]{"_id"}, "1=0", null, null);
            cursor.registerContentObserver(new ContentObserver(h) {
                @Override
                public void onChange(boolean self) {
                    look.soon();
                }
            });
            return null;
        }

        void close() {
            if (cursor != null) cursor.close();
            cursor = null;
        }

        /** Opened again after its provider went, and looked at once: what changed meanwhile gave no notice. */
        void again(long wait) {
            h.postDelayed(() -> {
                if (stopped) return;
                try {
                    open();
                    look.soon();
                } catch (IOException | RuntimeException e) {
                    again(Math.min(2 * wait, AGAIN_MOST_MS));
                }
            }, wait);
        }
    }

    private final Store store;
    private final Handler h = new Handler(Looper.getMainLooper());
    private final List<Held> all = new ArrayList<>();
    private final Coming texts;
    private volatile boolean stopped;

    Watch(Store store, Look look) throws IOException {
        this.store = store;
        texts = new Coming(look::texts, TEXTS_GAP_MS);
        all.add(new Held("content://sms", texts));
        all.add(new Held("content://mms-sms/conversations?simple=true", texts));
        all.add(new Held("content://com.android.contacts/data/phones", new Coming(look::people, PEOPLE_GAP_MS)));
        Map<Held, Future<Void>> opening = new LinkedHashMap<>();
        for (Held x : all) opening.put(x, store.ask(x::open));
        for (Map.Entry<Held, Future<Void>> x : opening.entrySet()) {
            try {
                Store.of(x.getValue());
            } catch (IOException e) {
                // Texts without names are texts; without the texts there is nothing to do here.
                if (x.getKey().look == texts) throw e;
                x.getKey().again(AGAIN_MOST_MS);
            }
        }
        store.whenOneGoes(authority -> {
            look.gone();
            for (Held x : all) if (authority.equals(x.uri.getAuthority())) x.again(AGAIN_MS);
        });
    }

    /** One more look at the texts without a notice: something was half written at the last one, or it failed. */
    void textsIn(long ms) {
        texts.in(ms);
    }

    void stop() {
        stopped = true;
        store.whenOneGoes(authority -> { });
        h.removeCallbacksAndMessages(null);
        // On its own thread: a notice may be on its way.
        h.post(() -> {
            for (Held x : all) x.close();
        });
    }
}
