package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.net.wifi.WifiInfo;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

import java.lang.reflect.Array;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.TimeUnit;

/**
 * When Wireless debugging goes on and off again for a pairing, with Android's
 * side of it pretended, and Android's list of paired computers, which holds the
 * person's own ones too. (The real side needs a phone.)
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 35)
public class PairingTest {

    private static final String OURS = "AA:BB", THEIRS = "CC:DD";

    private final Pretended adb = new Pretended();

    /** Android's switch, whose port comes and goes a little after it, the door for a new computer, and the list. */
    private static final class Pretended extends AdbWifi {
        final Map<String, String> paired = new ConcurrentHashMap<>();
        volatile boolean on, starts = true, wifi = true, stays;
        /** Whether the Wi-Fi is on Android's list; null: Android does not say. */
        volatile Boolean trusted;
        volatile String door;
        volatile int switched;
        private volatile long at = now() - 10_000;

        @Override
        int port() {
            boolean through = now() - at > 40;
            return starts && on == through ? 37_001 : -1;
        }

        @Override
        boolean on() {
            return on;
        }

        @Override
        WifiInfo wifi() throws Exception {
            return wifi ? (WifiInfo) Refl.make(WifiInfo.class, new Class<?>[]{}) : null;
        }

        @Override
        void switchOn(WifiInfo wifi) {
            turn(true);
        }

        @Override
        Boolean trusts(WifiInfo wifi) {
            return trusted;
        }

        @Override
        boolean switchOff() {
            if (!stays) turn(false);
            return !on;
        }

        private void turn(boolean on) {
            at = now();
            this.on = on;
            switched++;
        }

        @Override
        void open(String name, String password) {
            door = name + " " + password;
        }

        @Override
        void shut() {
            door = null;
        }

        @Override
        String nameOf(String fingerprint) {
            return paired.get(fingerprint);
        }

        @Override
        void takeOff(String fingerprint) {
            paired.remove(fingerprint);
        }
    }

    private static long now() {
        return TimeUnit.NANOSECONDS.toMillis(System.nanoTime());
    }

    /** Off again, and how long that took from {@code since}. */
    private long offAfter(long since) throws InterruptedException {
        while (adb.on && now() - since < 10_000) Thread.sleep(5);
        assertFalse("it stayed on", adb.on);
        return now() - since;
    }

    /** A computer that connects by itself is not cut off in the middle of it, however soon the app is done; and nobody waits for that. */
    @Test
    public void theSwitchStaysOnAWhile() throws Exception {
        Pairing p = new Pairing(adb, 60_000, 3000, 5000);
        long at = now();
        assertEquals("pair ok 37001 switched", p.open("name", "secret"));
        assertEquals("name secret", adb.door);
        p.close();
        assertNull("the door is closed at once", adb.door);
        assertTrue("cut off, or the answer waited until it was off", adb.on);
        // Said twice, as the app does when it is not sure.
        p.close();
        long took = offAfter(at);
        assertTrue("off after " + took, took >= 3000);
        assertEquals(2, adb.switched);
    }

    @Test
    public void aPersonsOwnStaysOn() throws Exception {
        adb.on = true;
        Pairing p = new Pairing(adb, 60_000, 100, 5000);
        assertEquals("pair ok 37001 was-on", p.open("name", "secret"));
        p.close();
        Thread.sleep(400);
        assertTrue(adb.on);
        assertEquals(0, adb.switched);
    }

    /** One more pairing while the switch waits to go back: the time counts anew, and the switch goes back all the same. */
    @Test
    public void aSecondOneCountsAnew() throws Exception {
        Pairing p = new Pairing(adb, 60_000, 3000, 5000);
        p.open("one", "secret");
        p.close();
        Thread.sleep(1000);
        long at = now();
        assertEquals("it is on for the first one still", "pair ok 37001 switched", p.open("two", "secret"));
        assertEquals("two secret", adb.door);
        p.close();
        long took = offAfter(at);
        assertTrue("off after " + took, took >= 3000);
        assertEquals("on once, off once", 2, adb.switched);
        // And one right after it went off, while its port still stands there.
        assertEquals("pair ok 37001 switched", p.open("three", "secret"));
        assertTrue(adb.on);
        p.close();
        offAfter(now());
    }

    /** The app that asked is gone. */
    @Test
    public void nobodySaysThatHeIsDone() throws Exception {
        Pairing p = new Pairing(adb, 300, 100, 5000);
        long at = now();
        p.open("name", "secret");
        long took = offAfter(at);
        assertTrue("off after " + took, took >= 300);
        assertNull(adb.door);
    }

    @Test
    public void whatDoesNotStartGoesBackToo() throws Exception {
        Pairing p = new Pairing(adb, 60_000, 200, 200);
        adb.starts = false;
        assertEquals("pair no start", p.open("name", "secret"));
        offAfter(now());
        assertEquals(2, adb.switched);
        adb.wifi = false;
        assertEquals("pair no wifi", p.open("name", "secret"));
        Thread.sleep(300);
        assertEquals("nothing was touched", 2, adb.switched);
        assertNull(adb.door);
    }

    /** What the app had switched on itself, and may not switch off any more. */
    @Test
    public void offForTheApp() throws Exception {
        adb.on = true;
        Pairing p = new Pairing(adb, 60_000, 1000, 5000);
        assertEquals("pair ok 37001 was-on", p.open("one", "secret"));
        assertEquals("in the middle of a pairing", "wireless-off no busy", p.wirelessOff());
        assertTrue(adb.on);
        p.close();
        assertEquals("wireless-off ok", p.wirelessOff());
        assertFalse(adb.on);
        assertEquals("off already", "wireless-off ok", p.wirelessOff());
        // It went on for this pairing: done with, but on for a while still.
        assertEquals("pair ok 37001 switched", p.open("two", "secret"));
        p.close();
        assertEquals("wireless-off no busy", p.wirelessOff());
        assertTrue(adb.on);
        offAfter(now());
        adb.on = adb.stays = true;
        assertEquals("wireless-off no it stayed", p.wirelessOff());
    }

    /** Whether Android would ask the person here: only looked up, and "unknown" where nobody can say. */
    @Test
    public void wouldAndroidAsk() {
        Pairing p = new Pairing(adb, 60_000, 100, 100);
        assertEquals("wifi-trusted unknown", p.wifiTrusted());
        adb.trusted = false;
        assertEquals("wifi-trusted no", p.wifiTrusted());
        adb.trusted = true;
        assertEquals("wifi-trusted yes", p.wifiTrusted());
        adb.wifi = false;
        assertEquals("no Wi-Fi", "wifi-trusted unknown", p.wifiTrusted());
        assertEquals(0, adb.switched);
        assertNull(adb.door);
    }

    /** Only what the app put there itself is taken off the list. */
    @Test
    public void theAppsOwnKey() {
        Pairing p = new Pairing(adb, 60_000, 100, 100);
        adb.paired.put(OURS, "OpenAndroidDeX@N55");
        adb.paired.put(THEIRS, "somebody@pc");
        assertEquals("has-key yes", p.hasKey(OURS));
        assertEquals("unpair-key ok", p.unpairKey(OURS));
        assertEquals("has-key no", p.hasKey(OURS));
        assertEquals("gone already", "unpair-key ok", p.unpairKey(OURS));
        assertEquals("unpair-key no not ours", p.unpairKey(THEIRS));
        assertEquals("has-key yes", p.hasKey(THEIRS));
    }

    /** Android 13 and later: an array of its own pairs. */
    @Test
    public void anArray() throws Exception {
        Class<?> pair = Refl.cls("android.debug.FingerprintAndPairDevice"), device = Refl.cls("android.debug.PairDevice");
        Object all = Array.newInstance(pair, 2);
        String[][] is = {{THEIRS, "somebody@pc"}, {OURS, "OpenAndroidDeX@N55"}};
        for (int i = 0; i < is.length; i++) {
            Object d = Refl.make(device, new Class<?>[]{}), p = Refl.make(pair, new Class<?>[]{});
            Refl.set(device, d, "guid", is[i][0]);
            Refl.set(device, d, "name", is[i][1]);
            Refl.set(pair, p, "device", d);
            Array.set(all, i, p);
        }
        check(all);
    }

    /** Android 11 and 12: a map, and a class with getters. */
    @Test
    @Config(sdk = 30)
    public void aMap() throws Exception {
        Class<?> device = Refl.cls("android.debug.PairDevice");
        Class<?>[] types = {String.class, String.class, boolean.class};
        check(Map.of("their key", Refl.make(device, types, "somebody@pc", THEIRS, true), "our key", Refl.make(device, types, "OpenAndroidDeX@N55", OURS, false)));
    }

    private static void check(Object all) throws Exception {
        assertEquals("OpenAndroidDeX@N55", AdbWifi.nameOf(all, OURS));
        assertEquals("somebody@pc", AdbWifi.nameOf(all, THEIRS));
        assertNull(AdbWifi.nameOf(all, "EE:FF"));
    }

    /** Where the phone has nothing of it, or does not let us: a word that says so, and the app goes on without. */
    @Test
    public void aPhoneThatDoesNot() {
        assertEquals("pair no failed", LinkShell.verb("test", "pair a b"));
        assertEquals("pair no a name and a password", LinkShell.verb("test", "pair a"));
        assertEquals("unpair-key no failed", LinkShell.verb("test", "unpair-key " + OURS));
        assertEquals("unpair-key no a fingerprint", LinkShell.verb("test", "unpair-key"));
        String said = LinkShell.verb("test", "has-key " + OURS);
        assertTrue(said, said.startsWith("has-key ? "));
        assertEquals("has-key ? a fingerprint", LinkShell.verb("test", "has-key"));
        assertEquals("unpair ok", LinkShell.verb("test", "unpair"));
        assertEquals("wireless-off no it stayed", LinkShell.verb("test", "wireless-off"));
        assertEquals("wifi-trusted unknown", LinkShell.verb("test", "wifi-trusted"));
    }

    @Test
    @Config(sdk = 29)
    public void android10HasNoneOfIt() {
        Pairing p = new Pairing(adb, 60_000, 100, 100);
        assertEquals("pair no android", p.open("a", "b"));
        p.close();
        adb.trusted = true;
        assertEquals("wifi-trusted unknown", p.wifiTrusted());
        assertEquals("unpair-key ok", p.unpairKey(OURS));
        assertEquals("has-key no", p.hasKey(OURS));
        assertEquals("wireless-off ok", p.wirelessOff());
        assertEquals(0, adb.switched);
    }
}
