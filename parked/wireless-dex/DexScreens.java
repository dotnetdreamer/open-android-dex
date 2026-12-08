package com.ccrstech.openandroiddex.launcher;

import android.content.AttributionSource;
import android.content.Context;
import android.content.ContextWrapper;
import android.content.pm.ApplicationInfo;
import android.graphics.PointF;
import android.graphics.RectF;
import android.hardware.display.DisplayManager;
import android.net.wifi.p2p.WifiP2pManager;
import android.os.Binder;
import android.os.Build;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.IBinder;
import android.os.Looper;
import android.os.Parcel;
import android.os.RemoteException;
import android.util.SparseArray;
import android.view.Display;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collection;
import java.util.Collections;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.Executor;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.regex.Pattern;

/**
 * Two Samsung DeX desktops at once: one on a monitor on the cable, one on a
 * wireless screen (a Miracast receiver: a TV, a dongle, a Windows PC's
 * "Projecting to this PC"), with the one mouse crossing from one screen to
 * the other. Run inside {@link PhoneHelper}, as the shell; the app's Settings
 * page asks for it line by line (doc/two-screens.md).
 *
 * <p><b>Why the helper.</b> One UI's own menus refuse a wireless DeX while
 * DeX runs on a cable, but the display service itself does not: Samsung's
 * {@code connectWifiDisplayWithConfig} with {@code MODE_WIRELESS_DEX} starts
 * a second DeX desktop on the receiver. The calls need
 * CONFIGURE_WIFI_DISPLAY (the scan and the connection), MANAGE_DISPLAYS (the
 * arrangement) and NETWORK_SETTINGS (a saved Wi-Fi Direct key dropped): the
 * shell holds all three, no app is given any of them. The display service's
 * own interface and its parcels, called by reflection: nothing of Samsung's
 * is linked into the app.
 *
 * <p><b>The phone's Wireless display setting.</b> The display service scans
 * only while Android's Wireless display feature is on (Settings.Global
 * {@code wifi_display_on}); One UI keeps the setting off and Smart View
 * turns the feature on for itself. So a scan here turns the setting on
 * first, as the shell may, and notes what the setting was in a file of the
 * shell's own ({@link Platform#journal}); once nothing needs the setting any
 * more (no scan, no attempt, no wireless screen on) the setting is put back.
 * Never while a wireless screen is on: Android ends a wireless display the
 * moment the setting goes off. A helper that ended before putting the setting
 * back (the phone restarted, adbd stopped) leaves the note behind, and the
 * next helper puts the setting back when it starts ({@link #recover}).
 *
 * <p><b>The scan stays on until the connection settles.</b> A connection
 * asked for right after the scan stopped fails with Samsung's code 6: the
 * scan's end stops Wi-Fi Direct's discovery underneath the connection. So
 * the scan this helper started runs on through the attempt and stops only
 * once the attempt is over, either way, and Samsung moves from one to the
 * other itself.
 *
 * <p><b>Whose screen it is.</b> A connection counts as this helper's only
 * when the display service names the receiver asked for as its connected
 * one and a wireless display that was not there before the attempt has come
 * up, its unique id naming that receiver ({@code wifi:<address>}). A wireless
 * screen someone else connected (Samsung's own Smart View, say) is reported,
 * never taken for ours.
 *
 * <p><b>A receiver that was cast to before.</b> Seen with a Galaxy S25 Ultra
 * and Windows' receiver (doc/dex-cast.md, "A phone that cast before"): the
 * second cast fails, because the phone joins with the Wi-Fi Direct key it
 * saved the first time and the receiver no longer takes that key. So when
 * Samsung says no and the phone has a saved Wi-Fi Direct group whose owner is
 * that receiver, the group is deleted and the connection asked for once
 * more: the receiver and the phone then agree on a new key, as on the first
 * cast. Without such a group there is nothing to drop and no second try.
 *
 * <p><b>The arrangement.</b> Android 16's display topology (which side of
 * which screen each screen sits on) decides where the mouse crosses. The
 * moving screen is put against one side of its anchor, lined up at the
 * start, the middle or the end of that side; a third screen in the way (the
 * phone's own, on a phone that lists it) is moved to the anchor's other
 * side. Android makes the result a valid topology itself
 * ({@code DisplayTopology.rearrange}), and the result is read back.
 */
final class DexScreens {

    /** android.view.Display types. */
    static final int TYPE_INTERNAL = 1;
    static final int TYPE_EXTERNAL = 2;
    static final int TYPE_WIFI = 3;
    static final int TYPE_OVERLAY = 4;
    static final int TYPE_VIRTUAL = 5;

    /** WifiDisplayStatus's feature states: no Wireless display here, Wi-Fi off, the setting off, on. */
    static final int FEATURE_UNAVAILABLE = 0;
    static final int FEATURE_DISABLED = 1;
    static final int FEATURE_OFF = 2;
    static final int FEATURE_ON = 3;
    /** WifiDisplayStatus's states of the active display. */
    static final int NOT_CONNECTED = 0;
    static final int CONNECTING = 1;
    static final int CONNECTED = 2;
    /** SemWifiDisplayConfig's mode for a DeX desktop on the receiver (not a mirror of the phone). */
    static final int MODE_WIRELESS_DEX = 2;

    /** The attempt's states, as the app is told them. */
    static final String NONE = "none";
    static final String STARTING = "connecting";
    static final String ON = "connected";
    static final String FAILED = "failed";
    static final String ENDED = "ended";

    /**
     * How long one connection may take before it is called off. A Windows PC
     * asks its person Yes or No first, and a TV may show a PIN: a person has
     * to walk over.
     */
    static final long CONNECT_MS = 75_000;
    /** After Android says connected: how long its new display may take. */
    static final long DISPLAY_MS = 20_000;
    /** Between dropping a saved Wi-Fi Direct key and the second try. */
    static final long RETRY_PAUSE_MS = 2_000;
    /** A scan nobody asks about for this long (the page left without saying so) stops. */
    static final long IDLE_SCAN_MS = 30_000;
    /** How often the watch looks while a scan or an attempt runs. */
    static final long TICK_MS = 500;
    /** A moved screen counts as against its anchor within this much (dp). */
    static final float TOUCH_DP = 1.5f;

    static final Pattern ADDRESS = Pattern.compile("[0-9a-f]{2}(:[0-9a-f]{2}){5}");
    static final List<String> SIDES = Arrays.asList("left", "top", "right", "bottom");
    static final List<String> ALIGNS = Arrays.asList("start", "center", "end");

    /** One display Android has: android.view.DisplayInfo's own words. */
    static final class Screen {
        final int id;
        final int type;
        final String uniqueId;
        final String name;
        final int width;
        final int height;
        final int dpi;
        final int layerStack;
        final int flags;

        Screen(int id, int type, String uniqueId, String name, int width, int height, int dpi, int layerStack, int flags) {
            this.id = id;
            this.type = type;
            this.uniqueId = uniqueId == null ? "" : uniqueId;
            this.name = name == null ? "" : name;
            this.width = width;
            this.height = height;
            this.dpi = dpi;
            this.layerStack = layerStack;
            this.flags = flags;
        }
    }

    /** One wireless screen the phone knows: found by the scan now, remembered from before, or both. */
    static final class Receiver {
        final String address;
        final String name;
        final boolean available;
        final boolean remembered;

        Receiver(String address, String name, boolean available, boolean remembered) {
            this.address = address == null ? "" : address.toLowerCase(Locale.ROOT);
            this.name = name == null ? "" : name;
            this.available = available;
            this.remembered = remembered;
        }
    }

    /** android.hardware.display.WifiDisplayStatus, in the words used here. */
    static final class Wfd {
        final int feature;
        final int scan;
        final int state;
        /** The active (connecting or connected) receiver; "" with none. */
        final String address;
        final String name;
        final List<Receiver> receivers;

        Wfd(int feature, int scan, int state, String address, String name, List<Receiver> receivers) {
            this.feature = feature;
            this.scan = scan;
            this.state = state;
            this.address = address == null ? "" : address.toLowerCase(Locale.ROOT);
            this.name = name == null ? "" : name;
            this.receivers = receivers;
        }
    }

    /** The display topology: each display's bounds in dp ({left, top, right, bottom}), and the primary one. */
    static final class Layout {
        final int primary;
        final Map<Integer, float[]> bounds;

        Layout(int primary, Map<Integer, float[]> bounds) {
            this.primary = primary;
            this.bounds = bounds;
        }
    }

    /** What Samsung says about one connection: on a binder thread. */
    interface Outcome {
        void success();

        void failure(int code);
    }

    /** Android's side: the display service as the shell here ({@link Shell}), a stand-in in tests. */
    interface Platform {
        /** Samsung's wireless DeX call is on this phone; nothing else is asked without it. */
        boolean wirelessDex();

        Wfd wfd() throws Exception;

        List<Screen> screens() throws Exception;

        void startScan() throws Exception;

        void stopScan() throws Exception;

        /** Asks for a DeX desktop on {@code address}; the answer comes to {@code outcome}, maybe never. */
        void connect(String address, Outcome outcome) throws Exception;

        void disconnect() throws Exception;

        /** The phone's saved Wi-Fi Direct groups owned by {@code address}, deleted: how many; -1 when the phone would not tell. */
        int forgetGroups(String address);

        /** Null on an Android with no display topology. */
        Layout layout() throws Exception;

        /** Every display's new top-left corner (dp), made a valid topology by Android and set. */
        void place(Map<Integer, float[]> topLefts) throws Exception;

        /** Settings.Global {@code wifi_display_on} as {@code settings get} says it ("null" when unset). */
        String setting() throws Exception;

        /** {@code wifi_display_on} set to {@code value}; "null" deletes it, as it was before anyone set it. */
        void setting(String value) throws Exception;

        /** What {@code wifi_display_on} was before this helper turned it on; null when no note is kept. */
        String journal();

        /** The note written ({@code value}) or removed (null). */
        void journal(String value) throws Exception;

        long now();

        void sleep(long ms);
    }

    private final Platform p;
    /** A thread of its own watches while a scan or an attempt runs; off in tests, which call {@link #step}. */
    private final boolean background;
    private Thread watch;

    private boolean scanning;
    /** When the app last asked anything: a scan nobody asks about stops ({@link #IDLE_SCAN_MS}). */
    private long askedAt;

    private String attempt = NONE;
    private String target = "";
    private String targetName = "";
    /** The displays there before the attempt: the new wireless one must not be among them. */
    private final Set<Integer> before = new HashSet<>();
    /** The cable's monitor as the attempt started (-1: none), and whether it went during the attempt. */
    private int wiredBefore = -1;
    private boolean wiredLost;
    /** This helper's wireless display, once it came up; -1 before. */
    private int ours = -1;
    private long startedAt;
    /** The last connection asked (the first, or the try after a dropped key). */
    private long calledAt;
    /** When Android said connected (Samsung's answer, or the status); 0 before. */
    private long connectedAt;
    private boolean retried;
    /** A saved key to drop and a second try to make: the watch's to do, outside the lock. */
    private boolean forgetDue;
    private long retryAt;
    /** Samsung's last code ("failure"), 0 with none. */
    private int code;
    private String why = "";
    /** Each connection asked gets a number: an answer to an older one is ignored. */
    private int calls;
    /** A note of the setting's old value is kept: the setting is this helper's to put back. */
    private boolean noted;

    /** How long Android may take to turn the Wireless display feature on after the setting. */
    static final long FEATURE_MS = 4_000;
    /** While nothing but a note to put back (or a wireless screen to watch) is left: a slower look. */
    static final long QUIET_TICK_MS = 3_000;

    DexScreens(Platform p, boolean background) {
        this.p = p;
        this.background = background;
        noted = p.journal() != null;
    }

    /** The shell's own, as PhoneHelper runs it for {@code pkg} (the app whose helper it is: its note's name). */
    static DexScreens onPhone(String pkg) {
        return new DexScreens(new Shell(new java.io.File("/data/local/tmp/" + pkg + ".wifi-display-was")), true);
    }

    /**
     * A helper starting: a note an earlier helper left (it ended before
     * putting the setting back) is acted on now, if no wireless screen is
     * on; else the watch waits for that screen to end.
     */
    synchronized void recover() {
        if (!noted) return;
        say("a note from an earlier helper: Wireless display was " + p.journal());
        putBackIfIdle();
        if (noted) watch();
    }

    // ── what the app asks ──

    /** One line from the app, its first word "screens": the answer to send. */
    String handle(String line) {
        String[] w = line.trim().split("\\s+");
        String verb = w.length > 1 ? w[1] : "";
        try {
            switch (verb) {
                case "":
                    return snapshot();
                case "scan":
                    return scan();
                case "stop":
                    return stop();
                case "connect":
                    return w.length == 3 ? connect(w[2]) : "error usage";
                case "disconnect":
                    return disconnect();
                case "arrange":
                    if (w.length != 6) return "error usage";
                    return arrange(Integer.parseInt(w[2]), Integer.parseInt(w[3]), w[4], w[5]);
                default:
                    return "error unknown screens " + verb;
            }
        } catch (NumberFormatException e) {
            return "error usage";
        }
    }

    /** The scan on: receivers nearby are listed in {@link #snapshot}. */
    synchronized String scan() {
        askedAt = p.now();
        if (!p.wirelessDex()) return "error no-wireless-dex";
        String off = startScan();
        if (off != null) return "error " + off;
        watch();
        return "screens scanning";
    }

    /** The scan off, unless an attempt still needs it (then the attempt's end stops it). */
    synchronized String stop() {
        askedAt = p.now();
        if (STARTING.equals(attempt)) return "screens busy";
        stopScan();
        putBackIfIdle();
        if (noted) watch();
        return "screens stopped";
    }

    /** The feature on and the scan started, if it is not running yet: null once so, else why not. Under the lock. */
    private String startScan() {
        if (scanning) return null;
        String off = featureOn();
        if (off != null) return off;
        try {
            p.startScan();
        } catch (Throwable t) {
            return "scan " + oneLine(t);
        }
        scanning = true;
        say("scan on");
        return null;
    }

    /**
     * Android's Wireless display feature on: the setting turned on if it was
     * off, its old value noted first (once: a note already kept holds the
     * value from before any helper touched it). Null once the feature is on,
     * else why not ("wifi-off", "no-wireless-display", "feature-off").
     */
    private String featureOn() {
        Wfd w;
        try {
            w = p.wfd();
        } catch (Throwable t) {
            return oneLine(t);
        }
        if (w.feature == FEATURE_ON) return null;
        if (w.feature == FEATURE_DISABLED) return "wifi-off";
        if (w.feature != FEATURE_OFF) return "no-wireless-display";
        try {
            if (!noted) {
                p.journal(p.setting());
                noted = true;
            }
            p.setting("1");
        } catch (Throwable t) {
            return "setting " + oneLine(t);
        }
        say("Wireless display turned on for the scan");
        long until = p.now() + FEATURE_MS;
        while (true) {
            try {
                if (p.wfd().feature == FEATURE_ON) return null;
            } catch (Throwable ignored) {
                // asked again
            }
            if (p.now() >= until) return "feature-off";
            p.sleep(100);
        }
    }

    /**
     * The setting put back as the note has it, once nothing needs it: no
     * scan of ours, no attempt, and no wireless screen on (Android would end
     * that screen). A setting someone else changed meanwhile (not "1" any
     * more) is theirs: left so, and only the note goes. Under the lock.
     */
    private void putBackIfIdle() {
        if (!noted || scanning || STARTING.equals(attempt)) return;
        try {
            Wfd w = p.wfd();
            if (w.state != NOT_CONNECTED) return;
            String was = p.journal();
            if (was != null && "1".equals(p.setting().trim())) p.setting(was);
            p.journal(null);
            noted = false;
            say("Wireless display put back to " + was);
        } catch (Throwable t) {
            say("Wireless display not put back yet: " + oneLine(t));
        }
    }

    /** A DeX desktop on {@code address}: the answer is only "asked"; how it went is in {@link #snapshot}. */
    synchronized String connect(String address) {
        askedAt = p.now();
        if (!p.wirelessDex()) return "error no-wireless-dex";
        String a = address.toLowerCase(Locale.ROOT);
        if (!ADDRESS.matcher(a).matches()) return "error address";
        if (STARTING.equals(attempt)) return "error busy";
        Wfd w;
        List<Screen> s;
        try {
            w = p.wfd();
            s = p.screens();
        } catch (Throwable t) {
            return "error " + oneLine(t);
        }
        if (w.state == CONNECTED || w.state == CONNECTING) {
            // Someone's wireless screen is on (ours from before, or Smart View's): one at a time.
            return "error taken " + (w.name.isEmpty() ? w.address : w.name);
        }
        Receiver r = receiver(w, a);
        if (r == null || !r.available) {
            // Not found by the scan just now (a PC's receiver window behind others, a TV off):
            // Samsung would say 1 at once, and a saved key would be dropped for nothing.
            return "error not-nearby";
        }
        // The scan runs through the attempt (Samsung's code 6 otherwise): started here if the page did not.
        String off = startScan();
        if (off != null) return "error " + off;
        before.clear();
        for (Screen x : s) before.add(x.id);
        wiredBefore = firstOf(s, TYPE_EXTERNAL);
        wiredLost = false;
        ours = -1;
        target = a;
        targetName = r.name;
        retried = false;
        forgetDue = false;
        retryAt = 0;
        code = 0;
        why = "";
        connectedAt = 0;
        startedAt = p.now();
        attempt = STARTING;
        String failed = call();
        if (failed != null) {
            attempt = FAILED;
            why = failed;
            return "error " + failed;
        }
        say("connecting to " + a + (wiredBefore >= 0 ? " beside the cable's display " + wiredBefore : ""));
        watch();
        return "screens connecting";
    }

    /** The wireless screen off (whoever connected it: the page offers this for the one on now). */
    synchronized String disconnect() {
        askedAt = p.now();
        try {
            p.disconnect();
        } catch (Throwable t) {
            return "error " + oneLine(t);
        }
        if (STARTING.equals(attempt) || ON.equals(attempt)) {
            attempt = ENDED;
            why = "stopped";
            ours = -1;
            forgetDue = false;
            retryAt = 0;
        }
        say("disconnect asked");
        // The watch puts the setting back once Android says the screen is off.
        watch();
        return "screens disconnecting";
    }

    /**
     * {@code moving} against the {@code side} of {@code anchor}, lined up at
     * {@code align}; read back after. "screens arranged" once Android has it
     * so, else why not.
     */
    synchronized String arrange(int moving, int anchor, String side, String align) {
        askedAt = p.now();
        if (!SIDES.contains(side) || !ALIGNS.contains(align)) return "error usage";
        Layout l;
        try {
            l = p.layout();
        } catch (Throwable t) {
            return "error " + oneLine(t);
        }
        if (l == null) return "error no-layout";
        if (moving == anchor || !l.bounds.containsKey(moving) || !l.bounds.containsKey(anchor)) return "error not-in-layout";
        Map<Integer, float[]> plan = plan(l.bounds, moving, anchor, side, align);
        try {
            p.place(plan);
        } catch (Throwable t) {
            return "error " + oneLine(t);
        }
        // Android takes a moment to pass a new topology on; read until it shows, a second at most.
        String off = "unread";
        for (int i = 0; i < 10; i++) {
            try {
                Layout now = p.layout();
                off = now == null ? "no-layout" : against(now.bounds, moving, anchor, side);
            } catch (Throwable t) {
                off = oneLine(t);
            }
            if (off == null) break;
            p.sleep(100);
        }
        if (off != null) return "error arranged-elsewhere " + off;
        say("display " + moving + " " + side + " of display " + anchor + " (" + align + ")");
        return "screens arranged";
    }

    /** Everything the page shows, as one line: "screens {json}". */
    synchronized String snapshot() {
        askedAt = p.now();
        tick();
        JSONObject o = new JSONObject();
        try {
            o.put("v", 1);
            o.put("dex", p.wirelessDex());
            o.put("sdk", Build.VERSION.SDK_INT);
            o.put("scanning", scanning);
            // The Wireless display setting is on for this helper, to be put back once nothing needs it.
            o.put("settingNoted", noted);
            Wfd w = null;
            try {
                w = p.wfd();
            } catch (Throwable t) {
                o.put("wfdError", oneLine(t));
            }
            if (w != null) {
                JSONObject wo = new JSONObject();
                wo.put("feature", w.feature);
                wo.put("scan", w.scan);
                wo.put("state", w.state);
                wo.put("address", w.address);
                wo.put("name", w.name);
                o.put("wfd", wo);
                JSONArray rs = new JSONArray();
                for (Receiver r : w.receivers) {
                    JSONObject ro = new JSONObject();
                    ro.put("address", r.address);
                    ro.put("name", r.name);
                    ro.put("available", r.available);
                    ro.put("remembered", r.remembered);
                    rs.put(ro);
                }
                o.put("receivers", rs);
            }
            List<Screen> s = null;
            try {
                s = p.screens();
            } catch (Throwable t) {
                o.put("screensError", oneLine(t));
            }
            if (s != null) {
                JSONArray ss = new JSONArray();
                for (Screen x : s) {
                    JSONObject so = new JSONObject();
                    so.put("id", x.id);
                    so.put("type", x.type);
                    so.put("uid", x.uniqueId);
                    so.put("name", x.name);
                    so.put("w", x.width);
                    so.put("h", x.height);
                    so.put("dpi", x.dpi);
                    so.put("stack", x.layerStack);
                    ss.put(so);
                }
                o.put("screens", ss);
            }
            Layout l = null;
            try {
                l = p.layout();
            } catch (Throwable t) {
                o.put("layoutError", oneLine(t));
            }
            if (l != null) {
                JSONObject lo = new JSONObject();
                lo.put("primary", l.primary);
                JSONObject bo = new JSONObject();
                for (Map.Entry<Integer, float[]> e : l.bounds.entrySet()) {
                    JSONArray b = new JSONArray();
                    for (float f : e.getValue()) b.put((double) f);
                    bo.put(String.valueOf(e.getKey()), b);
                }
                lo.put("bounds", bo);
                o.put("layout", lo);
            }
            JSONObject ao = new JSONObject();
            ao.put("state", attempt);
            ao.put("address", target);
            ao.put("name", targetName);
            ao.put("for", startedAt == 0 ? 0 : Math.max(0, (p.now() - startedAt) / 1000));
            ao.put("retried", retried);
            ao.put("code", code);
            ao.put("why", why);
            ao.put("ours", ours);
            ao.put("wiredLost", wiredLost);
            o.put("attempt", ao);
        } catch (JSONException e) {
            return "error " + oneLine(e);
        }
        return "screens " + o;
    }

    // ── the watch ──

    /**
     * One look: the attempt moved on (Android's display came up, Samsung
     * said no, time ran out), a scan nobody asks about stopped. Under the
     * lock; a saved key is dropped by {@link #step}, outside it.
     */
    synchronized void tick() {
        long now = p.now();
        if (STARTING.equals(attempt)) {
            List<Screen> s = null;
            Wfd w = null;
            try {
                s = p.screens();
                w = p.wfd();
            } catch (Throwable t) {
                // looked at again next time
            }
            if (s != null) {
                if (wiredBefore >= 0 && !has(s, wiredBefore)) wiredLost = true;
                Screen mine = newWireless(s, target, before);
                if (mine != null && w != null && w.state == CONNECTED && target.equals(w.address)) {
                    ours = mine.id;
                    attempt = ON;
                    if (connectedAt == 0) connectedAt = now;
                    say("DeX on " + target + " is display " + ours + (wiredLost ? "; the cable's display went" : ""));
                    // Settled: the scan may stop now, Samsung has moved on from discovery.
                    stopScan();
                    return;
                }
            }
            if (w != null && w.state == CONNECTED && target.equals(w.address) && connectedAt == 0) connectedAt = now;
            if (forgetDue) return;
            if (retryAt > 0) {
                if (now < retryAt) return;
                retryAt = 0;
                String failed = call();
                if (failed != null) {
                    attempt = FAILED;
                    why = failed;
                }
                return;
            }
            if (connectedAt > 0) {
                if (now - connectedAt > DISPLAY_MS) {
                    attempt = FAILED;
                    why = "no-display";
                    say("connected to " + target + ", and no new wireless display came up");
                }
                return;
            }
            if (now - calledAt > CONNECT_MS) {
                attempt = FAILED;
                why = "timeout";
                say("no answer from " + target + ": called off");
                try {
                    // Samsung's attempt called off, or the receiver could still come up later, unasked.
                    p.disconnect();
                } catch (Throwable ignored) {
                    // nothing to call off
                }
            }
        } else if (ON.equals(attempt)) {
            try {
                if (!has(p.screens(), ours)) {
                    attempt = ENDED;
                    why = "gone";
                    ours = -1;
                }
            } catch (Throwable ignored) {
                // looked at again next time
            }
        }
        if (scanning && !STARTING.equals(attempt) && now - askedAt > IDLE_SCAN_MS) {
            say("nobody asks: scan off");
            stopScan();
        }
        putBackIfIdle();
    }

    /** {@link #tick}, then a saved key dropped if one is due (a binder call or two, so not under the lock). */
    void step() {
        String forget;
        synchronized (this) {
            tick();
            forget = forgetDue && STARTING.equals(attempt) ? target : null;
        }
        if (forget == null) return;
        int gone = p.forgetGroups(forget);
        synchronized (this) {
            if (!forgetDue || !STARTING.equals(attempt) || !forget.equals(target)) return;
            forgetDue = false;
            if (gone > 0) {
                why = "code " + code + ", saved key dropped";
                retryAt = p.now() + RETRY_PAUSE_MS;
                say("Samsung said " + code + "; dropped " + gone + " saved Wi-Fi Direct group(s) of " + forget + ", trying again");
            } else {
                attempt = FAILED;
                why = "code " + code;
                say("Samsung said " + code + " for " + forget + (gone < 0 ? " (saved groups unreadable)" : ""));
            }
        }
    }

    /**
     * The watch, on a thread of its own: every {@link #TICK_MS} while a scan
     * or an attempt runs, every {@link #QUIET_TICK_MS} while only a setting
     * waits to be put back (a wireless screen of ours still on, say), and
     * gone once neither is left. Under the lock.
     */
    private void watch() {
        if (!background || (watch != null && watch.isAlive())) return;
        watch = new Thread(() -> {
            long pause = TICK_MS;
            while (true) {
                sleep(pause);
                step();
                synchronized (DexScreens.this) {
                    boolean busy = scanning || STARTING.equals(attempt);
                    if (!busy && !noted) {
                        watch = null;
                        return;
                    }
                    pause = busy ? TICK_MS : QUIET_TICK_MS;
                }
            }
        }, "helper-screens");
        watch.setDaemon(true);
        watch.start();
    }

    /** The connection asked of Samsung, numbered; null once asked, else why not. Under the lock. */
    private String call() {
        final int n = ++calls;
        calledAt = p.now();
        try {
            p.connect(target, new Outcome() {
                @Override
                public void success() {
                    answered(n, true, 0);
                }

                @Override
                public void failure(int c) {
                    answered(n, false, c);
                }
            });
            return null;
        } catch (Throwable t) {
            return oneLine(t);
        }
    }

    /** Samsung's answer to connection {@code n}. */
    synchronized void answered(int n, boolean ok, int c) {
        if (n != calls || !STARTING.equals(attempt)) return;
        if (ok) {
            if (connectedAt == 0) connectedAt = p.now();
            return;
        }
        code = c;
        if (!retried) {
            // Once: a saved Wi-Fi Direct key the receiver no longer takes is the known cause.
            retried = true;
            forgetDue = true;
        } else {
            attempt = FAILED;
            why = "code " + c;
            say("Samsung said " + c + " again for " + target);
        }
    }

    private void stopScan() {
        if (!scanning) return;
        scanning = false;
        try {
            p.stopScan();
        } catch (Throwable t) {
            say("scan off failed: " + oneLine(t));
        }
    }

    // ── the rules, apart for the tests ──

    /** The receiver {@code address} among those the status lists; null when it lists none such. */
    static Receiver receiver(Wfd w, String address) {
        for (Receiver r : w.receivers) {
            if (r.address.equals(address)) return r;
        }
        return null;
    }

    /**
     * The wireless display that came up for {@code address}: one not there
     * before, its unique id naming that receiver. Android's own is
     * {@code wifi:<address>}; Samsung's DeX names its desktop
     * {@code wifi:desktop:<address>} (Galaxy S25 Ultra, Android 17). Null
     * while there is none.
     */
    static Screen newWireless(List<Screen> now, String address, Set<Integer> before) {
        String tail = ":" + address.toLowerCase(Locale.ROOT);
        for (Screen s : now) {
            if (s.type != TYPE_WIFI || before.contains(s.id)) continue;
            String u = s.uniqueId.toLowerCase(Locale.ROOT);
            if (u.startsWith("wifi:") && u.endsWith(tail)) return s;
        }
        return null;
    }

    static int firstOf(List<Screen> s, int type) {
        for (Screen x : s) {
            if (x.type == type) return x.id;
        }
        return -1;
    }

    static boolean has(List<Screen> s, int id) {
        for (Screen x : s) {
            if (x.id == id) return true;
        }
        return false;
    }

    /**
     * Every display's new top-left corner: {@code moving} against
     * {@code side} of {@code anchor}, lined up at {@code align}; the anchor
     * where it was; any other display that would overlap the moved one put on
     * the anchor's other side (or the next free side), the rest where they
     * were. Android snaps the result into a valid topology itself.
     */
    static Map<Integer, float[]> plan(Map<Integer, float[]> bounds, int moving, int anchor, String side, String align) {
        float[] a = bounds.get(anchor);
        float[] m = bounds.get(moving);
        float[] placed = beside(a, m[2] - m[0], m[3] - m[1], side, align);
        Map<Integer, float[]> out = new LinkedHashMap<>();
        out.put(anchor, new float[]{a[0], a[1]});
        out.put(moving, new float[]{placed[0], placed[1]});
        List<float[]> taken = new ArrayList<>();
        taken.add(a);
        taken.add(placed);
        for (Map.Entry<Integer, float[]> e : new TreeMap<>(bounds).entrySet()) {
            int id = e.getKey();
            if (id == anchor || id == moving) continue;
            float[] r = e.getValue();
            float[] spot = r;
            if (overlaps(r, placed)) {
                spot = null;
                float w = r[2] - r[0];
                float h = r[3] - r[1];
                for (String s : sidesAfter(opposite(side))) {
                    float[] tryRect = beside(a, w, h, s, "center");
                    if (!overlapsAny(tryRect, taken)) {
                        spot = tryRect;
                        break;
                    }
                }
                if (spot == null) spot = r;
            }
            taken.add(spot);
            out.put(id, new float[]{spot[0], spot[1]});
        }
        return out;
    }

    /** A {@code w} by {@code h} rectangle against {@code side} of {@code a}, lined up at {@code align}. */
    static float[] beside(float[] a, float w, float h, String side, String align) {
        float x;
        float y;
        switch (side) {
            case "left":
                x = a[0] - w;
                y = along(a[1], a[3], h, align);
                break;
            case "right":
                x = a[2];
                y = along(a[1], a[3], h, align);
                break;
            case "top":
                x = along(a[0], a[2], w, align);
                y = a[1] - h;
                break;
            default:
                x = along(a[0], a[2], w, align);
                y = a[3];
                break;
        }
        return new float[]{x, y, x + w, y + h};
    }

    private static float along(float from, float to, float size, String align) {
        switch (align) {
            case "start":
                return from;
            case "end":
                return to - size;
            default:
                return (from + to) / 2f - size / 2f;
        }
    }

    static String opposite(String side) {
        switch (side) {
            case "left":
                return "right";
            case "right":
                return "left";
            case "top":
                return "bottom";
            default:
                return "top";
        }
    }

    /** {@code first}, then the other sides clockwise. */
    private static List<String> sidesAfter(String first) {
        int i = SIDES.indexOf(first);
        List<String> out = new ArrayList<>();
        for (int k = 0; k < SIDES.size(); k++) out.add(SIDES.get((i + k) % SIDES.size()));
        return out;
    }

    /** The two rectangles share area (touching edges do not count). */
    static boolean overlaps(float[] a, float[] b) {
        return a[0] < b[2] - 0.01f && b[0] < a[2] - 0.01f && a[1] < b[3] - 0.01f && b[1] < a[3] - 0.01f;
    }

    private static boolean overlapsAny(float[] r, List<float[]> others) {
        for (float[] o : others) {
            if (overlaps(r, o)) return true;
        }
        return false;
    }

    /**
     * Null when {@code moving} sits against {@code side} of {@code anchor}
     * (its edge on the anchor's, the two sharing some of that edge's
     * length); else where it is instead, in a few words.
     */
    static String against(Map<Integer, float[]> bounds, int moving, int anchor, String side) {
        float[] m = bounds.get(moving);
        float[] a = bounds.get(anchor);
        if (m == null || a == null) return "missing";
        boolean edge;
        boolean share;
        switch (side) {
            case "left":
                edge = Math.abs(m[2] - a[0]) <= TOUCH_DP;
                share = m[1] < a[3] && a[1] < m[3];
                break;
            case "right":
                edge = Math.abs(m[0] - a[2]) <= TOUCH_DP;
                share = m[1] < a[3] && a[1] < m[3];
                break;
            case "top":
                edge = Math.abs(m[3] - a[1]) <= TOUCH_DP;
                share = m[0] < a[2] && a[0] < m[2];
                break;
            default:
                edge = Math.abs(m[1] - a[3]) <= TOUCH_DP;
                share = m[0] < a[2] && a[0] < m[2];
                break;
        }
        if (edge && share) return null;
        return String.format(Locale.ROOT, "at %.0f,%.0f-%.0f,%.0f beside %.0f,%.0f-%.0f,%.0f",
                m[0], m[1], m[2], m[3], a[0], a[1], a[2], a[3]);
    }

    private static void say(String what) {
        System.out.println("helper: screens: " + what);
        System.out.flush();
    }

    static String oneLine(Throwable t) {
        Throwable c = t;
        while ((c instanceof InvocationTargetException || c instanceof RuntimeException) && c.getCause() != null && c.getCause() != c) {
            c = c.getCause();
        }
        return String.valueOf(c).replace('\r', ' ').replace('\n', ' ');
    }

    private static void sleep(long ms) {
        try {
            Thread.sleep(ms);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
    }

    // ── the display service, as the shell ──

    /**
     * Android's display service through its own classes, by reflection: what
     * Samsung's Smart View and DeX ask it, asked by the shell. Each class is
     * looked up when first needed, so a phone without one only loses the
     * calls that need it.
     */
    static final class Shell implements Platform {
        private static final String SHELL_PKG = "com.android.shell";
        private static final String CALLBACK = "android.hardware.display.IWifiDisplayConnectionCallback";
        private static final String SETTING = "wifi_display_on";
        private static final long COMMAND_MS = 5_000;

        /** The note of the setting's old value: a file of the shell's own, which outlives this helper. */
        private final java.io.File note;
        private Object global;
        private Class<?> globalClass;
        private Object service;
        private Class<?> serviceClass;
        private HandlerThread thread;
        private Handler handler;
        private DisplayManager.DisplayListener listener;
        /** The last connection's answer: kept, so nothing collects it while Samsung still holds a reference. */
        private Answer answer;
        private Boolean dex;

        Shell(java.io.File note) {
            this.note = note;
        }

        private synchronized void ready() throws Exception {
            if (global != null) return;
            globalClass = Class.forName("android.hardware.display.DisplayManagerGlobal");
            global = globalClass.getMethod("getInstance").invoke(null);
            IBinder b = (IBinder) Class.forName("android.os.ServiceManager").getMethod("getService", String.class)
                    .invoke(null, Context.DISPLAY_SERVICE);
            serviceClass = Class.forName("android.hardware.display.IDisplayManager");
            service = Class.forName("android.hardware.display.IDisplayManager$Stub")
                    .getMethod("asInterface", IBinder.class).invoke(null, b);
        }

        private synchronized Looper looper() {
            if (thread == null) {
                thread = new HandlerThread("helper-displays");
                thread.start();
                handler = new Handler(thread.getLooper());
            }
            return thread.getLooper();
        }

        @Override
        public synchronized boolean wirelessDex() {
            if (dex == null) {
                try {
                    ready();
                    Class<?> config = Class.forName("android.hardware.display.SemWifiDisplayConfig");
                    Class.forName("android.hardware.display.SemWifiDisplayConfig$Builder");
                    serviceClass.getMethod("connectWifiDisplayWithConfig", config, Class.forName(CALLBACK));
                    dex = true;
                } catch (Throwable t) {
                    dex = false;
                }
            }
            return dex;
        }

        @Override
        public Wfd wfd() throws Exception {
            ready();
            Object st = call(globalClass.getMethod("getWifiDisplayStatus"), global);
            Class<?> c = st.getClass();
            int feature = (Integer) c.getMethod("getFeatureState").invoke(st);
            int scan = (Integer) c.getMethod("getScanState").invoke(st);
            int state = (Integer) c.getMethod("getActiveDisplayState").invoke(st);
            Object active = c.getMethod("getActiveDisplay").invoke(st);
            String address = "";
            String name = "";
            if (active != null) {
                address = (String) active.getClass().getMethod("getDeviceAddress").invoke(active);
                name = friendly(active);
            }
            List<Receiver> receivers = new ArrayList<>();
            Object[] all = (Object[]) c.getMethod("getDisplays").invoke(st);
            if (all != null) {
                for (Object d : all) {
                    Class<?> dc = d.getClass();
                    receivers.add(new Receiver((String) dc.getMethod("getDeviceAddress").invoke(d), friendly(d),
                            (Boolean) dc.getMethod("isAvailable").invoke(d), (Boolean) dc.getMethod("isRemembered").invoke(d)));
                }
            }
            return new Wfd(feature, scan, state, address, name, receivers);
        }

        /** A receiver's alias if someone gave it one, else its own name. */
        private static String friendly(Object d) throws Exception {
            Class<?> dc = d.getClass();
            try {
                return (String) dc.getMethod("getFriendlyDisplayName").invoke(d);
            } catch (NoSuchMethodException e) {
                String alias = (String) dc.getMethod("getDeviceAlias").invoke(d);
                return alias != null && !alias.isEmpty() ? alias : (String) dc.getMethod("getDeviceName").invoke(d);
            }
        }

        @Override
        public List<Screen> screens() throws Exception {
            ready();
            int[] ids;
            try {
                ids = (int[]) call(globalClass.getMethod("getDisplayIds", boolean.class), global, false);
            } catch (NoSuchMethodException e) {
                ids = (int[]) call(globalClass.getMethod("getDisplayIds"), global);
            }
            List<Screen> out = new ArrayList<>();
            Method info = globalClass.getMethod("getDisplayInfo", int.class);
            for (int id : ids) {
                Object i = call(info, global, id);
                if (i == null) continue;
                Class<?> ic = i.getClass();
                out.add(new Screen(id, ic.getField("type").getInt(i), (String) ic.getField("uniqueId").get(i),
                        (String) ic.getField("name").get(i), ic.getField("logicalWidth").getInt(i),
                        ic.getField("logicalHeight").getInt(i), ic.getField("logicalDensityDpi").getInt(i),
                        ic.getField("layerStack").getInt(i), ic.getField("flags").getInt(i)));
            }
            return out;
        }

        /**
         * The display service takes a scan only from a process with a
         * callback registered, and DisplayManagerGlobal registers one once
         * something listens: so a listener first (on Samsung's phones,
         * Android 17 included). Then Samsung's scan over every channel, which
         * runs with the phone's Wireless display setting as it is (One UI's
         * own DeX picker scans this way); Android's own scan where that one
         * is missing. Asked of the service itself, start and stop alike:
         * DisplayManagerGlobal counts the scans it starts, and a stop it did
         * not count a start for would never reach the service.
         */
        @Override
        public void startScan() throws Exception {
            ready();
            listen();
            try {
                call(serviceClass.getMethod("startWifiDisplayChannelScan", int.class), service, 0);
            } catch (NoSuchMethodException e) {
                call(serviceClass.getMethod("startWifiDisplayScan"), service);
            }
        }

        @Override
        public void stopScan() throws Exception {
            ready();
            call(serviceClass.getMethod("stopWifiDisplayScan"), service);
        }

        private synchronized void listen() throws Exception {
            if (listener != null) return;
            looper();
            DisplayManager.DisplayListener l = new DisplayManager.DisplayListener() {
                @Override
                public void onDisplayAdded(int displayId) {
                }

                @Override
                public void onDisplayRemoved(int displayId) {
                }

                @Override
                public void onDisplayChanged(int displayId) {
                }
            };
            List<Method> ways = new ArrayList<>();
            for (Method m : globalClass.getMethods()) {
                if ("registerDisplayListener".equals(m.getName())) ways.add(m);
            }
            // The Handler ones first: the listener's calls on this helper's own thread.
            Collections.sort(ways, (x, y) -> Boolean.compare(!Arrays.asList(x.getParameterTypes()).contains(Handler.class),
                    !Arrays.asList(y.getParameterTypes()).contains(Handler.class)));
            Throwable last = null;
            for (Method m : ways) {
                Class<?>[] types = m.getParameterTypes();
                Object[] args = new Object[types.length];
                boolean fits = true;
                for (int i = 0; i < types.length && fits; i++) {
                    Class<?> t = types[i];
                    if (t == DisplayManager.DisplayListener.class) args[i] = l;
                    else if (t == Handler.class) args[i] = handler;
                    else if (t == Executor.class) args[i] = (Executor) handler::post;
                    else if (t == long.class) args[i] = 7L; // added, removed, changed
                    else if (t == int.class) args[i] = 0;
                    else if (t == boolean.class) args[i] = false;
                    else if (t == String.class) args[i] = SHELL_PKG;
                    else fits = false;
                }
                if (!fits) continue;
                try {
                    call(m, global, args);
                    listener = l;
                    return;
                } catch (Throwable t) {
                    last = t;
                }
            }
            throw new IllegalStateException("no display listener took: " + (last == null ? "none fits" : oneLine(last)));
        }

        @Override
        public void connect(String address, Outcome outcome) throws Exception {
            ready();
            Class<?> bc = Class.forName("android.hardware.display.SemWifiDisplayConfig$Builder");
            Object builder = bc.getDeclaredConstructor().newInstance();
            bc.getMethod("setP2pConnection", String.class).invoke(builder, address);
            bc.getMethod("setMode", int.class).invoke(builder, MODE_WIRELESS_DEX);
            Object config = bc.getMethod("build").invoke(builder);
            Class<?> cc = Class.forName(CALLBACK);
            Answer a = new Answer(outcome);
            Object proxy = Class.forName(CALLBACK + "$Stub").getMethod("asInterface", IBinder.class).invoke(null, a);
            synchronized (this) {
                answer = a;
            }
            call(serviceClass.getMethod("connectWifiDisplayWithConfig", config.getClass(), cc), service, config, proxy);
        }

        @Override
        public void disconnect() throws Exception {
            ready();
            call(serviceClass.getMethod("disconnectWifiDisplay"), service);
        }

        @Override
        public int forgetGroups(String address) {
            try {
                return P2p.forget(looper(), address);
            } catch (Throwable t) {
                say("saved Wi-Fi Direct groups: " + oneLine(t));
                return -1;
            }
        }

        @Override
        public Layout layout() throws Exception {
            ready();
            Method get;
            try {
                get = globalClass.getMethod("getDisplayTopology");
            } catch (NoSuchMethodException e) {
                return null;
            }
            Object t = call(get, global);
            if (t == null) return null;
            int primary = (Integer) t.getClass().getMethod("getPrimaryDisplayId").invoke(t);
            SparseArray<?> b = (SparseArray<?>) t.getClass().getMethod("getAbsoluteBounds").invoke(t);
            Map<Integer, float[]> m = new TreeMap<>();
            for (int i = 0; i < b.size(); i++) {
                RectF r = (RectF) b.valueAt(i);
                m.put(b.keyAt(i), new float[]{r.left, r.top, r.right, r.bottom});
            }
            return new Layout(primary, m);
        }

        @Override
        public void place(Map<Integer, float[]> topLefts) throws Exception {
            ready();
            Object t = call(globalClass.getMethod("getDisplayTopology"), global);
            if (t == null) throw new IllegalStateException("no display topology");
            Map<Integer, PointF> m = new HashMap<>();
            for (Map.Entry<Integer, float[]> e : topLefts.entrySet()) {
                m.put(e.getKey(), new PointF(e.getValue()[0], e.getValue()[1]));
            }
            call(t.getClass().getMethod("rearrange", Map.class), t, m);
            call(globalClass.getMethod("setDisplayTopology", t.getClass()), global, t);
        }

        @Override
        public String setting() throws Exception {
            return sh("settings", "get", "global", SETTING).trim();
        }

        @Override
        public void setting(String value) throws Exception {
            String said = "null".equals(value)
                    ? sh("settings", "delete", "global", SETTING)
                    : sh("settings", "put", "global", SETTING, value);
            // "delete" says how many rows went; "put" says nothing. Anything else is Android's refusal.
            String s = said.trim();
            if (!s.isEmpty() && !s.startsWith("Deleted")) throw new IllegalStateException(s);
        }

        @Override
        public String journal() {
            try {
                if (!note.isFile()) return null;
                String s = new String(java.nio.file.Files.readAllBytes(note.toPath()), java.nio.charset.StandardCharsets.UTF_8).trim();
                return s.isEmpty() ? null : s;
            } catch (java.io.IOException e) {
                return null;
            }
        }

        @Override
        public void journal(String value) throws Exception {
            if (value == null) {
                if (note.exists() && !note.delete()) throw new java.io.IOException("the note stays: " + note);
                return;
            }
            java.io.File part = new java.io.File(note.getPath() + ".part");
            java.nio.file.Files.write(part.toPath(), (value + "\n").getBytes(java.nio.charset.StandardCharsets.UTF_8));
            if (!part.renameTo(note)) throw new java.io.IOException("the note was not kept: " + note);
        }

        @Override
        public long now() {
            return android.os.SystemClock.uptimeMillis();
        }

        @Override
        public void sleep(long ms) {
            DexScreens.sleep(ms);
        }

        /** A shell command's output; thrown when it does not end in time. */
        private static String sh(String... cmd) throws Exception {
            Process p = new ProcessBuilder(cmd).redirectErrorStream(true).start();
            StringBuilder out = new StringBuilder();
            Thread read = new Thread(() -> {
                try (java.io.InputStreamReader in = new java.io.InputStreamReader(p.getInputStream(), java.nio.charset.StandardCharsets.UTF_8)) {
                    char[] buf = new char[1024];
                    int n;
                    while ((n = in.read(buf)) > 0) {
                        synchronized (out) {
                            if (out.length() < 16384) out.append(buf, 0, n);
                        }
                    }
                } catch (java.io.IOException ignored) {
                    // ended
                }
            }, "helper-screens-sh");
            read.setDaemon(true);
            read.start();
            if (!p.waitFor(COMMAND_MS, TimeUnit.MILLISECONDS)) {
                p.destroy();
                throw new IllegalStateException(String.join(" ", cmd) + ": no answer");
            }
            read.join(1000);
            synchronized (out) {
                return out.toString();
            }
        }

        /** A reflected call, the callee's own exception thrown rather than the wrapper's. */
        private static Object call(Method m, Object on, Object... args) throws Exception {
            try {
                return m.invoke(on, args);
            } catch (InvocationTargetException e) {
                Throwable c = e.getCause();
                if (c instanceof Exception) throw (Exception) c;
                throw new IllegalStateException(c);
            }
        }
    }

    /**
     * Samsung's answer to one connection: the display service calls
     * {@code IWifiDisplayConnectionCallback} on this binder (1: onSuccess
     * with a list of parameters, read no further; 2: onFailure with a
     * code). Only the system's calls are believed.
     */
    static final class Answer extends Binder {
        static final String DESCRIPTOR = "android.hardware.display.IWifiDisplayConnectionCallback";
        static final int ON_SUCCESS = IBinder.FIRST_CALL_TRANSACTION;
        static final int ON_FAILURE = IBinder.FIRST_CALL_TRANSACTION + 1;
        private static final int SYSTEM_UID = 1000;
        private final Outcome outcome;

        Answer(Outcome outcome) {
            this.outcome = outcome;
            attachInterface(null, DESCRIPTOR);
        }

        @Override
        protected boolean onTransact(int code, Parcel data, Parcel reply, int flags) throws RemoteException {
            if (code == INTERFACE_TRANSACTION) {
                if (reply != null) reply.writeString(DESCRIPTOR);
                return true;
            }
            if (code != ON_SUCCESS && code != ON_FAILURE) return super.onTransact(code, data, reply, flags);
            if (Binder.getCallingUid() != SYSTEM_UID) return false;
            data.enforceInterface(DESCRIPTOR);
            if (code == ON_SUCCESS) {
                outcome.success();
            } else {
                outcome.failure(data.readInt());
            }
            if (reply != null) reply.writeNoException();
            return true;
        }
    }

    /**
     * The phone's saved Wi-Fi Direct groups, as the shell: listed, and those
     * a receiver owns deleted. WifiP2pManager is made on the service's binder
     * with a context that only names the shell: Samsung's framework fails to
     * make a system context in a process like this one.
     */
    static final class P2p {
        private static final long WAIT_MS = 4000;

        static int forget(Looper looper, String address) throws Exception {
            Context shell = shellContext(looper);
            IBinder binder = (IBinder) Class.forName("android.os.ServiceManager").getMethod("getService", String.class)
                    .invoke(null, "wifip2p");
            if (binder == null) throw new IllegalStateException("no Wi-Fi Direct service");
            Class<?> iface = Class.forName("android.net.wifi.p2p.IWifiP2pManager");
            Object service = Class.forName("android.net.wifi.p2p.IWifiP2pManager$Stub")
                    .getMethod("asInterface", IBinder.class).invoke(null, binder);
            WifiP2pManager m = (WifiP2pManager) WifiP2pManager.class.getConstructor(iface).newInstance(service);
            WifiP2pManager.Channel ch = m.initialize(shell, looper, null);
            if (ch == null) throw new IllegalStateException("no Wi-Fi Direct channel");
            try {
                List<Integer> ids = owned(m, ch, address);
                int gone = 0;
                for (int id : ids) {
                    if (delete(m, ch, id)) gone++;
                }
                say("saved Wi-Fi Direct groups of " + address + ": " + ids + ", deleted " + gone);
                return gone;
            } finally {
                ch.close();
            }
        }

        /** The network ids of the saved groups whose owner is {@code address}. */
        private static List<Integer> owned(WifiP2pManager m, WifiP2pManager.Channel ch, String address) throws Exception {
            Class<?> listener = Class.forName("android.net.wifi.p2p.WifiP2pManager$PersistentGroupInfoListener");
            List<Integer> ids = Collections.synchronizedList(new ArrayList<>());
            CountDownLatch done = new CountDownLatch(1);
            Object proxy = Proxy.newProxyInstance(listener.getClassLoader(), new Class<?>[]{listener}, (self, method, a) -> {
                if ("onPersistentGroupInfoAvailable".equals(method.getName()) && a != null && a.length == 1) {
                    try {
                        Object groups = a[0];
                        for (Object g : (Collection<?>) groups.getClass().getMethod("getGroupList").invoke(groups)) {
                            Object owner = g.getClass().getMethod("getOwner").invoke(g);
                            String own = owner == null ? null : (String) owner.getClass().getField("deviceAddress").get(owner);
                            if (own != null && own.equalsIgnoreCase(address)) {
                                ids.add((Integer) g.getClass().getMethod("getNetworkId").invoke(g));
                            }
                        }
                    } catch (Exception e) {
                        say("saved Wi-Fi Direct groups unreadable: " + oneLine(e));
                    }
                    done.countDown();
                    return null;
                }
                if ("hashCode".equals(method.getName())) return System.identityHashCode(self);
                if ("equals".equals(method.getName())) return self == a[0];
                if ("toString".equals(method.getName())) return "groups";
                return null;
            });
            WifiP2pManager.class.getMethod("requestPersistentGroupInfo", WifiP2pManager.Channel.class, listener)
                    .invoke(m, ch, proxy);
            if (!done.await(WAIT_MS, TimeUnit.MILLISECONDS)) throw new IllegalStateException("no answer about saved groups");
            return new ArrayList<>(ids);
        }

        private static boolean delete(WifiP2pManager m, WifiP2pManager.Channel ch, int id) throws Exception {
            CountDownLatch done = new CountDownLatch(1);
            AtomicInteger ok = new AtomicInteger(-1);
            WifiP2pManager.class.getMethod("deletePersistentGroup", WifiP2pManager.Channel.class, int.class,
                    WifiP2pManager.ActionListener.class).invoke(m, ch, id, new WifiP2pManager.ActionListener() {
                @Override
                public void onSuccess() {
                    ok.set(1);
                    done.countDown();
                }

                @Override
                public void onFailure(int reason) {
                    ok.set(0);
                    say("saved Wi-Fi Direct group " + id + " stays: reason " + reason);
                    done.countDown();
                }
            });
            done.await(WAIT_MS, TimeUnit.MILLISECONDS);
            return ok.get() == 1;
        }

        private static Context shellContext(Looper looper) {
            return new ContextWrapper(null) {
                @Override
                public String getPackageName() {
                    return Shell.SHELL_PKG;
                }

                @Override
                public String getOpPackageName() {
                    return Shell.SHELL_PKG;
                }

                @Override
                public String getAttributionTag() {
                    return null;
                }

                @Override
                public AttributionSource getAttributionSource() {
                    return new AttributionSource.Builder(android.os.Process.myUid()).setPackageName(Shell.SHELL_PKG).build();
                }

                @Override
                public Context getApplicationContext() {
                    return this;
                }

                @Override
                public Context createDeviceContext(int deviceId) {
                    return this;
                }

                @Override
                public Context createAttributionContext(String tag) {
                    return this;
                }

                @Override
                public int getDeviceId() {
                    return 0;
                }

                @Override
                public Display getDisplay() {
                    return null;
                }

                @Override
                public Looper getMainLooper() {
                    return looper;
                }

                @Override
                public ApplicationInfo getApplicationInfo() {
                    ApplicationInfo ai = new ApplicationInfo();
                    ai.uid = android.os.Process.myUid();
                    ai.packageName = Shell.SHELL_PKG;
                    return ai;
                }
            };
        }
    }
}
