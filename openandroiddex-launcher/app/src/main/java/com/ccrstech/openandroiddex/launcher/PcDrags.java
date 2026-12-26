package com.ccrstech.openandroiddex.launcher;

import android.content.ClipData;
import android.content.ClipDescription;
import android.content.Context;
import android.content.Intent;
import android.database.Cursor;
import android.graphics.PixelFormat;
import android.hardware.display.DisplayManager;
import android.net.Uri;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.provider.OpenableColumns;
import android.view.Display;
import android.view.DragEvent;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.WindowManager;

import org.json.JSONArray;
import org.json.JSONObject;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Iterator;
import java.util.List;
import java.util.Map;

/**
 * A drag in one of the phone's apps, in its window on a computer, carried out
 * of that window onto the computer (doc/apps-on-pc.md, "Dragging out"): this
 * app's half.
 *
 * <p>Android tells every window on a display that a drag an app let go of —
 * a "global" one — has started there and when it ends, and gives what it
 * carries, with the right to read it, to the window it is dropped on. The
 * computer's half on the phone, the shell's app server, is no app, and Android
 * 14 gives no window to a process the activity manager did not start ("Unknown
 * pid"). So the window is this app's: one pixel at the top left of each app
 * window's display, out of everyone's way. When the computer's pointer leaves
 * its window with a drag held, the server moves the phone's pointer onto that
 * pixel and lets go, and the drop is this window's.
 *
 * <p>The pixel takes no touch and shows nothing while no drag is under way —
 * fully transparent and untouchable, a window Android lets every touch pass
 * through. It takes one only from the moment a drag starts until it ends, when
 * the drag has the pointer anyway.
 *
 * <p>Up to Android 16 the pixel is a presentation window. Android 17 hides
 * every other app's activities on a display that shows a presentation: with no
 * activity of this app's on screen (no desktop running) the window's own app
 * was never shown, and its window on the computer waited on "Opening on …" for
 * good. There it is an overlay, which hides nothing beneath it, for as long as
 * the server has this app let draw over others (its LauncherOverlay), and none
 * where it has not: dragging out stops, the window does not. An overlay has a
 * cost of its own: Android hides every app's overlays while an app that wants
 * none is on screen — the Files app, Settings, a prompt such as "Allow wireless
 * debugging" — so a drag out of those is not heard on Android 17. Nor would a
 * presentation be that came only at the hand-over: Android 17 tells no window
 * that comes while a drag is under way that it started (tried, 2026-10-31).
 *
 * <p>The phone's own screen, shown in a window on the computer
 * (doc/phone-screen.md), is a display like any other here, with two
 * differences. It takes no presentation, so the pixel is an overlay there on
 * every Android. And its corner lies under the status bar, which would have the
 * drop: the server says where the pixel goes instead. Every event and answer
 * that the pointer follows says where the pixel is, as Android has laid it out.
 *
 * <p>Two servers may watch at once: the app's, and the one of a window of the
 * phone's own screen, or those of two computers that both show that screen.
 * Every event is numbered and kept for a while, and each server says how far it
 * has heard, so none takes a drag from another; a display's pixel stays until
 * the last server that watches it is through with it, or has gone without a
 * word ({@link #SILENT_MS}).
 *
 * <p>What is dropped is handed on, not kept: each content URI granted to the
 * shell (for {@link #GRANT_MS}, then taken back), which reads it itself, and
 * the items — with their names and sizes, which this app may ask for — said
 * to the server as an event ({@link AppsProvider}'s {@code drag.events}).
 * Android 12 and later: the drop and its read permission come through the
 * platform's own content listener, no hidden call.
 *
 * <p>The same pixel carries files the other way, into the app (doc/apps-on-pc.md,
 * "Dropping files"): a drop on the computer's window, its files staged in this
 * app's cache ({@link DropsProvider}), arms it ({@link #arm}), and the server
 * presses on it. That press starts a drag of them, as a drag out of another
 * app would be — global, with the right to read them — which the server
 * carries to where the computer's pointer let go and lets go of, so the app
 * there takes them as it takes any drop. Its events say {@code ours}, and how
 * it ended says whether the app took them.
 */
final class PcDrags {

    static final String SHELL_PACKAGE = "com.android.shell";
    /**
     * WindowManager.LayoutParams.TYPE_PRESENTATION, hidden by name: a window on
     * a public presentation display, which every app window's display is, and
     * which any app may add — no overlay permission, and not one of the windows
     * Android hides while Settings shows.
     */
    private static final int TYPE_PRESENTATION = WindowManager.LayoutParams.FIRST_SYSTEM_WINDOW + 37;
    /**
     * Android 17, by number: the first that hides the apps under a
     * presentation (see the class comment), and so the first where the
     * pixel is an overlay only. Said to the server as {@code drag.caps}.
     */
    static final int OVERLAY_ONLY_FROM = 37;
    /** How long the shell may read what was dropped: the computer copies it as it is dropped there. */
    private static final long GRANT_MS = 15 * 60_000L;
    private static final int EVENTS_MAX = 64;
    /** A server that has not asked for this long is no more: a living one asks every 10 s. */
    static final long SILENT_MS = 30_000;

    private static PcDrags instance;

    private final Context app;
    private final Handler main = new Handler(Looper.getMainLooper());
    /** By display id. Changed on the main thread; the server's calls list it. */
    private final Map<Integer, Catcher> catchers = new java.util.concurrent.ConcurrentHashMap<>();
    /** What the drags did last, each with its number, {@code n}. */
    private final ArrayDeque<JSONObject> events = new ArrayDeque<>();
    /** The last event's number. They begin where those of this app's process before this one cannot have come. Under {@code events}. */
    private long last = SystemClock.elapsedRealtime();
    /** The last one given to a server from before the numbers. Under {@code events}. */
    private long given = last;
    /** How many displays have been watched so far: a server that waits for events asks again, of the new one too. Under {@code events}. */
    private int watched;
    /** When each server last asked for anything, by the name it gives itself; one from before the names has none. */
    private final Map<String, Long> askedAt = new java.util.concurrent.ConcurrentHashMap<>();
    /** What was granted to the shell, and until when. Main thread. */
    private final List<Grant> grants = new ArrayList<>();

    private static final class Grant {
        final Uri uri;
        final long until;

        Grant(Uri uri, long until) {
            this.uri = uri;
            this.until = until;
        }
    }

    static synchronized PcDrags get(Context ctx) {
        if (instance == null) instance = new PcDrags(ctx.getApplicationContext());
        return instance;
    }

    private PcDrags(Context app) {
        this.app = app;
        app.getSystemService(DisplayManager.class).registerDisplayListener(new DisplayManager.DisplayListener() {
            @Override
            public void onDisplayAdded(int displayId) {
            }

            @Override
            public void onDisplayRemoved(int displayId) {
                // The window went with its display: nothing to take down.
                catchers.remove(displayId);
            }

            @Override
            public void onDisplayChanged(int displayId) {
            }
        }, main);
    }

    /**
     * A catcher on {@code displayId} for the server {@code by}, its pixel at
     * ({@code x}, {@code y}); one that is there already goes to that place.
     * Main thread. Null when it is there, else why not.
     */
    String watch(int displayId, int x, int y, String by) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return "dragging out needs Android 12";
        synchronized (events) {
            watched++;
            events.notifyAll();
        }
        asks(by);
        Catcher there = catchers.get(displayId);
        if (there != null) {
            there.servers.add(by);
            if (there.lp.x != x || there.lp.y != y) {
                there.lp.x = x;
                there.lp.y = y;
                relayout(there);
            }
            return null;
        }
        Display d = app.getSystemService(DisplayManager.class).getDisplay(displayId);
        if (d == null) return "no display " + displayId;
        String refused = null;
        // A presentation window first: no permission to ask for. Where it is
        // refused, an overlay, if this app may draw over others. From Android
        // 17 an overlay only: a presentation there hides the window's own app.
        // And on the phone's own screen, which takes no presentation.
        boolean overlayOnly = Build.VERSION.SDK_INT >= OVERLAY_ONLY_FROM || displayId == Display.DEFAULT_DISPLAY;
        int[] types = overlayOnly
                ? new int[]{WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY}
                : new int[]{TYPE_PRESENTATION, WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY};
        for (int type : types) {
            if (type == WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY && !android.provider.Settings.canDrawOverlays(app)) {
                if (overlayOnly) refused = "this app may not draw over other apps";
                break;
            }
            try {
                Context window = app.createDisplayContext(d).createWindowContext(type, null);
                WindowManager wm = window.getSystemService(WindowManager.class);
                WindowManager.LayoutParams lp = new WindowManager.LayoutParams(1, 1, type,
                        WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE
                                | WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE
                                | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN
                                | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
                        PixelFormat.TRANSLUCENT);
                at(lp, x, y);
                lp.alpha = 0f;
                lp.setTitle("Open Android DeX drop");
                Catcher c = new Catcher(window, displayId, wm, lp);
                wm.addView(c, lp);
                c.servers.add(by);
                catchers.put(displayId, c);
                main.removeCallbacks(forget);
                main.postDelayed(forget, SILENT_MS);
                DexLog.step("drags", "catching drags on display " + displayId
                        + (type == TYPE_PRESENTATION ? "" : ", as an overlay"));
                return null;
            } catch (RuntimeException e) {
                refused = String.valueOf(e);
                DexLog.warn("drags", "no window on display " + displayId + " (type " + type + "): " + e);
            }
        }
        return refused != null ? refused : "this app may not put a window there";
    }

    /** At that point of the whole screen, a camera's cut-out and all: not of what Android leaves an app beside it. */
    private static void at(WindowManager.LayoutParams lp, int x, int y) {
        lp.gravity = Gravity.TOP | Gravity.LEFT;
        lp.x = x;
        lp.y = y;
        lp.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS;
    }

    /** The display's window has closed, for the server {@code by}. Its pixel goes with the last server's. Main thread. */
    void unwatch(int displayId, String by) {
        Catcher c = catchers.get(displayId);
        if (c == null) return;
        c.servers.remove(by);
        takeDownUnwatched(c);
    }

    /** Servers whose process was ended unwatch nothing: they are looked for as long as there is a pixel. */
    private final Runnable forget = new Runnable() {
        @Override
        public void run() {
            for (Catcher c : new ArrayList<>(catchers.values())) takeDownUnwatched(c);
            if (!catchers.isEmpty()) main.postDelayed(this, SILENT_MS);
        }
    };

    private void asks(String by) {
        askedAt.put(by, SystemClock.uptimeMillis());
    }

    private void takeDownUnwatched(Catcher c) {
        long silentSince = SystemClock.uptimeMillis() - SILENT_MS;
        askedAt.values().removeIf(at -> at < silentSince);
        c.servers.retainAll(askedAt.keySet());
        if (!c.servers.isEmpty() || !catchers.remove(c.display, c)) return;
        removeSource(c);
        try {
            c.wm.removeViewImmediate(c);
        } catch (RuntimeException ignored) {
            // the display, and the window with it, went first
        }
    }

    /**
     * Files the computer dropped on the app on {@code displayId}, staged as
     * {@code batch}: the next press on this display's corner starts a drag of
     * them. What it lands on is said: {@code "overlay"} or {@code "pixel"}.
     * Main thread. Null and why not, in {@code why[0]}, when nothing is armed.
     *
     * <p>Where this app may draw over others, the press lands on an overlay of
     * its own, put up for it: on Android 12 an app's window sat above the
     * presentation pixel while its opening was still being revealed (an
     * animation leash, seen on a Galaxy A13 for seconds on end), and a press
     * meant for the pixel went to the app. An app that hides overlays (Files,
     * Settings) hides that one too, so {@code pixel} asks for the pixel
     * itself, which is touchable from now and shown, as for a drag's own drop.
     */
    String arm(int displayId, String batch, JSONArray files, boolean pixel, String[] why) {
        Catcher c = catchers.get(displayId);
        if (c == null) return refuse(why, "no window on display " + displayId);
        if (c.dragging) return refuse(why, "a drag is under way there");
        ClipData clip = DropsProvider.clip(app, batch, files);
        if (clip == null) return refuse(why, "none of the files is here");
        removeSource(c);
        c.armed = clip;
        boolean overlay = c.lp.type == WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY;
        if (!pixel && !overlay && android.provider.Settings.canDrawOverlays(app) && putSource(c)) return "overlay";
        c.lp.flags &= ~WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE;
        c.lp.alpha = 1f;
        relayout(c);
        return "pixel";
    }

    private static String refuse(String[] why, String reason) {
        why[0] = reason;
        return null;
    }

    /** No press came, or no drag: the corner goes back to letting every touch through. Main thread. */
    void disarm(int displayId) {
        Catcher c = catchers.get(displayId);
        if (c == null || c.armed == null) return;
        c.armed = null;
        removeSource(c);
        if (c.dragging) return;
        c.lp.flags |= WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE;
        c.lp.alpha = 0f;
        relayout(c);
    }

    /** One pixel's overlay at the corner of {@code c}'s display, touchable, for a drop in's press. Main thread. */
    private boolean putSource(Catcher c) {
        Display d = app.getSystemService(DisplayManager.class).getDisplay(c.display);
        if (d == null) return false;
        try {
            int type = WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY;
            Context window = app.createDisplayContext(d).createWindowContext(type, null);
            WindowManager wm = window.getSystemService(WindowManager.class);
            WindowManager.LayoutParams lp = new WindowManager.LayoutParams(1, 1, type,
                    WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE
                            | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN
                            | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
                    PixelFormat.TRANSLUCENT);
            at(lp, c.lp.x, c.lp.y);
            lp.setTitle("Open Android DeX drop in");
            Source s = new Source(window, c, wm);
            wm.addView(s, lp);
            c.source = s;
            return true;
        } catch (RuntimeException e) {
            DexLog.warn("drags", "no overlay for a drop in on display " + c.display + ": " + e);
            return false;
        }
    }

    private void removeSource(Catcher c) {
        Source s = c.source;
        if (s == null) return;
        c.source = null;
        try {
            s.wm.removeViewImmediate(s);
        } catch (RuntimeException ignored) {
            // the display, and the window with it, went first
        }
    }

    /**
     * What happened on {@code displays} (null: on all) after the event numbered
     * {@code after}, put into {@code out}, waiting up to {@code waitMs} for
     * something to. The last event's number: how far the server {@code by} has
     * heard now, and says next time. Any thread but the main one. One that says
     * no number (below 0) has heard what was given to one like it.
     */
    long events(String by, java.util.Set<Integer> displays, long after, long waitMs, JSONArray out) {
        long until = SystemClock.uptimeMillis() + waitMs;
        asks(by);
        try {
            synchronized (events) {
                int then = watched;
                long heard = after < 0 ? given : after;
                while (true) {
                    for (JSONObject e : events) {
                        if (e.optLong("n") <= heard) continue;
                        if (displays == null || displays.contains(e.optInt("display", -1))) out.put(e);
                    }
                    heard = last;
                    if (after < 0) given = last;
                    long left = until - SystemClock.uptimeMillis();
                    if (out.length() > 0 || left <= 0 || watched != then) return last;
                    try {
                        events.wait(left);
                    } catch (InterruptedException e) {
                        Thread.currentThread().interrupt();
                        return last;
                    }
                }
            }
        } finally {
            asks(by);
        }
    }

    /** The last event's number: a server that begins to watch now hears what comes after it. */
    long last() {
        synchronized (events) {
            return last;
        }
    }

    /** The displays this app has a window on: one ended with this app's process is asked for again. */
    JSONArray watching() {
        JSONArray a = new JSONArray();
        for (Integer d : catchers.keySet()) a.put(d);
        return a;
    }

    void event(JSONObject j) {
        synchronized (events) {
            try {
                j.put("n", ++last);
            } catch (org.json.JSONException ignored) {
                // a whole number is always taken
            }
            while (events.size() >= EVENTS_MAX) events.pollFirst();
            events.addLast(j);
            events.notifyAll();
        }
    }

    // ── a drag, as one display's window hears it (main thread) ──

    private void started(Catcher c, ClipDescription desc) {
        if (c.dragging) return;
        c.dragging = true;
        // Touchable now, and shown, so the server's drop can land: Android
        // gives input to no window with nothing in it to see.
        c.lp.flags &= ~WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE;
        c.lp.alpha = 1f;
        relayout(c);
        JSONObject j = new JSONObject();
        try {
            JSONArray mimes = new JSONArray();
            for (int i = 0; desc != null && i < desc.getMimeTypeCount(); i++) mimes.put(desc.getMimeType(i));
            j.put("k", "started").put("display", c.display).put("mimes", mimes).put("at", place(c));
            if (desc != null && desc.getLabel() != null) j.put("label", desc.getLabel().toString());
            if (c.ours) j.put("ours", true);
        } catch (Exception ignored) {
        }
        event(j);
    }

    /** Where {@code v} is on its display, as Android laid it out: [x, y]. */
    private static JSONArray place(View v) {
        int[] at = new int[2];
        v.getLocationOnScreen(at);
        return new JSONArray().put(at[0]).put(at[1]);
    }

    /** Where the press goes that starts the drag armed on {@code displayId} ({@link #arm}); null with none. Main thread. */
    JSONArray armedAt(int displayId) {
        Catcher c = catchers.get(displayId);
        return c == null || c.armed == null ? null : place(c.source != null ? c.source : c);
    }

    private void ended(Catcher c, boolean result) {
        if (!c.dragging) return;
        c.dragging = false;
        boolean ours = c.ours;
        c.ours = false;
        c.lp.flags |= WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE;
        c.lp.alpha = 0f;
        relayout(c);
        if (ours) removeSource(c);
        JSONObject j = new JSONObject();
        try {
            j.put("k", "ended").put("display", c.display).put("result", result);
            if (ours) j.put("ours", true);
        } catch (Exception ignored) {
        }
        event(j);
    }

    /**
     * The server pressed on the armed corner, {@code from} — the pixel or the
     * overlay put up for the press: the drag of the computer's files starts
     * there. Global, so it may leave this app, and with the right to read them
     * going to whichever app takes it. The pixel hears it start and end.
     */
    private void startDropIn(Catcher c, View from) {
        ClipData clip = c.armed;
        c.armed = null;
        c.ours = true;
        boolean started = false;
        try {
            started = from.startDragAndDrop(clip, new View.DragShadowBuilder(from), null,
                    View.DRAG_FLAG_GLOBAL | View.DRAG_FLAG_GLOBAL_URI_READ);
        } catch (RuntimeException e) {
            DexLog.warn("drags", "no drag of the computer's files on display " + c.display + ": " + e);
        }
        if (started) return;
        c.ours = false;
        removeSource(c);
        c.lp.flags |= WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE;
        c.lp.alpha = 0f;
        relayout(c);
        JSONObject j = new JSONObject();
        try {
            j.put("k", "refused").put("display", c.display).put("ours", true);
        } catch (Exception ignored) {
        }
        event(j);
    }

    private void relayout(Catcher c) {
        try {
            c.wm.updateViewLayout(c, c.lp);
        } catch (RuntimeException e) {
            DexLog.warn("drags", "display " + c.display + ": " + e);
        }
    }

    /**
     * Dropped here: what it carries, each URI the shell's to read. Its read
     * permission is this app's for now (the platform took it as it called the
     * listener), and a holder of one may pass it on.
     */
    private void dropped(Catcher c, ClipData clip) {
        expireGrants();
        JSONObject j = new JSONObject();
        try {
            JSONArray items = new JSONArray();
            for (int i = 0; clip != null && i < clip.getItemCount(); i++) {
                ClipData.Item it = clip.getItemAt(i);
                JSONObject item = new JSONObject();
                Uri uri = it.getUri();
                if (uri != null && "content".equals(uri.getScheme())) {
                    item.put("uri", uri.toString());
                    try {
                        app.grantUriPermission(SHELL_PACKAGE, uri, Intent.FLAG_GRANT_READ_URI_PERMISSION);
                        grants.add(new Grant(uri, SystemClock.uptimeMillis() + GRANT_MS));
                    } catch (RuntimeException e) {
                        item.put("grant", String.valueOf(e));
                        DexLog.warn("drags", "could not hand " + uri.getAuthority() + " to the shell: " + e);
                    }
                    describe(uri, item);
                } else if (uri != null) {
                    item.put("uri", uri.toString());
                }
                CharSequence text = it.getText();
                if (text != null) item.put("text", text.toString());
                if (item.length() > 0) items.put(item);
            }
            j.put("k", "dropped").put("display", c.display).put("items", items);
            if (clip != null && clip.getDescription().getLabel() != null) {
                j.put("label", clip.getDescription().getLabel().toString());
            }
        } catch (Exception e) {
            DexLog.warn("drags", "a drop on display " + c.display + ": " + e);
        }
        event(j);
    }

    /** Its type, name and size, as its provider says them: this app may ask. */
    private void describe(Uri uri, JSONObject item) {
        try {
            String mime = app.getContentResolver().getType(uri);
            if (mime != null) item.put("mime", mime);
        } catch (Exception ignored) {
        }
        try (Cursor cur = app.getContentResolver().query(uri,
                new String[]{OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE}, null, null, null)) {
            if (cur != null && cur.moveToFirst()) {
                int name = cur.getColumnIndex(OpenableColumns.DISPLAY_NAME);
                int size = cur.getColumnIndex(OpenableColumns.SIZE);
                if (name >= 0 && !cur.isNull(name)) item.put("name", cur.getString(name));
                if (size >= 0 && !cur.isNull(size)) item.put("size", cur.getLong(size));
            }
        } catch (Exception e) {
            DexLog.warn("drags", "no name for " + uri.getAuthority() + ": " + e);
        }
    }

    /** What the shell may still read and no longer needs to. */
    private void expireGrants() {
        long now = SystemClock.uptimeMillis();
        for (Iterator<Grant> i = grants.iterator(); i.hasNext(); ) {
            Grant g = i.next();
            if (g.until > now) continue;
            i.remove();
            try {
                app.revokeUriPermission(SHELL_PACKAGE, g.uri, Intent.FLAG_GRANT_READ_URI_PERMISSION);
            } catch (RuntimeException ignored) {
            }
        }
        if (!grants.isEmpty()) {
            main.removeCallbacks(expire);
            main.postDelayed(expire, GRANT_MS);
        }
    }

    private final Runnable expire = this::expireGrants;

    /** One display's pixel: it hears every drag there, and takes the one the server drops on it. */
    @android.annotation.TargetApi(Build.VERSION_CODES.S)
    private final class Catcher extends View {
        final int display;
        final WindowManager wm;
        final WindowManager.LayoutParams lp;
        /** The servers that watch this display, by name. */
        final java.util.Set<String> servers = new java.util.HashSet<>();
        boolean dragging;
        /** The computer's files, for a drag the next press starts ({@link #arm}). */
        ClipData armed;
        /** The overlay put up for that press, if it is not on this pixel. */
        Source source;
        /** The drag under way is that one. */
        boolean ours;

        Catcher(Context ctx, int display, WindowManager wm, WindowManager.LayoutParams lp) {
            super(ctx);
            this.display = display;
            this.wm = wm;
            this.lp = lp;
            // The platform's own way in for a drop: it takes the read
            // permission the drag carries, then hands the content over.
            // Every type there is — "*/*" itself it refuses.
            setOnReceiveContentListener(new String[]{"application/*", "audio/*", "font/*", "image/*",
                    "message/*", "model/*", "multipart/*", "text/*", "video/*"}, (v, payload) -> {
                dropped(this, payload.getClip());
                return null;
            });
        }

        @Override
        public boolean onTouchEvent(MotionEvent e) {
            if (armed == null || source != null || e.getActionMasked() != MotionEvent.ACTION_DOWN) return false;
            startDropIn(this, this);
            return true;
        }

        @Override
        public boolean onDragEvent(DragEvent e) {
            switch (e.getAction()) {
                case DragEvent.ACTION_DRAG_STARTED:
                    started(this, e.getClipDescription());
                    break;
                case DragEvent.ACTION_DRAG_ENDED:
                    ended(this, e.getResult());
                    break;
                default:
            }
            return super.onDragEvent(e);
        }
    }

    /**
     * Whether the overlay armed on {@code displayId} has drawn, waiting up to
     * {@code ms}: a window takes no touch before it has. True where the pixel
     * itself was armed. Any thread but the main one.
     */
    boolean sourceDrawn(int displayId, long ms) {
        Catcher c = catchers.get(displayId);
        Source s = c == null ? null : c.source;
        if (s == null) return true;
        try {
            return s.drawn.await(ms, java.util.concurrent.TimeUnit.MILLISECONDS);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            return false;
        }
    }

    /** The overlay put up at a display's corner for one drop in's press ({@link #arm}): the drag starts on it. */
    private final class Source extends View {
        final Catcher catcher;
        final WindowManager wm;
        final java.util.concurrent.CountDownLatch drawn = new java.util.concurrent.CountDownLatch(1);

        Source(Context ctx, Catcher catcher, WindowManager wm) {
            super(ctx);
            this.catcher = catcher;
            this.wm = wm;
            setWillNotDraw(false);
        }

        @Override
        protected void onDraw(android.graphics.Canvas canvas) {
            drawn.countDown();
        }

        @Override
        public boolean onTouchEvent(MotionEvent e) {
            if (catcher.armed == null || catcher.source != this || e.getActionMasked() != MotionEvent.ACTION_DOWN) return false;
            startDropIn(catcher, this);
            return true;
        }
    }
}
