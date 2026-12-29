package com.ccrstech.openandroiddex.launcher.phonelink;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import com.ccrstech.openandroiddex.launcher.FakeHelper;

import org.json.JSONObject;
import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

import java.io.IOException;
import java.util.Arrays;
import java.util.List;
import java.util.Locale;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.atomic.AtomicLong;

/**
 * The way between Linux and the phone's helper, with real sockets on both sides:
 * the helper's greeting and "link 1" as LinkPhone speaks them, a program that
 * calls, and a phone whose helper goes and comes as the test says.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34)
public class LinkServerTest {

    /** The real connection to a (pretended) helper, and the rest of the phone as the test wants it. */
    private final class Phone implements LinkKeeper.Phone {
        final LinkPhone real = new LinkPhone(RuntimeEnvironment.getApplication());
        final List<String> states = new CopyOnWriteArrayList<>();
        final List<Boolean> starts = new CopyOnWriteArrayList<>();
        volatile boolean on = true;
        volatile String hindrance = "";
        /** What a start comes to; it may bring a helper about first. */
        volatile java.util.function.Supplier<String> start = () -> LinkKeeper.FAILED;

        @Override
        public boolean on() {
            return on;
        }

        @Override
        public LinkKeeper.Wire connect() throws IOException {
            return real.connect();
        }

        @Override
        public String hindrance(boolean asked) {
            return hindrance;
        }

        @Override
        public String start(boolean asked) {
            starts.add(asked);
            return start.get();
        }

        @Override
        public void stands(String state, String why) {
            states.add(why == null ? state : state + ": " + why);
        }

        @Override
        public long settling() {
            return settles.get() - now();
        }

        /** Robolectric's own clock stands still. */
        @Override
        public long now() {
            return System.nanoTime() / 1_000_000;
        }
    }

    /** Until then the Wi-Fi is one that has only just come. */
    private final AtomicLong settles = new AtomicLong();
    private final Phone phone = new Phone();
    private FakeGuest.Door door;
    private LinkKeeper keeper;
    private LinkServer server;
    private FakeHelper helper;

    @Before
    public void open() throws IOException {
        door = new FakeGuest.Door();
        keeper = new LinkKeeper(phone, new long[]{50, 200, 400}, 60_000);
        server = new LinkServer(door, keeper, () -> { });
        keeper.open();
        server.open();
    }

    @After
    public void close() {
        server.close();
        if (helper != null) helper.close();
    }

    private FakeHelper helper() throws IOException {
        return helper = new FakeHelper(RuntimeEnvironment.getApplication());
    }

    private String starts() {
        try {
            helper();
            return "";
        } catch (IOException e) {
            return LinkKeeper.FAILED;
        }
    }

    @Test
    public void linesPassBothWays_onceTheHelperIsReady() throws Exception {
        helper();
        FakeGuest guest = new FakeGuest(door);
        assertEquals("ready", guest.state());
        FakeHelper.Link link = helper.link();

        guest.say("{\"t\":\"hello\",\"id\":1}");
        assertEquals("{\"t\":\"hello\",\"id\":1}", link.next());
        link.say("{\"t\":\"re\",\"id\":1,\"ok\":true,\"model\":\"\u00dcbung \u20ac \ud83d\ude00\"}");
        assertEquals("{\"t\":\"re\",\"id\":1,\"ok\":true,\"model\":\"\u00dcbung \u20ac \ud83d\ude00\"}", guest.next());
        assertEquals(Arrays.asList("ready"), phone.states);
    }

    @Test
    public void withoutAHelper_itSaysStarting_answersAtOnce_andGoesOnWhenThereIsOne() throws Exception {
        CountDownLatch asked = new CountDownLatch(1);
        phone.start = () -> {
            try {
                asked.await();
            } catch (InterruptedException closing) {
                return LinkKeeper.FAILED;
            }
            return starts();
        };
        FakeGuest guest = new FakeGuest(door);
        assertEquals("starting", guest.state());
        guest.say("{\"t\":\"threads\",\"id\":7,\"limit\":50}");
        JSONObject no = new JSONObject(guest.next());
        assertEquals(7, no.getInt("id"));
        assertEquals("nolink", no.getString("error"));
        assertFalse(no.getBoolean("ok"));

        asked.countDown();
        assertEquals("ready", guest.state());
        guest.say("{\"t\":\"hello\",\"id\":8}");
        assertEquals("{\"t\":\"hello\",\"id\":8}", helper.link().next());
        assertEquals(Arrays.asList(false), phone.starts);
    }

    @Test
    public void theHelperGoesAndComes_andTheProgramStaysOnTheLine() throws Exception {
        FakeHelper first = helper();
        phone.start = this::starts;
        FakeGuest guest = new FakeGuest(door);
        assertEquals("ready", guest.state());
        FakeHelper.Link link = first.link();
        // Half a line, and dead: that half reaches nobody.
        link.raw("{\"t\":\"new\",\"message\":{\"te");
        sleep(100);
        first.close();

        assertEquals("ready", guest.stateAfterStarting());
        FakeHelper.Link next = helper.link();
        assertNotNull(next);
        guest.say("{\"t\":\"hello\",\"id\":2}");
        assertEquals("{\"t\":\"hello\",\"id\":2}", next.next());
        assertFalse(guest.hungUp);
    }

    @Test
    public void whatIsInTheWay_isSaid_andLookedAtAgainWhenWoken() throws Exception {
        phone.hindrance = LinkKeeper.WIFI;
        FakeGuest guest = new FakeGuest(door);
        assertEquals("wifi", guest.state());
        assertTrue(phone.starts.isEmpty());

        phone.hindrance = "";
        phone.start = this::starts;
        keeper.wake();
        assertEquals("ready", guest.stateAfterStarting());
    }

    @Test
    public void twoFailures_andItNeedsTheComputer_butItIsTriedOn() throws Exception {
        FakeGuest guest = new FakeGuest(door);
        assertEquals("pc", guest.stateAfterStarting());
        assertTrue(phone.starts.size() >= 2);
        // Without another word to the person until there is a helper.
        phone.start = this::starts;
        assertEquals("ready", guest.state());
        assertEquals(Arrays.asList("starting", "pc", "ready"), phone.states);
    }

    @Test
    public void aWifiThatHasJustCome_getsAWhile_andTheProgramWaitsWithAGoodWord() throws Exception {
        phone.hindrance = LinkKeeper.WIFI;
        FakeGuest guest = new FakeGuest(door);
        assertEquals("wifi", guest.state());
        phone.hindrance = "";
        phone.start = this::starts;
        long from = phone.now();
        settles.set(from + 700);
        keeper.wifi();
        assertEquals("starting", guest.state());
        assertEquals("ready", guest.state());
        assertTrue("not before", phone.now() - from >= 700);
        assertEquals(Arrays.asList(false), phone.starts);
    }

    @Test
    public void atTheEdgeOfAWifi_thatComesAndGoes_notEveryComingIsAStart() throws Exception {
        FakeGuest guest = new FakeGuest(door);
        assertEquals("pc", guest.stateAfterStarting());
        phone.hindrance = LinkKeeper.WIFI;
        assertEquals("wifi", guest.state());
        phone.start = this::starts;
        int before = phone.starts.size();
        phone.hindrance = "";
        for (int i = 0; i < 5; i++) {
            keeper.wifi();
            sleep(50);
        }
        assertEquals("it has failed often enough a moment ago", before, phone.starts.size());
        assertEquals("pc", guest.state());
        // A person who asks waits for nothing.
        guest.say("{\"t\":\"retry\"}");
        assertEquals("ready", guest.stateAfterStarting());
        assertEquals(true, phone.starts.get(before));
    }

    @Test
    public void tryAgain_isForThisSide_andMayAskThePersonSomething() throws Exception {
        phone.hindrance = LinkKeeper.PC;
        FakeGuest guest = new FakeGuest(door);
        assertEquals("pc", guest.state());
        phone.hindrance = "";
        phone.start = () -> {
            sleep(200);
            return LinkKeeper.ASK;
        };
        guest.say("{\"t\":\"retry\"}");
        assertEquals("ask", guest.stateAfterStarting());
        assertEquals(Arrays.asList(true), phone.starts);
        // It has no answer of its own.
        assertNull(guest.within(200));

        helper();
        keeper.wake();
        assertEquals("ready", guest.state());
        guest.say("{\"t\":\"retry\"}");
        guest.say("{\"t\":\"ping\",\"id\":3}");
        assertEquals("{\"t\":\"ping\",\"id\":3}", helper.link().next());
    }

    @Test
    public void aHelperThatCannot_isQuoted() throws Exception {
        helper().answers = line -> "link no the phone's texts cannot be read";
        FakeGuest guest = new FakeGuest(door);
        JSONObject said = new JSONObject(guest.next());
        assertEquals("failed", said.getString("state"));
        assertEquals("the phone's texts cannot be read", said.getString("why"));
        assertEquals("the phone's own", Locale.getDefault().getLanguage(), said.getString("lang"));
        assertTrue(phone.starts.isEmpty());
    }

    @Test
    public void aHelperFromBeforeTheTexts_isSentAway_andTodaysStarted() throws Exception {
        FakeHelper old = helper();
        old.answers = line -> "error unknown " + line;
        phone.start = this::starts;
        FakeGuest guest = new FakeGuest(door);
        assertEquals("ready", guest.stateAfterStarting());
        assertEquals(Arrays.asList("link 1", "quit"), old.asked(2));
    }

    @Test
    public void aLongLine_passesWhole_withWhatComesRightAfterIt() throws Exception {
        helper();
        FakeGuest guest = new FakeGuest(door);
        assertEquals("ready", guest.state());
        FakeHelper.Link link = helper.link();
        StringBuilder data = new StringBuilder();
        while (data.length() < 1_900_000) data.append("abcdefghijklmnopqrstuvwxyz0123456789");
        String picture = "{\"t\":\"re\",\"id\":9,\"data\":\"" + data + "\"}";
        link.raw(picture + "\n{\"t\":\"changed\"}\n{\"t\":\"cha");
        link.raw("nged\",\"thread\":5}\n");
        assertEquals(picture, guest.next());
        assertEquals("{\"t\":\"changed\"}", guest.next());
        assertEquals("{\"t\":\"changed\",\"thread\":5}", guest.next());
        guest.say(picture);
        guest.say("{\"t\":\"ping\",\"id\":10}");
        assertEquals(picture, link.next());
        assertEquals("{\"t\":\"ping\",\"id\":10}", link.next());
    }

    @Test
    public void aProgramThatNoLongerReads_holdsUpNobodyElse() throws Exception {
        helper();
        FakeGuest stuck = new FakeGuest(door, false);
        FakeHelper.Link first = helper.link();
        // More than any buffer on the way takes.
        Thread flood = new Thread(() -> {
            String line = "{\"t\":\"changed\",\"why\":\"" + new String(new char[60_000]).replace('\0', 'x') + "\"}";
            try {
                for (int i = 0; i < 1000; i++) first.say(line);
            } catch (IOException closed) {
                // the test is over
            }
        });
        flood.setDaemon(true);
        flood.start();
        sleep(300);

        FakeGuest guest = new FakeGuest(door);
        assertEquals("ready", guest.state());
        FakeHelper.Link second = helper.link();
        guest.say("{\"t\":\"ping\",\"id\":1}");
        assertEquals("{\"t\":\"ping\",\"id\":1}", second.next());
        second.say("{\"t\":\"re\",\"id\":1,\"ok\":true}");
        assertEquals("{\"t\":\"re\",\"id\":1,\"ok\":true}", guest.next());
        assertTrue(flood.isAlive());
        assertNotNull(stuck);
    }

    @Test
    public void whoHangsUp_takesItsOwnConnectionAlong_andNoOther() throws Exception {
        helper();
        FakeGuest one = new FakeGuest(door);
        assertEquals("ready", one.state());
        FakeHelper.Link first = helper.link();
        FakeGuest two = new FakeGuest(door);
        assertEquals("ready", two.state());
        FakeHelper.Link second = helper.link();
        one.close();
        for (int i = 0; i < 600 && !first.ended(); i++) sleep(50);
        assertTrue(first.ended());
        assertFalse(second.ended());
        two.say("{\"t\":\"ping\",\"id\":4}");
        assertEquals("{\"t\":\"ping\",\"id\":4}", second.next());
        // One who left while it waited leaves nothing open behind it.
        assertNull(helper.links.poll());
    }

    @Test
    public void aHelperThatLetsGoAtOnce_isNotAskedWithoutAPause() throws Exception {
        helper();
        Thread dropper = new Thread(() -> {
            try {
                for (FakeHelper.Link l; (l = helper.link()) != null; ) l.close();
            } catch (InterruptedException | IOException over) {
                // the test is over
            }
        });
        dropper.setDaemon(true);
        dropper.start();
        FakeGuest guest = new FakeGuest(door);
        sleep(1500);
        // 50 ms, 200 ms and then 400 ms between them, not thousands.
        int n = helper.asked.size();
        assertTrue(n + " connections", n <= 10);
        for (int i = 0; i < 600 && helper.asked.size() < 4; i++) sleep(50);
        assertTrue(helper.asked.size() >= 4);
        assertTrue(String.valueOf(phone.states), phone.states.contains("failed: the connection to the phone does not last"));
        assertFalse(guest.hungUp);
    }

    @Test
    public void theWindowIsAskedFor_onTheDesktopOnly() throws Exception {
        helper();
        door.desktop = false;
        FakeGuest single = new FakeGuest(door);
        assertEquals("ready", single.state());
        assertFalse(server.hasDesktop());
        assertFalse(server.show());
        door.desktop = true;
        FakeGuest desktop = new FakeGuest(door);
        assertEquals("ready", desktop.state());
        assertTrue(server.hasDesktop());
        assertTrue(server.show());
        assertEquals("{\"t\":\"show\",\"what\":\"messages\"}", desktop.next());
        assertNull(single.within(200));
    }

    @Test
    public void theScreenTheDesktopIsSeenOn_comesRightAfterTheLink_andWhenItChanges() throws Exception {
        helper();
        server.screen("phone");
        FakeGuest guest = new FakeGuest(door);
        assertEquals("ready", guest.state());
        assertEquals("{\"t\":\"screen\",\"on\":\"phone\"}", guest.next());
        server.screen("phone");
        server.screen("computer");
        assertEquals("{\"t\":\"screen\",\"on\":\"computer\"}", guest.next());
        server.screen("");
        assertEquals("{\"t\":\"screen\",\"on\":null}", guest.next());
        assertNull(guest.within(200));
    }

    @Test
    public void theScreenIsNotSaid_toAWindowOfItsOwn_norWhenNobodyKnows() throws Exception {
        helper();
        FakeGuest desktop = new FakeGuest(door);
        assertEquals("ready", desktop.state());
        assertNull("nothing is known yet", desktop.within(200));
        door.desktop = false;
        FakeGuest single = new FakeGuest(door);
        assertEquals("ready", single.state());
        server.screen("phone");
        assertEquals("{\"t\":\"screen\",\"on\":\"phone\"}", desktop.next());
        assertNull(single.within(200));
    }

    @Test
    public void closed_itHangsUpOnBothSides() throws Exception {
        helper();
        FakeGuest guest = new FakeGuest(door);
        assertEquals("ready", guest.state());
        FakeHelper.Link link = helper.link();
        server.close();
        for (int i = 0; i < 600 && !(guest.hungUp && link.ended()); i++) sleep(50);
        assertTrue(guest.hungUp);
        assertTrue(link.ended());
    }

    private static void sleep(long ms) {
        try {
            Thread.sleep(ms);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
    }
}
