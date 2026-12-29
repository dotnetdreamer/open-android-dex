package com.ccrstech.openandroiddex.launcher.phonelink;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.junit.Assert.fail;

import static com.ccrstech.openandroiddex.launcher.FakeHelper.until;
import static org.robolectric.Shadows.shadowOf;

import android.Manifest;
import android.app.Application;
import android.os.PowerManager;
import android.provider.Settings;

import com.ccrstech.openandroiddex.launcher.FakeHelper;
import com.ccrstech.openandroiddex.launcher.FakeLinux;
import com.ccrstech.openandroiddex.launcher.FakeNet;
import com.ccrstech.openandroiddex.launcher.PhoneLinkHost;

import org.json.JSONObject;
import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.ConscryptMode;
import org.robolectric.shadows.ShadowBinder;
import org.robolectric.shadows.ShadowPowerManager;
import org.robolectric.shadows.ShadowSystemClock;

import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.Arrays;
import java.util.concurrent.TimeUnit;
import java.util.function.BooleanSupplier;

/** The connections to the helper, and the pairing that makes the phone able to start it alone. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34)
public class LinkPhoneTest {

    private final Application app = RuntimeEnvironment.getApplication();
    private final LinkPhone phone = new LinkPhone(app);
    private volatile FakeHelper helper;
    private FakeNet net;

    @Before
    public void aHelper() throws IOException {
        helper = new FakeHelper(app);
        LinkPhone.pairAnew();
    }

    @After
    public void end() {
        helper.close();
        if (net != null) net.close();
    }

    @Test
    public void withoutAHelper_thereIsNoConnection() throws IOException {
        helper.close();
        assertNull(phone.connect());
    }

    @Test
    public void aConnection_carriesLinesBothWays_fromItsFirstByteOn() throws Exception {
        try (LinkKeeper.Wire wire = phone.connect()) {
            assertNotNull(wire);
            FakeHelper.Link link = helper.link();
            wire.out().write("{\"t\":\"ping\",\"id\":1}\n".getBytes(StandardCharsets.UTF_8));
            assertEquals("{\"t\":\"ping\",\"id\":1}", link.next());
            String answer = "{\"t\":\"re\",\"id\":1,\"ok\":true}\n";
            link.raw(answer);
            byte[] got = new byte[answer.length()];
            int n = 0;
            while (n < got.length) n += wire.in().read(got, n, got.length - n);
            assertEquals(answer, new String(got, StandardCharsets.UTF_8));
        }
    }

    @Test
    public void aHelperFromBeforeTheTexts_isToldToGo() throws Exception {
        helper.answers = line -> "error unknown " + line;
        assertNull(phone.connect());
        // It went: the next look finds none, and today's is started.
        assertNull(phone.connect());
        assertEquals(Arrays.asList("link 1", "quit"), helper.asked(2));
    }

    @Test
    public void aHelperThatHasNoTime_isAskedOnceMore() throws IOException {
        helper.silent.set(1);
        try (LinkKeeper.Wire wire = phone.connect()) {
            assertNotNull(wire);
        }
        assertEquals(Arrays.asList("link 1"), helper.asked);
    }

    @Test
    public void aHelperThatCannot_saysWhy() {
        helper.answers = line -> "link no the texts cannot be read";
        try {
            phone.connect();
            fail();
        } catch (IOException e) {
            assertEquals("the texts cannot be read", e.getMessage());
        }
    }

    @Test
    public void pairing_opensTheDoorUnderAName_goesThroughIt_andClosesIt() throws IOException {
        helper.answers = line -> line.startsWith("pair ") ? "pair ok 37001" : line.equals("unpair") ? "unpair ok" : null;
        String[] used = new String[1];
        assertNull(LinkPhone.pair(app, (name, password) -> {
            used[0] = "pair " + name + " " + password;
            assertEquals("the door is still open", 1, helper.asked.size());
            return null;
        }));
        assertEquals(Arrays.asList(used[0], "unpair"), helper.asked);
        assertTrue(used[0], used[0].matches("pair oadx-[A-Za-z0-9]{8} [A-Za-z0-9]{12}"));
    }

    @Test
    public void pairingThatFails_closesTheDoorToo_andSaysWhy() throws IOException {
        helper.answers = line -> line.startsWith("pair ") ? "pair ok" : line.equals("unpair") ? "unpair ok" : null;
        assertEquals("not found", LinkPhone.pair(app, (name, password) -> "not found"));
        assertEquals("unpair", helper.asked.get(1));
    }

    @Test
    public void aHelperThatEndsBeforeItClosesTheDoor_leavesWirelessDebuggingAsItWasFound() throws Exception {
        shadowOf(app).grantPermissions(Manifest.permission.WRITE_SECURE_SETTINGS);
        helper.answers = line -> {
            wireless(1);
            return "pair ok 37001";
        };
        wireless(0);
        assertNull("paired is paired", LinkPhone.pair(app, (name, password) -> {
            helper.close();
            return null;
        }));
        // Not at once: a computer may be connecting by itself at this very moment.
        assertEquals(1, wireless());
        assertTrue(FakeHelper.switchOffIsPlanned(app));
        FakeHelper.twoMinutesLater(app);
        until("it was off", () -> wireless() == 0);
    }

    @Test
    public void whatIsSwitchedOnForAPairing_isWrittenDownFirst() throws Exception {
        shadowOf(app).grantPermissions(Manifest.permission.WRITE_SECURE_SETTINGS);
        wireless(0);
        boolean[] planned = new boolean[1];
        helper.answers = line -> {
            planned[0] |= line.startsWith("pair ") && FakeHelper.switchOffIsPlanned(app);
            return line.equals("unpair") ? "unpair ok" : "pair ok 37001";
        };
        assertNull(LinkPhone.pair(app, (name, password) -> null));
        assertTrue("before the helper is asked", planned[0]);
        assertFalse("over", FakeHelper.switchOffIsPlanned(app));

        // Everything dies in the middle of it, and Wireless debugging stays on.
        assertTrue(PhoneLinkHost.wirelessForAMoment(app));
        wireless(1);
        FakeHelper.twoMinutesLater(app);
        until("it is off again", () -> wireless() == 0);
        until("and forgotten", () -> !FakeHelper.switchOffIsPlanned(app));
    }

    @Test
    public void whereThisAppMayNotSwitchIt_itIsWrittenDownAsWell_andTheNextHelperSwitchesItOff() throws Exception {
        wireless(0);
        LinkFiles.of(app).write(LinkFiles.ON, "{}");
        helper.answers = line -> {
            wireless(1);
            return "pair ok 37001 switched";
        };
        assertNull(LinkPhone.pair(app, (name, password) -> {
            helper.close();
            return null;
        }));
        assertEquals(1, wireless());
        aHelper();
        helper.answers = line -> {
            if (line.equals("wireless-off")) wireless(0);
            return line.equals("wireless-off") ? "wireless-off ok" : "error unknown " + line;
        };
        LinkPhone.keepPaired(app, false);
        assertFalse("not in its first half minute", helper.asked.contains("wireless-off"));
        FakeHelper.switchedOnAMinuteAgo(app);
        LinkPhone.keepPaired(app, false);
        assertTrue(helper.asked.contains("wireless-off"));
        assertEquals(0, wireless());
        assertFalse(PhoneLinkHost.wirelessOnLoan(app));
    }

    // ── a start by the phone itself ──

    /** A phone that is paired with this app, has no helper, and is on a Wi-Fi where Wireless debugging runs or does not. */
    private FakeNet alone(BooleanSupplier allowed) throws Exception {
        shadowOf(app).grantPermissions(Manifest.permission.WRITE_SECURE_SETTINGS);
        helper.close();
        FakeHelper.paired(app);
        wireless(0);
        LinkFiles.of(app).write(LinkFiles.ON, "{}");
        net = new FakeNet(app);
        net.wifi("home", true);
        net.wirelessDebugging(allowed, () -> {
            try {
                aHelper();
            } catch (IOException e) {
                throw new AssertionError(e);
            }
        });
        return net;
    }

    private final LinkWifis wifis = new LinkWifis(LinkFiles.of(app));

    private String word() {
        return wifis.word(PhoneLinkHost.wifi(app));
    }

    /** The helper has gone, and nothing is left on of the last start. */
    private void theHelperGoes() {
        helper.close();
        wireless(0);
    }

    /** Android has asked so often on this Wi-Fi, and the last time was so many hours ago. */
    private void question(int times, int hoursAgo) throws Exception {
        LinkFiles files = LinkFiles.of(app);
        JSONObject all = files.json(LinkFiles.WIFIS);
        all.getJSONObject(PhoneLinkHost.wifi(app).network).put("times", times)
                .put("asked", System.currentTimeMillis() - TimeUnit.HOURS.toMillis(hoursAgo));
        files.write(LinkFiles.WIFIS, all.toString());
    }

    @Test
    public void whereWirelessDebuggingMayRun_thePhoneStartsItsHelperAlone() throws Exception {
        alone(() -> true);
        assertEquals("", phone.hindrance(false));
        assertEquals("", phone.start(false));
        assertEquals(LinkWifis.GOOD, word());
        assertTrue("on for a while yet, for a computer that connects by itself", wireless() == 1 && FakeHelper.switchOffIsPlanned(app));
        PowerManager.WakeLock lock = ShadowPowerManager.getLatestWakeLock();
        assertTrue("a phone that falls asleep would leave it on", lock.isHeld());
        ShadowSystemClock.advanceBy(40, TimeUnit.SECONDS);
        assertFalse(lock.isHeld());
        net.mobileData();
        assertEquals("wifi", phone.hindrance(false));
    }

    @Test
    public void androidsQuestion_isPutOnceForEachWifi_andThenOnlyToAPersonWhoAsksForIt() throws Exception {
        alone(() -> false);
        assertEquals("ask", phone.start(false));
        assertEquals(1, net.questions);
        assertEquals("ask", phone.hindrance(false));
        assertEquals("Try again", "", phone.hindrance(true));
        assertEquals("ask", phone.start(true));
        assertEquals(2, net.questions);
        net.wifi("elsewhere", true);
        assertEquals("", phone.hindrance(false));
        net.wifi("home", true);
        assertEquals("ask", phone.hindrance(false));
    }

    @Test
    public void aQuestionAtOneAccessPoint_isNotTheEndOfItInTheWholeHome() throws Exception {
        // Android up to 16 trusts one access point, and every router has one for each band.
        alone(() -> PhoneLinkHost.wifi(app).channel == 5180);
        net.wifi("home", 5180, true);
        assertEquals("", phone.start(false));
        theHelperGoes();
        net.wifi("home", 2437, true);
        assertEquals("nobody knows yet", "", phone.hindrance(false));
        assertEquals("ask", phone.start(false));
        assertEquals("ask", phone.hindrance(false));
        assertFalse("nor is the computer told that the phone can do it alone here", saysPaired());
        net.wifi("home", 5180, true);
        assertTrue(saysPaired());
        assertEquals("", phone.hindrance(false));
        assertEquals("", phone.start(false));
        assertEquals(1, net.questions);
    }

    @Test
    public void whereItHasRun_itIsTriedAgain_withOneQuestionADay_andLaterOneAWeek() throws Exception {
        boolean[] open = {true};
        alone(() -> open[0]);
        assertEquals("", phone.start(false));
        theHelperGoes();
        open[0] = false;
        assertEquals("it may have been the Wi-Fi that went", "failed", phone.start(false));
        assertEquals("so it is tried once more", "", phone.hindrance(false));
        assertEquals("ask", phone.start(false));
        question(1, 23);
        assertEquals("ask", phone.hindrance(false));
        question(6, 25);
        assertEquals("", phone.hindrance(false));
        assertEquals("ask", phone.start(false));
        question(7, 25);
        assertEquals("a week of that is enough", "ask", phone.hindrance(false));
        wifis.came(PhoneLinkHost.wifi(app));
        assertEquals("but it moves, so somebody is there", "", phone.hindrance(false));
        assertEquals("ask", phone.start(false));
        assertEquals("one for each day all the same", "ask", phone.hindrance(false));
        question(7, 7 * 24 + 1);
        assertEquals("", phone.hindrance(false));
        // The clock was set back: nobody waits for the old time to come.
        question(7, -5);
        assertEquals("", phone.hindrance(false));
        open[0] = true;
        assertEquals("", phone.start(false));
        assertEquals(LinkWifis.GOOD, word());
    }

    @Test
    public void whileAHelperIsThere_eachAccessPointOfTheHomeIsMadeGood() throws Exception {
        alone(() -> true);
        aHelper();
        net.wifi("home", 5180, true);
        wifis.paired(PhoneLinkHost.wifi(app), true);
        assertFalse(LinkPhone.mayPair(app, false));
        net.wifi("home", 2437, true);
        assertTrue("before a start has to do without it", LinkPhone.mayPair(app, false));
        wireless(1);
        assertFalse("not while it is on: Android trusts no place for that", LinkPhone.mayPair(app, false));
        wireless(0);
        wifis.paired(PhoneLinkHost.wifi(app), true);
        assertFalse(LinkPhone.mayPair(app, false));
        net.wifi("a café", 2437, true);
        assertFalse("not wherever the phone comes by", LinkPhone.mayPair(app, false));
        wifis.closed(PhoneLinkHost.wifi(app));
        assertFalse("nor where a person has said no", LinkPhone.mayPair(app, false));
        assertTrue("but where its computer is", LinkPhone.mayPair(app, true));
    }

    @Test
    public void whatAndroidHasOnItsList_countsMoreThanWhatWasThoughtOfAnAccessPoint() throws Exception {
        alone(() -> true);
        aHelper();
        String[] says = {"no"};
        helper.answers = line -> line.equals("wifi-trusted") ? "wifi-trusted " + says[0] : "error unknown " + line;
        // "Allow" was for once only, or this is the second box of the home, on the channel of the first.
        wifis.paired(PhoneLinkHost.wifi(app), true);
        assertFalse(saysPaired());
        assertEquals(LinkWifis.NO, word());
        assertTrue("while a helper is there", LinkPhone.mayPair(app, false));
        assertEquals("without one it is tried, once a day", "", phone.hindrance(false));
        wireless(1);
        assertTrue("it runs now", saysPaired());
        wireless(0);
        says[0] = "yes";
        assertTrue(saysPaired());
        assertEquals(LinkWifis.GOOD, word());
        assertFalse(LinkPhone.mayPair(app, false));
        for (String nothing : new String[]{"unknown", "something else"}) {
            says[0] = nothing;
            assertTrue(saysPaired());
            assertEquals(LinkWifis.GOOD, word());
        }
        // Where the question has come up it is not forgotten when that was.
        wifis.trusted(PhoneLinkHost.wifi(app), false);
        wifis.closed(PhoneLinkHost.wifi(app));
        says[0] = "no";
        assertFalse(saysPaired());
        assertEquals("ask", phone.hindrance(false));
    }

    @Test
    public void aPairing_makesAnAccessPointGood_onlyWhereAndroidSaysSo() throws Exception {
        alone(() -> true);
        aHelper();
        int[] later = {99};
        helper.answers = line -> line.equals("wifi-trusted") ? "wifi-trusted " + (later[0]-- > 0 ? "no" : "yes") : "error unknown " + line;
        assertTrue("it was on already, and nothing else was to be expected", LinkPhone.isPaired(app, false));
        assertEquals(LinkWifis.NO, word());
        assertFalse("not tried again so soon", LinkPhone.isPaired(app, true));
        assertEquals(LinkWifis.NO, word());
        later[0] = 1;
        assertTrue("Android writes it down a moment later", LinkPhone.isPaired(app, true));
        assertEquals(LinkWifis.GOOD, word());

        // A helper that cannot tell: Android trusts a place where it is switched on for a pairing.
        helper.answers = line -> "error unknown " + line;
        net.wifi("home", 2437, true);
        assertTrue(LinkPhone.isPaired(app, false));
        assertEquals(LinkWifis.NO, word());
        assertTrue(LinkPhone.isPaired(app, true));
        assertEquals(LinkWifis.GOOD, word());
    }

    @Test
    public void aWifiThatThePhoneKeepsComingBackTo_isNotForgottenForThoseThatItComesBy() {
        PhoneLinkHost.Wifi home = new PhoneLinkHost.Wifi("home", 5180);
        wifis.paired(home, true);
        for (int i = 0; i < 100; i++) {
            // Robolectric's clock for this is the computer's own, and two of them may be the same.
            until1ms();
            wifis.closed(new PhoneLinkHost.Wifi("café " + i, 2437));
            until1ms();
            wifis.came(home);
        }
        assertEquals(LinkWifis.GOOD, wifis.word(home));
        assertEquals("", wifis.word(new PhoneLinkHost.Wifi("café 1", 2437)));
    }

    private static void until1ms() {
        for (long now = System.currentTimeMillis(); System.currentTimeMillis() == now; ) Thread.onSpinWait();
    }

    @Test
    public void aVpn_isNotTakenForTheWifiUnderIt() throws Exception {
        alone(() -> true);
        PhoneLinkHost.Wifi home = PhoneLinkHost.wifi(app);
        net.vpn();
        assertEquals(home.network, PhoneLinkHost.wifi(app).network);
        assertEquals(home.channel, PhoneLinkHost.wifi(app).channel);
    }

    @Test
    @ConscryptMode(ConscryptMode.Mode.OFF)
    public void switchedOff_aHelperIsStartedForTheLastTime_onlyWhereAndroidHasNothingToAsk() throws Exception {
        alone(() -> true);
        String key = FakeHelper.paired(app);
        LinkFiles files = LinkFiles.of(app);
        files.remove(LinkFiles.ON);
        files.write(LinkFiles.LEFT, "0");
        LinkSetup setup = new LinkSetup(app);
        setup.putBack(true);
        assertEquals("nobody wants a question for something that is off", 0, wireless());
        assertEquals("and that was no try", 0, files.number(LinkFiles.LEFT));
        wifis.paired(PhoneLinkHost.wifi(app), true);
        setup.putBack(true);
        assertEquals(Arrays.asList("unpair-key " + key, "unlink", "quit"), helper.asked(3));
        assertFalse(files.has(LinkFiles.LEFT));
    }

    @Test
    public void whereAndroidHadAsked_aComputersHelper_isUsedToPairAtOnce() throws Exception {
        alone(() -> false);
        assertEquals("ask", phone.start(false));
        aHelper();
        assertTrue(LinkPhone.mayPair(app, true));
        LinkPhone.isPaired(app, true);
        assertEquals("", phone.hindrance(false));
        assertFalse(LinkPhone.mayPair(app, true));
    }

    @Test
    public void onePhoneThatHangsUp_hasNotForgottenThisApp_butTwiceItHas_untilItIsAskedAgain() throws Exception {
        alone(() -> true);
        PhoneLinkHost.Wifi wifi = PhoneLinkHost.wifi(app);
        PhoneLinkHost.Start no = new PhoneLinkHost.Start(PhoneLinkHost.PAIRING_FORGOTTEN, true, true);
        assertEquals("adb may have ended in that second", "failed", phone.came(wifi, no));
        assertEquals("", phone.hindrance(false));
        assertEquals("", phone.came(wifi, new PhoneLinkHost.Start(PhoneLinkHost.HERE, true, true)));
        assertEquals("not in a row", "failed", phone.came(wifi, no));
        assertEquals("pc", phone.came(wifi, no));
        assertEquals("pc", phone.hindrance(false));
        assertFalse(saysPaired());
        File said = LinkFiles.of(app).file(LinkFiles.UNPAIRED);
        assertTrue(said.setLastModified(System.currentTimeMillis() - TimeUnit.HOURS.toMillis(7)));
        assertEquals("nobody else would ever find out", "", phone.hindrance(false));
        assertEquals("", phone.start(false));
        assertFalse(said.exists());
    }

    @Test
    @ConscryptMode(ConscryptMode.Mode.OFF)
    public void whatThisAppMayNoLongerSwitchOff_theNextHelperDoes_andGoesOnlyThen() throws Exception {
        shadowOf(app).grantPermissions(Manifest.permission.WRITE_SECURE_SETTINGS);
        String key = FakeHelper.paired(app);
        LinkFiles.of(app).write(LinkFiles.LEFT, "0");
        wireless(0);
        PhoneLinkHost.wirelessForAMoment(app);
        wireless(1);
        // A computer has taken back the right that it had given.
        shadowOf(app).denyPermissions(Manifest.permission.WRITE_SECURE_SETTINGS);
        helper.answers = line -> {
            if (line.equals("wireless-off")) wireless(0);
            return line.split(" ")[0] + " ok";
        };
        LinkSetup setup = new LinkSetup(app);
        assertTrue(setup.status().getBoolean("left"));
        assertTrue(setup.status().getBoolean("loan"));
        JSONObject described = new JSONObject();
        PhoneLink.describe(app, described);
        assertTrue("the computer is to take nothing more back", described.getBoolean("texts"));
        setup.putBack(false);
        assertEquals("on for some seconds only: a computer may just be connecting by itself", Arrays.asList(), helper.asked);
        // Whoever is first at it: also when Android's alarm has seen that it is off, the rest is still to be done.
        FakeHelper.switchedOnAMinuteAgo(app);
        setup.putBack(false);
        assertEquals(Arrays.asList("wireless-off", "unpair-key " + key, "unlink", "quit"), helper.asked(4));
        assertFalse(setup.status().getBoolean("left"));
        assertFalse(setup.status().getBoolean("loan"));
        PhoneLink.describe(app, described);
        assertFalse(described.getBoolean("texts"));
    }

    @Test
    @ConscryptMode(ConscryptMode.Mode.OFF)
    public void aPairingThatEndsAfterOff_isUndoneAsWell() throws Exception {
        String key = FakeHelper.paired(app);
        helper.answers = line -> line.startsWith("unpair-key ") ? "unpair-key ok" : "unlink ok";
        LinkPhone.isPaired(app, true);
        assertEquals(Arrays.asList("unpair-key " + key, "unlink", "quit"), helper.asked(3));
        assertFalse(PhoneLinkHost.paired(app));
        assertFalse(LinkFiles.of(app).has(LinkFiles.LEFT));

        // With no helper there any more it is written down.
        FakeHelper.paired(app);
        LinkPhone.isPaired(app, true);
        assertTrue(LinkFiles.of(app).has(LinkFiles.LEFT));
    }

    @Test
    public void aYesThatComesLater_wasGivenForThisApp_andIsSwitchedOffAgain() throws Exception {
        boolean[] yes = new boolean[1];
        alone(() -> yes[0]);
        assertEquals("ask", phone.start(false));
        // A person says yes, and Android itself switches it on.
        yes[0] = true;
        wireless(1);
        assertEquals("", phone.hindrance(false));
        assertEquals("", phone.start(false));
        assertEquals("for once perhaps", LinkWifis.DOUBT, word());
        assertTrue(FakeHelper.switchOffIsPlanned(app));
        assertFalse(LinkPhone.mayPair(app, false));
        wireless(0);
        assertTrue("once it is off again, a pairing makes it for good", LinkPhone.mayPair(app, false));
    }

    @Test
    public void aYesThatNobodyHadAUseForAnyMore_isSwitchedOffByTheNextLook() throws Exception {
        boolean[] yes = new boolean[1];
        alone(() -> yes[0]);
        assertEquals("ask", phone.start(false));
        // Meanwhile a computer has started a helper, and the ten minutes that a start waits for an answer are over.
        aHelper();
        FakeHelper.twoMinutesLater(app);
        until("nothing is planned any more", () -> !FakeHelper.switchOffIsPlanned(app));
        yes[0] = true;
        wireless(1);
        LinkPhone.keepPaired(app, false);
        assertTrue(FakeHelper.switchOffIsPlanned(app));

        // A day after the question it is that person's own switch.
        FakeHelper.twoMinutesLater(app);
        until("off", () -> wireless() == 0);
        LinkFiles.of(app).remove(LinkFiles.WIFIS);
        wifis.closed(PhoneLinkHost.wifi(app));
        question(1, 25);
        wireless(1);
        LinkPhone.keepPaired(app, false);
        assertFalse(FakeHelper.switchOffIsPlanned(app));
    }

    @Test
    public void whatAPersonSwitchedOn_isUsed_andStaysOn() throws Exception {
        alone(() -> true);
        wireless(1);
        assertEquals("", phone.start(false));
        assertEquals(1, wireless());
        assertFalse(FakeHelper.switchOffIsPlanned(app));
    }

    @Test
    public void theAppPairsAnew_beforeAndroidForgetsItsKey() throws Exception {
        alone(() -> true);
        LinkFiles files = LinkFiles.of(app);
        assertFalse("paired a moment ago", LinkPhone.mayPair(app, false));
        FakeHelper.pairedDaysAgo(app, 4);
        assertFalse("on a Wi-Fi that Android may not know: not yet", LinkPhone.mayPair(app, false));
        FakeHelper.pairedDaysAgo(app, 6);
        assertTrue(LinkPhone.mayPair(app, false));
        wifis.paired(PhoneLinkHost.wifi(app), true);
        FakeHelper.pairedDaysAgo(app, 3);
        assertFalse(LinkPhone.mayPair(app, false));
        FakeHelper.pairedDaysAgo(app, 4);
        assertTrue(LinkPhone.mayPair(app, false));
        // A switch in the developer options: keys are kept for ever.
        Settings.Global.putLong(app.getContentResolver(), "adb_allowed_connection_time", 0);
        FakeHelper.pairedDaysAgo(app, 400);
        assertFalse(LinkPhone.mayPair(app, false));
        files.write(LinkFiles.UNPAIRED, "");
        assertTrue("but this one is gone", LinkPhone.mayPair(app, false));
        net.mobileData();
        assertFalse(LinkPhone.mayPair(app, false));
    }

    @Test
    public void withLinuxAtRest_theHelperIsStartedForThatOnly_andOnlyWhenItIsTime() throws Exception {
        alone(() -> true);
        FakeHelper before = helper;
        LinkPhone.keepPaired(app, true);
        assertEquals("nothing to do yet", before, helper);
        FakeHelper.pairedDaysAgo(app, 6);
        LinkPhone.keepPaired(app, false);
        assertEquals("Linux runs, and sees to its helper itself", before, helper);
        LinkPhone.keepPaired(app, true);
        assertNotEquals(before, helper);
        until("it is asked to pair", () -> helper.asked.stream().anyMatch(line -> line.startsWith("pair ")));
    }

    @Test
    public void aHelperThatSaysTheLineBack_isNotQuoted_forThereIsAPasswordInIt() throws IOException {
        helper.answers = line -> "error unknown " + line;
        assertEquals("it does not know how", LinkPhone.pair(app, (name, password) -> null));
    }

    @Test
    public void switchedOff_withNoHelperThere_theNextOneTakesItBack() throws Exception {
        helper.close();
        PhoneLinkProvider door = Robolectric.buildContentProvider(PhoneLinkProvider.class).create().get();
        ShadowBinder.setCallingUid(2000);
        try {
            LinkFiles files = LinkFiles.of(app);
            door.call("off", null, null);
            assertFalse("nothing was on", new LinkSetup(app).status().getBoolean("left"));
            files.write(LinkFiles.ON, "{}");
            door.call("off", null, null);
            assertTrue("the computer is told, and starts one", new LinkSetup(app).status().getBoolean("left"));

            aHelper();
            helper.answers = line -> "unlink ok";
            ShadowSystemClock.advanceBy(3, TimeUnit.SECONDS);
            until("the next one is asked", () -> {
                ShadowSystemClock.advanceBy(3, TimeUnit.SECONDS);
                door.call("status", null, null);
                return helper.asked.contains("quit");
            });
            assertEquals("unlink", helper.asked.get(0));
            assertFalse(new LinkSetup(app).status().getBoolean("left"));
        } finally {
            ShadowBinder.reset();
        }
    }

    @Test
    public void switchedOn_beforeThat_nothingIsTakenBack() throws Exception {
        LinkFiles files = LinkFiles.of(app);
        files.write(LinkFiles.LEFT, "3");
        assertTrue(new LinkSetup(app).left());
        new FakeLinux(app);
        new LinkSetup(app).on(false);
        assertFalse(files.has(LinkFiles.LEFT));
        new LinkSetup(app).putBack(true);
        assertEquals(Arrays.asList(), helper.asked);
    }

    @Test
    public void aHelperFromBeforeAnUpdate_makesRoomOnce() throws Exception {
        assertFalse("today's", LinkPhone.sendOldOneAway(app));
        shadowOf(app.getPackageManager()).getInternalMutablePackageInfo(app.getPackageName()).lastUpdateTime
                = System.currentTimeMillis() + 60_000;
        until("it is seen", () -> LinkPhone.sendOldOneAway(app));
        assertEquals(Arrays.asList("quit"), helper.asked(1));
        // The clock had been wrong, and the next one looks as old.
        helper.close();
        aHelper();
        assertFalse(LinkPhone.sendOldOneAway(app));
        assertEquals(Arrays.asList(), helper.asked);
    }

    @Test
    public void wirelessDebuggingThatAPersonSwitchedOn_staysOn() throws IOException {
        shadowOf(app).grantPermissions(Manifest.permission.WRITE_SECURE_SETTINGS);
        wireless(1);
        helper.answers = line -> "pair ok 37001";
        LinkPhone.pair(app, (name, password) -> {
            helper.close();
            return "not found";
        });
        assertEquals(1, wireless());
    }

    // Robolectric's Conscrypt, unlike Android's, does not read a kept RSA key back whole.
    @Test
    @ConscryptMode(ConscryptMode.Mode.OFF)
    public void switchedOff_theAppIsNoLongerOnThePhonesListOfComputers() throws Exception {
        String key = FakeHelper.paired(app);
        assertTrue(PhoneLinkHost.paired(app));
        File ofThePairing = new File(app.getNoBackupFilesDir(), "phone-helper");
        Files.write(new File(ofThePairing, "port").toPath(), new byte[]{'1'});
        LinkFiles files = LinkFiles.of(app);
        wifis.paired(new PhoneLinkHost.Wifi("home", 5180), true);
        helper.answers = line -> line.startsWith("unpair-key ") ? "unpair-key ok" : "unlink ok";
        new LinkSetup(app).off();
        assertEquals(Arrays.asList("unpair-key " + key, "unlink", "quit"), helper.asked(3));
        assertFalse(PhoneLinkHost.paired(app));
        assertEquals("nothing of the pairing", 0, ofThePairing.list().length);
        assertFalse("nor which Wi-Fis there were", files.has(LinkFiles.WIFIS));
        assertFalse("nor the key to a helper that is gone", PhoneLinkHost.helperKey(app).exists());
        assertNotEquals("the next pairing has a key of its own", key, FakeHelper.paired(app));
    }

    @Test
    @ConscryptMode(ConscryptMode.Mode.OFF)
    public void switchedOff_withNobodyToStrikeItOffThatList_theAppKeepsItsKey() throws Exception {
        String key = FakeHelper.paired(app);
        // A helper from before that verb, one that will not, and none at all.
        helper.answers = line -> "error unknown " + line;
        new LinkSetup(app).off();
        assertEquals(Arrays.asList("unpair-key " + key, "unlink", "quit"), helper.asked(3));
        aHelper();
        helper.answers = line -> "unpair-key no it stayed";
        new LinkSetup(app).off();
        assertEquals(Arrays.asList("unpair-key " + key, "unlink", "quit"), helper.asked(3));
        new LinkSetup(app).off();
        assertTrue(PhoneLinkHost.paired(app));
        assertEquals(key, FakeHelper.paired(app));
    }

    /** A minute later: whether the computer is told that the phone starts its helper alone. */
    private boolean saysPaired() throws Exception {
        ShadowSystemClock.advanceBy(61, TimeUnit.SECONDS);
        return new LinkSetup(app).status().getBoolean("paired");
    }

    @Test
    @ConscryptMode(ConscryptMode.Mode.OFF)
    public void aKeyThatAPersonTookOffThatList_isNotCalledPaired() throws Exception {
        LinkFiles files = LinkFiles.of(app);
        assertFalse(saysPaired());
        String key = FakeHelper.paired(app);
        helper.answers = line -> line.equals("has-key " + key) ? "has-key yes" : "error unknown " + line;
        assertFalse("nothing that this app may switch on, and it is off", saysPaired());
        shadowOf(app).grantPermissions(Manifest.permission.WRITE_SECURE_SETTINGS);
        assertTrue(saysPaired());
        helper.answers = line -> line.equals("has-key " + key) ? "has-key no" : "error unknown " + line;
        until("the helper is asked", () -> !saysPaired());
        assertTrue("so that it is paired again", files.has(LinkFiles.UNPAIRED));

        // Paired again, and a helper that cannot tell, or none: what was found out last holds.
        files.remove(LinkFiles.UNPAIRED);
        helper.answers = line -> "error unknown " + line;
        assertTrue(saysPaired());
        helper.close();
        assertTrue(saysPaired());
        // The phone itself has refused the key.
        files.write(LinkFiles.UNPAIRED, "");
        assertFalse(saysPaired());
    }

    private void wireless(int on) {
        Settings.Global.putInt(app.getContentResolver(), "adb_wifi_enabled", on);
    }

    private int wireless() {
        return Settings.Global.getInt(app.getContentResolver(), "adb_wifi_enabled", -1);
    }

    @Test
    public void aPhoneThatWillNot_isNotPaired() throws IOException {
        helper.answers = line -> "pair no wifi";
        assertEquals("pair no wifi", LinkPhone.pair(app, (name, password) -> {
            throw new AssertionError("no door was opened");
        }));
        assertEquals(1, helper.asked.size());
    }
}
