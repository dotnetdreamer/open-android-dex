package com.ccrstech.openandroiddex.launcher;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.view.InputDevice;
import android.view.InputEvent;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.accessibility.AccessibilityWindowInfo;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

import java.util.ArrayList;
import java.util.List;

/**
 * The phone's helper (PhoneHelper, run as the shell on a phone): when the
 * phone's own screen goes dark and when it is lit again, and the input it puts
 * in for the app. The rules: a dark panel never outlives what asked for it, a
 * panel Android itself put out is left to Android, and a finger never stays
 * down when the app goes.
 *
 * <p>On a real phone, through the app and a browser: test/phone-remote/screen-off.mjs
 * (doc/phone-remote.md, "The phone's helper").
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 35)
public class PhoneHelperTest {

    /** The panel as a phone has it, and every call made to it. */
    static final class FakePower implements PhoneHelper.Power {
        volatile boolean awake = true;
        volatile boolean lit = true;
        volatile boolean failNext;
        /** SurfaceFlinger answers (its dump read); false: the helper cannot tell. */
        volatile boolean readable = true;
        /** This boot's mark: a helper of this app made the panel dark and none lit it since. */
        volatile boolean mark;
        final List<String> calls = java.util.Collections.synchronizedList(new ArrayList<>());

        @Override
        public Boolean lit() {
            return readable ? lit : null;
        }

        @Override
        public boolean markedDark() {
            return mark;
        }

        @Override
        public void markDark(boolean dark) {
            mark = dark;
        }

        @Override
        public void set(boolean on) throws Exception {
            calls.add(on ? "on" : "off");
            if (failNext) {
                failNext = false;
                throw new IllegalStateException("no panel found");
            }
            lit = on;
        }

        @Override
        public boolean awake() {
            return awake;
        }

        @Override
        public void wake() {
            calls.add("wake");
            awake = true;
            // Android lights the panel itself when it wakes the phone.
            lit = true;
        }
    }

    /** Input events, kept instead of put in. */
    static final class FakeInput implements PhoneHelper.Input {
        final List<InputEvent> events = new ArrayList<>();

        @Override
        public boolean inject(InputEvent e) {
            events.add(e);
            return true;
        }
    }

    /** A connection without a socket: what the helper says to it, kept. */
    private static final class FakeConn extends PhoneHelper.Conn {
        final List<String> heard = new ArrayList<>();

        FakeConn() {
            super(null, null, null);
        }

        @Override
        void say(String line) {
            heard.add(line);
        }
    }

    private FakePower power;
    private FakeInput input;
    private PhoneHelper helper;

    @Before
    public void setUp() {
        power = new FakePower();
        input = new FakeInput();
        helper = new PhoneHelper("com.ccrstech.linuxondroid", power, input);
    }

    // ── the panel ──

    @Test
    public void offDarkensThePanelAndOnLightsItAgain() {
        FakeConn c = new FakeConn();
        assertEquals("off", helper.handle(c, "off"));
        assertFalse(power.lit);
        assertTrue(helper.isDark());
        assertEquals("on", helper.handle(c, "on"));
        assertTrue(power.lit);
        assertFalse(helper.isDark());
    }

    @Test
    public void theConnectionThatDarkenedThePanelLightsItWhenItEnds() {
        // The app's process killed or updated: the kernel closes its socket.
        FakeConn c = new FakeConn();
        helper.handle(c, "off");
        helper.ended(c);
        assertTrue(power.lit);
        assertEquals(List.of("off", "on"), power.calls);
    }

    @Test
    public void anOldConnectionEndingLeavesTheNewOnesDarkPanel() {
        // The app back after its process went: the old connection's end comes after the new one's dark.
        FakeConn old = new FakeConn();
        FakeConn now = new FakeConn();
        helper.handle(old, "off");
        helper.handle(now, "off");
        helper.ended(old);
        assertFalse("the new connection's dark panel stays", power.lit);
        helper.ended(now);
        assertTrue(power.lit);
    }

    @Test
    public void aConnectionThatNeverDarkenedLightsNothing() {
        FakeConn c = new FakeConn();
        helper.handle(c, "on");
        helper.ended(c);
        assertEquals(List.of(), power.calls);
    }

    @Test
    public void thePowerButtonWhileDarkWakesThePhoneAndTellsTheApp() {
        // A person presses the phone's power button: Android puts the phone to sleep
        // (it believed the screen was on), and the helper wakes it, so the press
        // brings the screen back.
        FakeConn c = new FakeConn();
        helper.handle(c, "off");
        power.awake = false;
        helper.lookAwake();
        assertEquals(List.of("off", "wake"), power.calls);
        assertTrue(power.lit);
        assertEquals(List.of("asleep"), c.heard);
        assertFalse(helper.isDark());
        // The panel is Android's now: the connection's end lights nothing more.
        helper.ended(c);
        assertEquals(List.of("off", "wake"), power.calls);
    }

    @Test
    public void theComputersOwnLockIsSaidFirstAndLeftAlone() {
        FakeConn c = new FakeConn();
        helper.handle(c, "off");
        assertEquals("on", helper.handle(c, "forget"));
        power.awake = false;
        helper.lookAwake();
        assertEquals("not woken", List.of("off"), power.calls);
        assertEquals(List.of(), c.heard);
        helper.ended(c);
        assertEquals("a sleeping phone's panel is not lit", List.of("off"), power.calls);
    }

    @Test
    public void anAsleepPhoneIsNotDarkened() {
        power.awake = false;
        FakeConn c = new FakeConn();
        assertEquals("error asleep", helper.handle(c, "off"));
        assertEquals(List.of(), power.calls);
        assertFalse(helper.isDark());
    }

    @Test
    public void aPanelThatCannotBeFoundSaysSoAndStaysLit() {
        power.failNext = true;
        FakeConn c = new FakeConn();
        String r = helper.handle(c, "off");
        assertTrue(r, r.startsWith("error ") && r.contains("no panel found"));
        assertFalse(helper.isDark());
        helper.ended(c);
        assertEquals(List.of("off"), power.calls);
    }

    @Test
    public void aPanelThatWouldNotLightWhenItsConnectionEndedStaysOnRecordUntilLit() {
        // The app's process gone while dark, and the first try to light the panel fails.
        FakeConn c = new FakeConn();
        helper.handle(c, "off");
        power.failNext = true;
        helper.ended(c);
        assertFalse(power.lit);
        assertTrue("still dark because of the helper: a new connection is told so", helper.isDark());
        // The app back: its "on" lights it.
        FakeConn back = new FakeConn();
        assertEquals("on", helper.handle(back, "on"));
        assertTrue(power.lit);
        assertFalse(helper.isDark());
        assertEquals(List.of("off", "on", "on"), power.calls);
    }

    @Test
    public void aPanelLeftDarkByAnEndedConnectionIsLitAtTheWatchsNextLook() {
        FakeConn c = new FakeConn();
        helper.handle(c, "off");
        power.failNext = true;
        helper.ended(c);
        assertFalse(power.lit);
        helper.relightLeft();
        assertTrue(power.lit);
        assertFalse(helper.isDark());
        helper.relightLeft();
        assertEquals("nothing more once lit", List.of("off", "on", "on"), power.calls);
    }

    @Test
    public void theWatchLeavesALiveConnectionsDarkPanelAlone() {
        FakeConn c = new FakeConn();
        helper.handle(c, "off");
        helper.relightLeft();
        assertFalse(power.lit);
        assertEquals(List.of("off"), power.calls);
    }

    @Test
    public void theWatchDoesNotLightANewConnectionsDarkPanelForAnOldOne() {
        // The old connection's panel could not be lit; the app came back and wants it dark.
        FakeConn old = new FakeConn();
        helper.handle(old, "off");
        power.failNext = true;
        helper.ended(old);
        FakeConn now = new FakeConn();
        assertEquals("off", helper.handle(now, "off"));
        helper.relightLeft();
        assertFalse("the new connection's dark panel stays", power.lit);
        assertTrue(helper.isDark());
    }

    @Test
    public void aPanelLeftDarkWhileThePhoneSleepsIsAndroidsAgain() {
        FakeConn c = new FakeConn();
        helper.handle(c, "off");
        power.failNext = true;
        helper.ended(c);
        power.awake = false;
        helper.relightLeft();
        assertFalse(helper.isDark());
        assertEquals("not lit by the helper: Android lights it when it wakes the phone", List.of("off", "on"), power.calls);
    }

    @Test
    public void quitLightsThePanelEvenWhenTheFirstTryFails() {
        // Nothing is left to try again once this helper has gone.
        FakeConn c = new FakeConn();
        helper.handle(c, "off");
        power.failNext = true;
        assertEquals("bye", helper.handle(c, "quit"));
        assertTrue(power.lit);
        assertFalse(helper.isDark());
    }

    @Test
    public void quitFromANewerAppLightsThePanelAndLiftsTheFingerFirst() {
        FakeConn c = new FakeConn();
        helper.handle(c, "off");
        helper.handle(c, "touch d 5 5");
        assertEquals("bye", helper.handle(c, "quit"));
        assertTrue(power.lit);
        assertEquals(MotionEvent.ACTION_UP, ((MotionEvent) input.events.get(input.events.size() - 1)).getActionMasked());
    }

    // ── a panel another tool made dark (a DeX desktop's or scrcpy's screen off) ──

    /**
     * Another tool had the panel dark before the computer asked: the session's
     * end (here the app's connection ending) leaves it dark, so the other
     * tool's screen off stands. Before: lit, whoever had made it dark.
     */
    @Test
    public void aPanelAnotherToolMadeDarkStaysDarkWhenTheConnectionEnds() {
        power.lit = false;
        FakeConn c = new FakeConn();
        assertEquals("off", helper.handle(c, "off"));
        assertTrue("dark, as the computer asked", helper.isDark());
        helper.ended(c);
        assertFalse("left dark: the other tool's screen off", power.lit);
        assertFalse(power.calls.contains("on"));
        assertFalse(helper.isDark());
    }

    /** The app's own word for a session's end ({@code restore}): the same. */
    @Test
    public void restoreLeavesAPanelAnotherToolMadeDarkAsItWas() {
        power.lit = false;
        FakeConn c = new FakeConn();
        helper.handle(c, "off");
        assertEquals("on", helper.handle(c, "restore"));
        assertFalse(power.lit);
        assertFalse(power.calls.contains("on"));
        assertFalse(helper.isDark());
    }

    /** The helper going (an app with a newer one) leaves it dark too. */
    @Test
    public void quitLeavesAPanelAnotherToolMadeDarkAsItWas() {
        power.lit = false;
        FakeConn c = new FakeConn();
        helper.handle(c, "off");
        assertEquals("bye", helper.handle(c, "quit"));
        assertFalse(power.lit);
        assertFalse(power.calls.contains("on"));
    }

    /** The person at the computer pressing Screen on ({@code on}) asks for the screen: lit, whoever made it dark. */
    @Test
    public void thePersonsScreenOnLightsEvenAPanelAnotherToolMadeDark() {
        power.lit = false;
        FakeConn c = new FakeConn();
        helper.handle(c, "off");
        assertEquals("on", helper.handle(c, "on"));
        assertTrue(power.lit);
        assertEquals(List.of("on"), power.calls);
    }

    /** A panel the helper made dark itself: lit again at the session's end, as ever, and its mark kept meanwhile. */
    @Test
    public void restoreLightsAPanelTheHelperMadeDark() {
        FakeConn c = new FakeConn();
        helper.handle(c, "off");
        assertTrue("marked: a helper of this app made it dark", power.mark);
        assertEquals("on", helper.handle(c, "restore"));
        assertTrue(power.lit);
        assertFalse(power.mark);
        assertEquals(List.of("off", "on"), power.calls);
    }

    /**
     * Dark because a helper of this app died before lighting it again (its
     * mark is there): not another tool's, so lit at the session's end as
     * before.
     */
    @Test
    public void aPanelAnEarlierHelperLeftDarkIsLitAgainAsBefore() {
        power.lit = false;
        power.mark = true;
        FakeConn c = new FakeConn();
        helper.handle(c, "off");
        helper.ended(c);
        assertTrue(power.lit);
        assertFalse(power.mark);
    }

    /** SurfaceFlinger cannot be read: taken as lit, and the helper does as it always did. */
    @Test
    public void aPanelWhoseStateCannotBeReadIsTakenAsLit() {
        power.readable = false;
        FakeConn c = new FakeConn();
        helper.handle(c, "off");
        helper.ended(c);
        assertEquals(List.of("off", "on"), power.calls);
    }

    /** The next session starts afresh: a panel lit since is darkened and lit again by it. */
    @Test
    public void foundDarkIsForThatSessionOnly() {
        power.lit = false;
        FakeConn first = new FakeConn();
        helper.handle(first, "off");
        helper.ended(first);
        // The other tool lit it meanwhile.
        power.lit = true;
        FakeConn next = new FakeConn();
        helper.handle(next, "off");
        assertFalse(power.lit);
        helper.ended(next);
        assertTrue(power.lit);
        assertEquals(List.of("off", "on"), power.calls);
    }

    /** Asleep while marked: the panel is Android's, and the mark goes. */
    @Test
    public void theMarkGoesWhenThePhoneSleeps() {
        FakeConn c = new FakeConn();
        helper.handle(c, "off");
        assertTrue(power.mark);
        power.awake = false;
        helper.lookAwake();
        assertFalse(power.mark);
        helper.handle(c, "off");
        assertEquals("forget", "on", helper.handle(c, "forget"));
        assertFalse(power.mark);
    }

    @Test
    public void anythingElseIsRefused() {
        FakeConn c = new FakeConn();
        assertEquals("and not said again word for word: a password may be in it", "error unknown rm", helper.handle(c, "rm -rf /"));
        assertEquals(List.of(), power.calls);
        assertEquals(List.of(), input.events);
    }

    /** What a helper can do for the launcher alone (PhoneLinkHook) is no part of this app, and nothing of it is in it. */
    @Test
    public void whatOnlyTheLauncherHasIsRefused() {
        assertFalse(PhoneLinkHook.here());
        FakeConn c = new FakeConn();
        for (String line : new String[]{"link 1", "unlink", "pair a b", "unpair", "unpair-key AB:CD", "has-key AB:CD", "wireless-off", "wifi-trusted"}) {
            assertEquals("error unknown " + line.split(" ")[0], helper.handle(c, line));
        }
    }

    // ── input ──

    @Test
    public void aFingerIsATouchscreensDownMovesAndUp() {
        FakeConn c = new FakeConn();
        assertNull("input has no answer", helper.handle(c, "touch d 100 200"));
        helper.handle(c, "touch m 110 230");
        helper.handle(c, "touch u 110 230");
        assertEquals(3, input.events.size());
        int[] actions = {MotionEvent.ACTION_DOWN, MotionEvent.ACTION_MOVE, MotionEvent.ACTION_UP};
        long downAt = ((MotionEvent) input.events.get(0)).getDownTime();
        for (int i = 0; i < 3; i++) {
            MotionEvent e = (MotionEvent) input.events.get(i);
            assertEquals(actions[i], e.getActionMasked());
            assertEquals(InputDevice.SOURCE_TOUCHSCREEN, e.getSource());
            assertEquals(MotionEvent.TOOL_TYPE_FINGER, e.getToolType(0));
            assertEquals("one touch: one down time", downAt, e.getDownTime());
        }
        assertEquals(110f, ((MotionEvent) input.events.get(2)).getX(), 0.01);
        assertEquals(230f, ((MotionEvent) input.events.get(2)).getY(), 0.01);
    }

    @Test
    public void aFingerLeftDownIsLiftedWhenTheAppGoes() {
        FakeConn c = new FakeConn();
        helper.handle(c, "touch d 50 60");
        helper.handle(c, "touch m 70 80");
        helper.ended(c);
        MotionEvent last = (MotionEvent) input.events.get(input.events.size() - 1);
        assertEquals(MotionEvent.ACTION_UP, last.getActionMasked());
        assertEquals(70f, last.getX(), 0.01);
        // Nothing more after that: a second end lifts nothing.
        int n = input.events.size();
        helper.ended(c);
        assertEquals(n, input.events.size());
    }

    @Test
    public void aNewPressLiftsAFingerWhoseUpWasLost() {
        FakeConn c = new FakeConn();
        helper.handle(c, "touch d 10 10");
        helper.handle(c, "touch d 20 20");
        assertEquals(List.of(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP, MotionEvent.ACTION_DOWN),
                List.of(((MotionEvent) input.events.get(0)).getActionMasked(),
                        ((MotionEvent) input.events.get(1)).getActionMasked(),
                        ((MotionEvent) input.events.get(2)).getActionMasked()));
    }

    @Test
    public void movesWithoutAFingerDownAreDropped() {
        FakeConn c = new FakeConn();
        helper.handle(c, "touch m 10 10");
        helper.handle(c, "touch u 10 10");
        assertEquals(List.of(), input.events);
    }

    @Test
    public void theWheelIsAMousesScroll() {
        FakeConn c = new FakeConn();
        helper.handle(c, "scroll 300 400 0.0 -1.5");
        MotionEvent e = (MotionEvent) input.events.get(0);
        assertEquals(MotionEvent.ACTION_SCROLL, e.getActionMasked());
        assertEquals(InputDevice.SOURCE_MOUSE, e.getSource());
        assertEquals(-1.5f, e.getAxisValue(MotionEvent.AXIS_VSCROLL), 0.001);
        assertEquals(0f, e.getAxisValue(MotionEvent.AXIS_HSCROLL), 0.001);
        assertEquals(300f, e.getX(), 0.01);
    }

    @Test
    public void aKeyIsAKeyboardsKey() {
        FakeConn c = new FakeConn();
        int ctrl = KeyEvent.META_CTRL_ON | KeyEvent.META_CTRL_LEFT_ON;
        helper.handle(c, "key d " + KeyEvent.KEYCODE_A + " " + ctrl);
        helper.handle(c, "key u " + KeyEvent.KEYCODE_A + " " + ctrl);
        KeyEvent d = (KeyEvent) input.events.get(0), u = (KeyEvent) input.events.get(1);
        assertEquals(KeyEvent.ACTION_DOWN, d.getAction());
        assertEquals(KeyEvent.ACTION_UP, u.getAction());
        assertEquals(KeyEvent.KEYCODE_A, d.getKeyCode());
        assertTrue(d.isCtrlPressed());
        assertEquals(InputDevice.SOURCE_KEYBOARD, d.getSource());
    }

    @Test
    public void aBrokenInputLineIsDroppedQuietly() {
        FakeConn c = new FakeConn();
        assertNull(helper.handle(c, "touch d nowhere"));
        assertNull(helper.handle(c, "key d"));
        assertEquals(List.of(), input.events);
        assertEquals(List.of(), c.heard);
    }

    // ── the key: the app and the helper prove it to each other over the loopback port ──

    /** The helper's side on one accepted socket, the app's on the other end; what each side ends with. */
    private static Object[] shake(byte[] helperKey, byte[] appKey) throws Exception {
        PhoneHelper h = new PhoneHelper("com.ccrstech.linuxondroid", new FakePower(), new FakeInput());
        try (java.net.ServerSocket server = new java.net.ServerSocket(0, 1, java.net.InetAddress.getLoopbackAddress())) {
            final PhoneHelper.Conn[] helperSide = new PhoneHelper.Conn[1];
            Thread t = new Thread(() -> {
                try {
                    helperSide[0] = h.handshake(server.accept(), helperKey);
                } catch (java.io.IOException ignored) {
                    // the test's client failed first
                }
            });
            t.start();
            java.net.Socket s = new java.net.Socket(java.net.InetAddress.getLoopbackAddress(), server.getLocalPort());
            java.io.BufferedReader in = new java.io.BufferedReader(new java.io.InputStreamReader(s.getInputStream(),
                    java.nio.charset.StandardCharsets.UTF_8));
            Object appSide;
            try {
                appSide = PhoneHelperLink.handshake(s, in, appKey);
            } catch (java.io.IOException e) {
                appSide = e;
            }
            t.join(5000);
            s.close();
            return new Object[]{helperSide[0], appSide};
        }
    }

    @Test
    public void theAppAndTheHelperWithTheSameKeyTakeEachOther() throws Exception {
        byte[] key = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".getBytes();
        Object[] r = shake(key, key);
        assertTrue("the helper took the app", r[0] instanceof PhoneHelper.Conn);
        assertTrue("the app took the helper: " + r[1], r[1] instanceof String[]);
        assertEquals("on", ((String[]) r[1])[0]);
        assertEquals("the helper's version, for the app to compare", String.valueOf(PhoneHelper.PROTOCOL), ((String[]) r[1])[2]);
    }

    @Test
    public void aClientWithoutTheKeyIsRefusedByTheHelper() throws Exception {
        // Another app on the phone, which can reach the loopback port but has not the key.
        Object[] r = shake("the app's key".getBytes(), "a guess".getBytes());
        assertNull("the helper refused it", r[0]);
        assertTrue("and the client heard no proof", r[1] instanceof java.io.IOException);
    }

    @Test
    public void proofsAreTheKeysAndTheChallengesAndSaySideIsWhich() {
        byte[] key = "k".getBytes();
        String ch = PhoneHelper.challenge();
        assertEquals(32, ch.length());
        assertTrue(PhoneHelper.same(PhoneHelper.proof(key, "app", ch), PhoneHelper.proof(key, "app", ch)));
        // The helper's proof is not the app's: one cannot be sent back as the other.
        assertFalse(PhoneHelper.same(PhoneHelper.proof(key, "app", ch), PhoneHelper.proof(key, "helper", ch)));
        assertFalse(PhoneHelper.same(PhoneHelper.proof(key, "app", ch), PhoneHelper.proof("other".getBytes(), "app", ch)));
        assertFalse(PhoneHelper.same(null, "x"));
    }

    // ── the app's worker and the helper, over a real loopback connection ──

    /**
     * This test's helper on a loopback port: the helper's own handshake and
     * lines (run()'s loop, written out here because run() ends the process on
     * quit), with the stand-in panel.
     */
    static java.net.ServerSocket serveHelper(PhoneHelper h, byte[] key) throws Exception {
        java.net.ServerSocket server = new java.net.ServerSocket(0, 4, java.net.InetAddress.getLoopbackAddress());
        Thread accept = new Thread(() -> {
            while (!server.isClosed()) {
                java.net.Socket s;
                try {
                    s = server.accept();
                } catch (java.io.IOException closed) {
                    return;
                }
                Thread one = new Thread(() -> {
                    PhoneHelper.Conn c = h.handshake(s, key);
                    if (c == null) return;
                    try {
                        String line;
                        while ((line = c.reader().readLine()) != null) {
                            String reply = h.handle(c, line.trim());
                            if (reply != null) c.say(reply);
                        }
                    } catch (java.io.IOException gone) {
                        // the app's end
                    } finally {
                        h.ended(c);
                        c.close();
                    }
                }, "test-helper-conn");
                one.setDaemon(true);
                one.start();
            }
        }, "test-helper");
        accept.setDaemon(true);
        accept.start();
        return server;
    }

    private static boolean until(java.util.function.BooleanSupplier ok, long ms) throws InterruptedException {
        long end = System.currentTimeMillis() + ms;
        while (System.currentTimeMillis() < end) {
            if (ok.getAsBoolean()) return true;
            Thread.sleep(25);
        }
        return ok.getAsBoolean();
    }

    @Test
    public void anOnTheHelperCouldNotCarryOutIsNotReportedAsLitAndIsTriedAgain() throws Exception {
        android.content.Context app = org.robolectric.RuntimeEnvironment.getApplication();
        // The worker keeps the first context it was given (a static): this test's.
        java.lang.reflect.Field kept = PhoneHelperLink.class.getDeclaredField("app");
        kept.setAccessible(true);
        kept.set(null, null);
        org.robolectric.Shadows.shadowOf(app.getSystemService(android.os.PowerManager.class)).setIsInteractive(true);
        String key = "5a".repeat(32);
        java.net.ServerSocket server = serveHelper(new PhoneHelper(app.getPackageName(), power, input),
                key.getBytes(java.nio.charset.StandardCharsets.UTF_8));
        Object page = new Object();
        Object another = new Object();
        try {
            assertTrue(PhoneHelperLink.adopt(app, String.valueOf(server.getLocalPort()), key));
            PhoneHelperLink.session(app, page, true, true);
            assertTrue("dark for the page", until(() -> "off".equals(PhoneHelperLink.state()) && !power.lit, 8000));
            // The page wants it lit again, and the helper cannot: its answer is an error.
            power.failNext = true;
            PhoneHelperLink.session(app, page, true, false);
            assertTrue("the helper was asked", until(() -> power.calls.size() >= 2, 5000));
            assertFalse("an error is not reported as lit", until(() -> "on".equals(PhoneHelperLink.state()), 1500));
            assertEquals("off", PhoneHelperLink.state());
            assertFalse(power.lit);
            // Tried again at the worker's next look: a session's change here (else within 5 s).
            PhoneHelperLink.session(app, another, true, false);
            assertTrue("lit on the next try", until(() -> "on".equals(PhoneHelperLink.state()) && power.lit, 8000));
            assertEquals(List.of("off", "on", "on"), power.calls);
        } finally {
            PhoneHelperLink.session(app, page, false, false);
            PhoneHelperLink.session(app, another, false, false);
            until(() -> "none".equals(PhoneHelperLink.state()), 8000);
            server.close();
        }
    }

    /** The worker linked to this test's helper (the worker keeps the first context it was given: a static, so this test's). */
    private java.net.ServerSocket linkedHelper(android.content.Context app, String key) throws Exception {
        java.lang.reflect.Field kept = PhoneHelperLink.class.getDeclaredField("app");
        kept.setAccessible(true);
        kept.set(null, null);
        org.robolectric.Shadows.shadowOf(app.getSystemService(android.os.PowerManager.class)).setIsInteractive(true);
        java.net.ServerSocket server = serveHelper(new PhoneHelper(app.getPackageName(), power, input),
                key.getBytes(java.nio.charset.StandardCharsets.UTF_8));
        assertTrue(PhoneHelperLink.adopt(app, String.valueOf(server.getLocalPort()), key));
        return server;
    }

    /**
     * The computer's window closes while another tool (an Open Android DeX
     * desktop, scrcpy) has the phone's panel dark: the app's worker and the
     * helper leave it dark. Before, the window's close lit it, undoing the
     * other tool's screen off.
     */
    @Test
    public void aWindowClosingLeavesAPanelAnotherToolMadeDarkAsItWas() throws Exception {
        android.content.Context app = org.robolectric.RuntimeEnvironment.getApplication();
        power.lit = false;
        java.net.ServerSocket server = linkedHelper(app, "6b".repeat(32));
        Object page = new Object();
        try {
            PhoneHelperLink.session(app, page, true, true);
            assertTrue("the window's Screen off", until(() -> "off".equals(PhoneHelperLink.state()), 8000));
            // The window closes: its session ends.
            PhoneHelperLink.session(app, page, false, false);
            assertTrue(until(() -> "none".equals(PhoneHelperLink.state()), 8000));
            assertFalse("left dark: the other tool's screen off", power.lit);
            assertFalse(power.calls.contains("on"));
        } finally {
            PhoneHelperLink.session(app, page, false, false);
            until(() -> "none".equals(PhoneHelperLink.state()), 8000);
            server.close();
        }
    }

    /** The window's own Screen on still lights it: the person asked for the screen. */
    @Test
    public void theWindowsScreenOnLightsAPanelAnotherToolMadeDark() throws Exception {
        android.content.Context app = org.robolectric.RuntimeEnvironment.getApplication();
        power.lit = false;
        java.net.ServerSocket server = linkedHelper(app, "7c".repeat(32));
        Object page = new Object();
        try {
            PhoneHelperLink.session(app, page, true, true);
            assertTrue(until(() -> "off".equals(PhoneHelperLink.state()), 8000));
            PhoneHelperLink.session(app, page, true, false);
            assertTrue("lit by the person's Screen on", until(() -> "on".equals(PhoneHelperLink.state()) && power.lit, 8000));
            assertEquals(List.of("on"), power.calls);
        } finally {
            PhoneHelperLink.session(app, page, false, false);
            until(() -> "none".equals(PhoneHelperLink.state()), 8000);
            server.close();
        }
    }

    /**
     * A helper of an earlier protocol, as such a helper shakes hands: every
     * line it hears after the handshake goes into {@code heard}.
     */
    private static java.net.ServerSocket serveOldHelper(byte[] k, int version, List<String> heard) throws Exception {
        java.net.ServerSocket old = new java.net.ServerSocket(0, 4, java.net.InetAddress.getLoopbackAddress());
        Thread t = new Thread(() -> {
            while (!old.isClosed()) {
                try (java.net.Socket s = old.accept()) {
                    java.io.BufferedReader in = new java.io.BufferedReader(new java.io.InputStreamReader(s.getInputStream(), java.nio.charset.StandardCharsets.UTF_8));
                    java.io.OutputStream out = s.getOutputStream();
                    String mine = PhoneHelper.challenge();
                    out.write(("helper " + version + " " + mine + "\n").getBytes(java.nio.charset.StandardCharsets.UTF_8));
                    String[] w = String.valueOf(in.readLine()).split(" ");
                    if (w.length != 3 || !PhoneHelper.same(w[1], PhoneHelper.proof(k, "app", mine))) continue;
                    out.write(("ok " + PhoneHelper.proof(k, "helper", w[2]) + " on 35\n").getBytes(java.nio.charset.StandardCharsets.UTF_8));
                    String line;
                    while ((line = in.readLine()) != null) heard.add(line);
                } catch (java.io.IOException gone) {
                    // closed
                }
            }
        }, "old-helper");
        t.setDaemon(true);
        t.start();
        return old;
    }

    /**
     * A helper an update left running, of the protocol before {@code restore}
     * (1): its {@code on} would light another tool's dark screen at a
     * session's end. The app tells it to go at the handshake and asks it
     * nothing else, so the new helper is started instead. The same for the
     * protocol before {@code project} (2), which would answer Easy access with
     * "error unknown".
     */
    @Test
    public void anOlderHelperIsToldToGoAndAskedNothingElse() throws Exception {
        android.content.Context app = org.robolectric.RuntimeEnvironment.getApplication();
        java.lang.reflect.Field kept = PhoneHelperLink.class.getDeclaredField("app");
        kept.setAccessible(true);
        kept.set(null, null);
        org.robolectric.Shadows.shadowOf(app.getSystemService(android.os.PowerManager.class)).setIsInteractive(true);
        for (int version = 1; version < PhoneHelper.PROTOCOL; version++) {
            String key = (version == 1 ? "9e" : "8f").repeat(32);
            List<String> heard = java.util.Collections.synchronizedList(new ArrayList<>());
            java.net.ServerSocket old = serveOldHelper(key.getBytes(java.nio.charset.StandardCharsets.UTF_8), version, heard);
            Object page = new Object();
            try {
                // A rename onto a kept key fails on Windows (never on a phone): the last round's goes first.
                PhoneHelperLink.keyFile(app).delete();
                assertTrue(PhoneHelperLink.adopt(app, String.valueOf(old.getLocalPort()), key));
                PhoneHelperLink.session(app, page, true, true);
                assertTrue("version " + version + " told to go", until(() -> heard.contains("quit"), 8000));
                Thread.sleep(1500);
                assertEquals("nothing but quit", List.of("quit"), new ArrayList<>(new java.util.LinkedHashSet<>(heard)));
                assertFalse("never linked", PhoneHelperLink.linked());
            } finally {
                PhoneHelperLink.session(app, page, false, false);
                until(() -> "none".equals(PhoneHelperLink.state()), 8000);
                old.close();
            }
        }
    }

    /**
     * Settings' one question (Easy access) to a helper an update left
     * running, of the protocol before {@code project}: no answer for the app
     * (so it starts the new helper), and the old one is told to go, never
     * asked the question.
     */
    @Test
    public void oneQuestionToAnOlderHelperTellsItToGoAndGetsNoAnswer() throws Exception {
        android.content.Context app = org.robolectric.RuntimeEnvironment.getApplication();
        String key = "4d".repeat(32);
        List<String> heard = java.util.Collections.synchronizedList(new ArrayList<>());
        java.net.ServerSocket old = serveOldHelper(key.getBytes(java.nio.charset.StandardCharsets.UTF_8),
                PhoneHelper.PROTOCOL - 1, heard);
        try {
            assertTrue(PhoneHelperLink.adopt(app, String.valueOf(old.getLocalPort()), key));
            assertNull(PhoneHelperLink.askOnce(app, "project on", 3000));
            assertTrue("told to go", until(() -> heard.contains("quit"), 5000));
            assertFalse("never asked", heard.contains("project on"));
        } finally {
            old.close();
        }
    }

    /** A panel the helper made dark: the window's close lights it again, as ever. */
    @Test
    public void aWindowClosingLightsAPanelTheHelperMadeDark() throws Exception {
        android.content.Context app = org.robolectric.RuntimeEnvironment.getApplication();
        java.net.ServerSocket server = linkedHelper(app, "8d".repeat(32));
        Object page = new Object();
        try {
            PhoneHelperLink.session(app, page, true, true);
            assertTrue(until(() -> "off".equals(PhoneHelperLink.state()) && !power.lit, 8000));
            PhoneHelperLink.session(app, page, false, false);
            assertTrue(until(() -> "none".equals(PhoneHelperLink.state()) && power.lit, 8000));
            assertEquals(List.of("off", "on"), power.calls);
        } finally {
            PhoneHelperLink.session(app, page, false, false);
            until(() -> "none".equals(PhoneHelperLink.state()), 8000);
            server.close();
        }
    }

    // ── Easy access: this app's own PROJECT_MEDIA, and nothing else ──

    /** The shell's app-ops: every call kept; Android's change ({@link #android}) or a refusal. */
    static final class FakeOps implements PhoneHelper.Ops {
        final List<String> calls = java.util.Collections.synchronizedList(new ArrayList<>());
        /** Android's words for a refusal; null: Android takes the change. */
        volatile String refuse;
        /** What Android does on a change it takes (the settings tests set the app's op there). */
        volatile java.util.function.BiConsumer<String, Boolean> android = (pkg, on) -> { };
        /** How long Android takes over the change: a slow phone, or a helper that answers late. */
        volatile long delayMs;

        @Override
        public String project(String pkg, boolean on) {
            calls.add(pkg + " " + (on ? "on" : "off"));
            if (delayMs > 0) {
                try {
                    Thread.sleep(delayMs);
                } catch (InterruptedException e) {
                    Thread.currentThread().interrupt();
                }
            }
            if (refuse != null) return refuse;
            android.accept(pkg, on);
            return null;
        }
    }

    /**
     * Android's app-ops for one app, as {@code cmd appops} shows and sets
     * them. Android keeps a mode only when it is not the op's own default
     * ({@code opDefault}: "ignore" for PROJECT_MEDIA on the S25), and a mode
     * for the uid wins over the app's own.
     */
    static class FakeAppOps implements PhoneHelper.ShellOps.Shell {
        final String opDefault;
        /** The uid's mode, null with none; the app's own mode, null with none. */
        volatile String uid, pkg;
        final List<String> said = java.util.Collections.synchronizedList(new ArrayList<>());
        /** How long each command takes: past the time it is given, it gives no answer. */
        volatile long slowMs;

        FakeAppOps(String opDefault) {
            this.opDefault = opDefault;
        }

        @Override
        public String run(long ms, String... cmd) {
            said.add(String.join(" ", cmd));
            if (slowMs > 0) {
                try {
                    Thread.sleep(Math.min(slowMs, ms));
                } catch (InterruptedException e) {
                    Thread.currentThread().interrupt();
                }
                if (slowMs > ms) return null;
            }
            List<String> w = java.util.Arrays.asList(cmd);
            if ("get".equals(w.get(2))) {
                if (!"com.ccrstech.linuxondroid".equals(w.get(3))) return "Error: No UID for " + w.get(3) + " in user 0\n";
                StringBuilder s = new StringBuilder();
                if (uid != null) s.append("Uid mode: PROJECT_MEDIA: ").append(uid).append('\n');
                if (pkg != null) s.append("PROJECT_MEDIA: ").append(pkg).append("; time=+1s ago\n");
                return s.length() == 0 ? "No operations.\n" : s.toString();
            }
            String mode = w.get(w.size() - 1);
            String kept = mode.equals(opDefault) ? null : mode;
            if (w.contains("--uid")) {
                uid = kept;
            } else {
                pkg = kept;
            }
            return "";
        }
    }

    private static final String APP = "com.ccrstech.linuxondroid";

    /**
     * The S25's state after the stray probe (2026-11-24): a uid mode
     * "default" over the app's own allow. On clears the uid's line with
     * "ignore" (the op's default there), then allows, and reads Android back.
     */
    @Test
    public void shellOps_onClearsAUidModeFirst_thenAllows() {
        FakeAppOps android = new FakeAppOps("ignore");
        android.uid = "default";
        android.pkg = "allow";
        assertNull(new PhoneHelper.ShellOps(android, 5000).project(APP, true));
        assertNull("no uid line left", android.uid);
        assertEquals("allow", android.pkg);
        assertEquals(List.of(
                "cmd appops get " + APP + " PROJECT_MEDIA",
                "cmd appops set --uid " + APP + " PROJECT_MEDIA ignore",
                "cmd appops get " + APP + " PROJECT_MEDIA",
                "cmd appops set " + APP + " PROJECT_MEDIA allow",
                "cmd appops get " + APP + " PROJECT_MEDIA"), android.said);
    }

    /** A build where the op's own default is "default": "ignore" stays as a uid line, so "default" clears it. */
    @Test
    public void shellOps_whereDefaultIsTheOpsDefault_clearsWithDefault() {
        FakeAppOps android = new FakeAppOps("default");
        android.uid = "deny";
        assertNull(new PhoneHelper.ShellOps(android, 5000).project(APP, true));
        assertNull(android.uid);
        assertEquals("allow", android.pkg);
        assertTrue(android.said.contains("cmd appops set --uid " + APP + " PROJECT_MEDIA default"));
    }

    /** Off is "ignore", PROJECT_MEDIA's own default: never the word "default", which Android would keep as a mode. */
    @Test
    public void shellOps_offIsIgnore_neverTheWordDefault() {
        FakeAppOps android = new FakeAppOps("ignore");
        android.pkg = "allow";
        assertNull(new PhoneHelper.ShellOps(android, 5000).project(APP, false));
        assertNull("back to nothing kept: Android's default", android.pkg);
        assertNull(android.uid);
        for (String c : android.said) assertFalse(c, c.endsWith(" default"));
        assertTrue(android.said.contains("cmd appops set " + APP + " PROJECT_MEDIA ignore"));
    }

    /** A uid line that will not go: said, and the app's own mode is not touched. */
    @Test
    public void shellOps_aUidModeThatStays_isSaid() {
        FakeAppOps android = new FakeAppOps("never") {
            @Override
            public String run(long ms, String... cmd) {
                String r = super.run(ms, cmd);
                uid = "deny"; // something else keeps putting it back
                return r;
            }
        };
        android.uid = "deny";
        String why = new PhoneHelper.ShellOps(android, 5000).project(APP, true);
        assertTrue(why, why != null && why.startsWith("a mode for the whole app stays"));
        assertNull(android.pkg);
    }

    /** Android's own error (the app gone, say) is the answer, in Android's words. */
    @Test
    public void shellOps_androidsErrorIsTheAnswer() {
        FakeAppOps android = new FakeAppOps("ignore");
        String why = new PhoneHelper.ShellOps(android, 5000).project("com.nope.nothere", true);
        assertEquals("Error: No UID for com.nope.nothere in user 0", why);
    }

    /**
     * Android's commands hanging: the change gives up within its own time,
     * so the helper answers before the app stops waiting (PhoneEasyAccess
     * waits well past the helper's 12 s).
     */
    @Test
    public void shellOps_givesUpWithinItsTime() {
        FakeAppOps android = new FakeAppOps("ignore");
        android.slowMs = 60_000;
        long t0 = System.nanoTime();
        String why = new PhoneHelper.ShellOps(android, 400).project(APP, true);
        long took = (System.nanoTime() - t0) / 1_000_000L;
        assertTrue(why, why != null && why.contains("did not answer"));
        assertTrue("gave up after " + took + " ms", took < 1500);
        assertTrue("the helper's own limit sits well inside the app's wait",
                PhoneHelper.ShellOps.BUDGET_MS * 2 <= PhoneEasyAccess.answerMs);
    }

    @Test
    public void projectSetsThisAppsOwnScreenSharingAndNothingElse() {
        FakeOps ops = new FakeOps();
        PhoneHelper h = new PhoneHelper("com.ccrstech.linuxondroid", power, input, ops);
        FakeConn c = new FakeConn();
        assertEquals("project on", h.handle(c, "project on"));
        assertEquals("project off", h.handle(c, "project off"));
        // No other word, no other app, no mode named on the line: refused, Android not asked.
        assertEquals("error unknown project allow", h.handle(c, "project allow"));
        assertEquals("error unknown project on com.other.app", h.handle(c, "project on com.other.app"));
        assertEquals("error unknown project", h.handle(c, "project"));
        assertEquals(List.of("com.ccrstech.linuxondroid on", "com.ccrstech.linuxondroid off"), ops.calls);
        assertEquals(List.of(), power.calls);
        assertEquals(List.of(), input.events);
    }

    @Test
    public void projectRefusedByAndroidIsAnErrorInAndroidsWords() {
        FakeOps ops = new FakeOps();
        ops.refuse = "Error: No UID for com.ccrstech.linuxondroid in user 0\n";
        PhoneHelper h = new PhoneHelper("com.ccrstech.linuxondroid", power, input, ops);
        assertEquals("error Error: No UID for com.ccrstech.linuxondroid in user 0", h.handle(new FakeConn(), "project on"));
    }

    @Test
    public void aHelperThatSetsNoAppOpsSaysSo() {
        assertEquals("error no app-ops here", helper.handle(new FakeConn(), "project on"));
    }

    /**
     * {@code cmd appops get}'s answers, read the way Android decides. The
     * first two came from a Galaxy S25 Ultra (Android 17) on 2026-11-24: the
     * second, with a uid mode "default" left behind, did not let the app
     * through although its own line said allow.
     */
    @Test
    public void androidsAnswerIsReadAsAndroidDecides() {
        assertEquals(Boolean.TRUE, PhoneHelper.allowedIn("PROJECT_MEDIA: allow; time=+14h34m45s997ms ago\n"));
        assertEquals("the uid's mode wins", Boolean.FALSE,
                PhoneHelper.allowedIn("Uid mode: PROJECT_MEDIA: default\nPROJECT_MEDIA: allow; time=+14h34m46s82ms ago\n"));
        assertEquals("default", PhoneHelper.uidModeIn("Uid mode: PROJECT_MEDIA: default\r\nPROJECT_MEDIA: allow; time=+1s ago\r\n"));
        assertNull(PhoneHelper.uidModeIn("PROJECT_MEDIA: allow; time=+14h34m45s997ms ago\n"));
        assertEquals(Boolean.TRUE, PhoneHelper.allowedIn("Uid mode: PROJECT_MEDIA: allow\n"));
        assertEquals("nothing set: Android's default, never allow", Boolean.FALSE, PhoneHelper.allowedIn("No operations.\n"));
        assertEquals(Boolean.FALSE, PhoneHelper.allowedIn("PROJECT_MEDIA: ignore; time=+3s ago; rejectTime=+1s ago\n"));
        assertNull("an error is no answer", PhoneHelper.allowedIn("Error: No UID for com.nope.nothere in user 0\n"));
    }

    /**
     * Settings' one question ends while a computer's finger is down: the
     * press goes on, and only the computer's own connection lifts it. Before,
     * any connection's end lifted it.
     */
    @Test
    public void aConnectionThatPressedNothingLeavesTheComputersFingerDown() {
        FakeConn computer = new FakeConn();
        FakeConn question = new FakeConn();
        helper.handle(computer, "touch d 10 20");
        helper.ended(question);
        assertEquals("no up from the question's end", 1, input.events.size());
        helper.handle(computer, "touch m 12 24");
        helper.handle(computer, "touch u 12 24");
        assertEquals(MotionEvent.ACTION_UP, ((MotionEvent) input.events.get(2)).getActionMasked());
        helper.handle(computer, "touch d 30 30");
        helper.ended(computer);
        assertEquals("the computer's own end lifts its finger", MotionEvent.ACTION_UP,
                ((MotionEvent) input.events.get(input.events.size() - 1)).getActionMasked());
    }

    /**
     * Settings' one question over a real loopback connection while a
     * computer has the phone's screen off: the helper answers it, and the
     * computer's session goes on as it was.
     */
    @Test
    public void oneQuestionGetsItsAnswerAndLeavesAComputersSessionAlone() throws Exception {
        android.content.Context app = org.robolectric.RuntimeEnvironment.getApplication();
        java.lang.reflect.Field kept = PhoneHelperLink.class.getDeclaredField("app");
        kept.setAccessible(true);
        kept.set(null, null);
        org.robolectric.Shadows.shadowOf(app.getSystemService(android.os.PowerManager.class)).setIsInteractive(true);
        FakeOps ops = new FakeOps();
        String key = "3f".repeat(32);
        java.net.ServerSocket server = serveHelper(new PhoneHelper(app.getPackageName(), power, input, ops),
                key.getBytes(java.nio.charset.StandardCharsets.UTF_8));
        Object page = new Object();
        try {
            assertTrue(PhoneHelperLink.adopt(app, String.valueOf(server.getLocalPort()), key));
            PhoneHelperLink.session(app, page, true, true);
            assertTrue("dark for the computer", until(() -> "off".equals(PhoneHelperLink.state()) && !power.lit, 8000));
            assertEquals("project on", PhoneHelperLink.askOnce(app, "project on", 5000));
            assertEquals(List.of(app.getPackageName() + " on"), ops.calls);
            Thread.sleep(500);
            assertEquals("the computer's session goes on", "off", PhoneHelperLink.state());
            assertFalse("still dark", power.lit);
            assertEquals(List.of("off"), power.calls);
        } finally {
            PhoneHelperLink.session(app, page, false, false);
            until(() -> "none".equals(PhoneHelperLink.state()), 8000);
            server.close();
        }
    }

    /** No helper on the port: no answer, at once. */
    @Test
    public void oneQuestionWithNoHelperHasNoAnswer() throws Exception {
        android.content.Context app = org.robolectric.RuntimeEnvironment.getApplication();
        int free;
        try (java.net.ServerSocket s = new java.net.ServerSocket(0, 1, java.net.InetAddress.getLoopbackAddress())) {
            free = s.getLocalPort();
        }
        assertTrue(PhoneHelperLink.adopt(app, String.valueOf(free), "2c".repeat(32)));
        long t0 = System.currentTimeMillis();
        assertNull(PhoneHelperLink.askOnce(app, "project on", 5000));
        assertTrue("at once, not after the answer's wait", System.currentTimeMillis() - t0 < 2500);
    }

    // ── screens Android keeps from the accessibility service ──

    @Test
    public void protectedScreensAreKnownByTheirApp() {
        int app = AccessibilityWindowInfo.TYPE_APPLICATION, system = AccessibilityWindowInfo.TYPE_SYSTEM;
        assertEquals("permission", PhoneInput.protectedKind("com.google.android.permissioncontroller", app));
        assertEquals("permission", PhoneInput.protectedKind("com.android.permissioncontroller", app));
        assertEquals("install", PhoneInput.protectedKind("com.google.android.packageinstaller", app));
        assertEquals("system", PhoneInput.protectedKind("com.android.systemui", app));
        // SystemUI's bars and its notification shade take the service's taps.
        assertNull(PhoneInput.protectedKind("com.android.systemui", system));
        assertNull(PhoneInput.protectedKind("com.android.settings", app));
        assertNull(PhoneInput.protectedKind(null, app));
    }
}
