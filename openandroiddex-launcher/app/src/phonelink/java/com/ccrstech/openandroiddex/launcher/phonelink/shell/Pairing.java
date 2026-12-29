package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import android.net.wifi.WifiInfo;
import android.os.Build;

import java.util.concurrent.TimeUnit;

/**
 * Android's own pairing, opened for the app on this very phone: so that it can
 * start its helper itself from then on, without a cable. This helper came to
 * run over a cable or by a code somebody typed, so the person said yes to all
 * of this once, and nothing has to be typed or tapped again.
 *
 * <p>It is what Android's settings do behind "Pair device with QR code":
 * Wireless debugging goes on for the Wi-Fi the phone is on, that Wi-Fi is
 * trusted from then on, and pairing opens under a name and a password only the
 * app knows. The door for it is closed as soon as the app is done, or after a
 * while if it never says so.
 *
 * <p>Wireless debugging is left as it was found, but not in a hurry. Every
 * computer that was paired with this phone before connects by itself as soon as
 * it is up, and its adb does not take it well to be cut off in the middle of
 * that: one went down with its memory broken, two seconds after the switch
 * (adb 37.0.3 on Windows). When this helper ends in between, the switch stays,
 * and the app's own note on the phone's disk puts it back (PhoneLinkHost).
 */
final class Pairing {

    /** Nobody needs longer, and an open door is closed again even when the app that asked for it is gone. */
    private static final long OPEN_MS = 90_000;
    /** The least that Wireless debugging stays on once it went on for this. */
    private static final long ON_MS = 30_000;
    /** What it may take until it listens, or no longer does. */
    private static final long UP_MS = 8000;
    /** What the app calls itself among the phone's paired computers (PhoneLinkHost). */
    private static final String OURS = "OpenAndroidDeX@";

    private final AdbWifi adb;
    private final long openMs, onMs, upMs;
    /** A new computer may come in: the door is open. */
    private boolean open;
    /** It went on for this and has to go off again, and when that was wanted last. */
    private boolean switchedOn;
    private long since;
    /** What is left for later counts only while nothing newer was asked for. */
    private int turn;

    Pairing() {
        this(new AdbWifi(), OPEN_MS, ON_MS, UP_MS);
    }

    Pairing(AdbWifi adb, long openMs, long onMs, long upMs) {
        this.adb = adb;
        this.openMs = openMs;
        this.onMs = onMs;
        this.upMs = upMs;
    }

    /**
     * "pair ok", the port Wireless debugging listens on, and whether it went on
     * for a pairing ("switched": this Wi-Fi is trusted from then on) or was on
     * already ("was-on": then Android trusts nothing new). Or "pair no" and why.
     */
    synchronized String open(String name, String password) {
        if (Build.VERSION.SDK_INT < 30) return "pair no android";
        turn++;
        // Of one that was opened before only the door is closed.
        adb.shut();
        String no;
        try {
            int port = up();
            if (port > 0) {
                adb.open(name, password);
                open = true;
                later(openMs, this::close);
                return "pair ok " + port + (switchedOn ? " switched" : " was-on");
            }
            no = adb.wifi() == null ? "wifi" : "start";
        } catch (Exception e) {
            LinkShell.log("no pairing: " + e.getClass().getSimpleName());
            no = "failed";
        }
        close();
        return "pair no " + no;
    }

    /** Wireless debugging on: the port it listens on, 0 or less: there is no Wi-Fi, or it does not start. */
    private int up() throws Exception {
        boolean on = adb.on();
        // Switched off a moment ago: the port it had stands there until that is through.
        int port = on ? adb.port() : await(false);
        since = System.nanoTime();
        if (port > 0) return port;
        WifiInfo wifi = adb.wifi();
        if (wifi == null) return 0;
        switchedOn |= !on;
        adb.switchOn(wifi);
        return await(true);
    }

    /** Waits until it listens, or no longer does: the port it has then. */
    private int await(boolean up) throws Exception {
        long until = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(upMs);
        int port = adb.port();
        while (port > 0 != up && System.nanoTime() < until) {
            Thread.sleep(100);
            port = adb.port();
        }
        return port;
    }

    /** The door is closed at once, and the switch goes back when it was on long enough. */
    synchronized void close() {
        if (Build.VERSION.SDK_INT < 30) return;
        turn++;
        adb.shut();
        open = false;
        if (switchedOn) later(onMs - TimeUnit.NANOSECONDS.toMillis(System.nanoTime() - since), this::switchOff);
    }

    private void switchOff() {
        switchedOn = false;
        if (!adb.switchOff()) LinkShell.log("Wireless debugging stayed on");
    }

    /**
     * Off for the app, which had switched it on itself and may not switch it off
     * any more: the computer that had given the app that right took it back.
     * Whose it is, and how long it has been on, the app knows from its own note.
     * In the middle of a pairing it stays, and with it what that computer needs.
     */
    synchronized String wirelessOff() {
        if (Build.VERSION.SDK_INT < 30) return "wireless-off ok";
        if (open || switchedOn) return "wireless-off no busy";
        return adb.switchOff() ? "wireless-off ok" : "wireless-off no it stayed";
    }

    private void later(long ms, Runnable what) {
        int mine = turn;
        Thread t = new Thread(() -> {
            try {
                Thread.sleep(Math.max(0, ms));
            } catch (InterruptedException e) {
                return;
            }
            synchronized (this) {
                if (turn == mine) what.run();
            }
        }, "link-pairing");
        t.setDaemon(true);
        t.start();
    }

    /**
     * Whether Android would switch Wireless debugging on at the access point the
     * phone hangs on now without asking the person first. With nobody at the
     * phone the app cannot start its helper where it would ask, and learns of
     * that only then; while a helper is there, it can still do something about it.
     */
    String wifiTrusted() {
        Boolean trusted = null;
        try {
            WifiInfo wifi = Build.VERSION.SDK_INT < 30 ? null : adb.wifi();
            if (wifi != null) trusted = adb.trusts(wifi);
        } catch (Exception e) {
            LinkShell.log("nothing known about the Wi-Fi: " + e.getClass().getSimpleName());
        }
        return "wifi-trusted " + (trusted == null ? "unknown" : trusted ? "yes" : "no");
    }

    /**
     * The app's key taken off the phone's list of paired computers, for when
     * texts are switched off: nothing that opens a phone stays behind on it.
     * The list holds the person's own computers as well, so an entry that is
     * not called what the app calls itself is left alone, whoever asks.
     *
     * <p>The Wi-Fi stays trusted: Android takes that back only together with
     * every computer there is ("Revoke USB debugging authorizations").
     */
    synchronized String unpairKey(String fingerprint) {
        if (Build.VERSION.SDK_INT < 30) return "unpair-key ok";
        try {
            String name = adb.nameOf(fingerprint);
            if (name != null && !name.startsWith(OURS)) return "unpair-key no not ours";
            if (name != null) adb.takeOff(fingerprint);
            // Android does it on a thread of its own.
            for (int i = 0; i < 30 && adb.nameOf(fingerprint) != null; i++) Thread.sleep(100);
            return adb.nameOf(fingerprint) == null ? "unpair-key ok" : "unpair-key no it stayed";
        } catch (Exception e) {
            LinkShell.log("the app's key was not taken off: " + e.getClass().getSimpleName());
            return "unpair-key no failed";
        }
    }

    /**
     * Whether the app's key is on that list still: a person can take all of
     * them off at once ("Revoke USB debugging authorizations"), and the app
     * hears nothing of it until it wants to start its helper alone.
     */
    String hasKey(String fingerprint) {
        if (Build.VERSION.SDK_INT < 30) return "has-key no";
        try {
            return "has-key " + (adb.nameOf(fingerprint) != null ? "yes" : "no");
        } catch (Exception e) {
            return "has-key ? " + e.getClass().getSimpleName();
        }
    }
}
