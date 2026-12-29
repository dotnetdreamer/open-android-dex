package com.ccrstech.openandroiddex.launcher.phonelink;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.content.Context;

import com.ccrstech.openandroiddex.launcher.FakeLinux;
import com.ccrstech.openandroiddex.launcher.PhoneLinkHost;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.Arrays;
import java.util.TreeSet;

/** Our files into Linux and out again: only what is new, nothing half, and nothing of anybody else's. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34)
public class LinkGuestTest {

    private static final String PROGRAM = "usr/local/lib/oadx-phone/oadx-phone";
    private static final String STAGE = "usr/local/lib/oadx-phone/oadx-stage";
    private static final String ICON = "root/Desktop/oadx-messages.desktop";

    private final CarriedFiles app = new CarriedFiles();
    private Context ctx;
    private FakeLinux linux;
    private File rootfs;
    private LinkFiles files;
    private LinkGuest guest;

    @Before
    public void phone() {
        ctx = RuntimeEnvironment.getApplication();
        linux = new FakeLinux(ctx);
        linux.chosen("void", true);
        linux.ready();
        rootfs = new File(linux.root, "rootfs");
        files = LinkFiles.of(ctx);
        guest = new LinkGuest(ctx, app);
    }

    private File in(String path) {
        return new File(rootfs, path);
    }

    private String read(String path) throws IOException {
        return new String(Files.readAllBytes(in(path).toPath()), StandardCharsets.UTF_8);
    }

    private void write(String path, String words) throws IOException {
        in(path).getParentFile().mkdirs();
        Files.write(in(path).toPath(), words.getBytes(StandardCharsets.UTF_8));
    }

    /** Every file and folder in Linux. */
    private TreeSet<String> all() throws IOException {
        TreeSet<String> all = new TreeSet<>();
        try (java.util.stream.Stream<java.nio.file.Path> s = Files.walk(rootfs.toPath())) {
            s.forEach(p -> all.add(rootfs.toPath().relativize(p).toString().replace('\\', '/')));
        }
        return all;
    }

    @Test
    public void everythingGoesWhereItBelongs() throws Exception {
        assertFalse(guest.inPlace());
        assertTrue(guest.putInPlace());
        assertTrue(guest.inPlace());
        assertEquals("the program", read(PROGRAM));
        assertTrue(in(PROGRAM).canExecute());
        assertTrue(in("usr/local/bin/oadx-messages").canExecute());
        assertEquals(CarriedFiles.ENTRY, read(ICON));
        assertTrue(in("usr/local/lib/oadx-phone/oadx-messages.png").isFile());
        assertTrue("a place for the phone's fonts", in("usr/local/lib/oadx-phone/fonts").isDirectory());
        for (String f : all()) assertFalse(f, f.endsWith(".new"));
    }

    @Test
    public void inASmallLinux_whatShowsItComesToo_andNothingThatIsForADesktop() throws Exception {
        write("etc/xdg/xfce4/panel/default.xml", LinkDockTest.DEFAULT);
        guest.putInPlace();
        assertFalse("a desktop shows it by itself", in(STAGE).exists());
        guest.takeAway(false);

        linux.chosenSmall();
        linux.ready();
        assertTrue(guest.putInPlace());
        assertTrue(guest.inPlace());
        assertEquals("what shows it in a small Linux", read(STAGE));
        assertTrue(in(STAGE).canExecute());
        assertTrue(in(PROGRAM).canExecute());
        assertFalse("there is no desktop for an icon", in(ICON).exists());
        guest.dock();
        assertFalse(in("root/.config/xfce4/xfconf/xfce-perchannel-xml/xfce4-panel.xml").exists());

        assertTrue(files.file(LinkFiles.PLACED).setLastModified(1_000_000_000_000L));
        assertTrue(guest.putInPlace());
        assertEquals("nothing new, so nothing is written", 1_000_000_000_000L, files.file(LinkFiles.PLACED).lastModified());

        assertTrue(in(STAGE).delete());
        assertFalse("without it there is nothing to see", guest.inPlace());
        assertTrue(guest.putInPlace());
        assertTrue(guest.inPlace());
        guest.takeAway(false);
        assertFalse(in(STAGE).exists());
        assertFalse(in("usr/local/lib/oadx-phone").exists());
    }

    @Test
    public void aSmallLinuxThatGetsItsDesktop_getsIconAndDockThen_andLosesWhatShowedItBefore() throws Exception {
        linux.chosenSmall();
        linux.ready();
        guest.putInPlace();
        guest.dock();
        linux.addDesktop();
        guest.putInPlace();
        assertTrue("until the desktop is there, it is what it was", in(STAGE).isFile());
        assertFalse(in(ICON).exists());

        linux.ready();
        write("etc/xdg/xfce4/panel/default.xml", LinkDockTest.DEFAULT);
        assertTrue(guest.putInPlace());
        guest.dock();
        assertFalse(in(STAGE).exists());
        assertTrue(in(ICON).isFile());
        assertTrue(read("root/.config/xfce4/xfconf/xfce-perchannel-xml/xfce4-panel.xml").contains("oadx-messages.desktop"));
    }

    @Test
    public void theProgramKnowsWhichKindOfScreenItIsStartedOn() throws Exception {
        String full = started(true);
        assertTrue(full, full.endsWith("\nexec /usr/local/bin/oadx-messages --background\n"));
        assertTrue(full, full.contains("export XDG_CURRENT_DESKTOP=XFCE\n"));
        assertFalse(full, full.contains("OADX_STAGE"));
        assertTrue(started(false).endsWith("\nexec /usr/local/bin/oadx-messages\n"));

        linux.chosenSmall();
        linux.ready();
        String small = started(true);
        assertTrue("its window is all there is to see: " + small, small.endsWith("\nexec /usr/local/bin/oadx-messages\n"));
        assertTrue(small, small.contains("export OADX_STAGE=1 NO_AT_BRIDGE=1\n"));
        assertFalse(small, small.contains("XFCE"));
        assertTrue("the theme and the letters come from there",
                small.contains("export XDG_CONFIG_DIRS='/usr/local/etc/xdg:/etc/xdg'\n"));
    }

    /** What a start from outside of the session hands to linux-app.sh. There is no such shell here, so it goes no further. */
    private String started(boolean quietly) throws IOException {
        try {
            guest.start(quietly);
        } catch (IOException noShell) {
            // as said
        }
        File[] all = PhoneLinkHost.requests(ctx).listFiles((d, name) -> name.endsWith(".run"));
        assertEquals(1, all.length);
        String words = new String(Files.readAllBytes(all[0].toPath()), StandardCharsets.UTF_8);
        assertTrue(all[0].delete());
        return words;
    }

    @Test
    public void onlyWhatIsNew_isWritten() throws Exception {
        guest.putInPlace();
        assertTrue(in(PROGRAM).setLastModified(1_000_000_000_000L));
        long list = files.file(LinkFiles.PLACED).lastModified();
        app.files.put(CarriedFiles.TREE + "usr/local/lib/oadx-phone/version", "1.1\n");
        app.files.remove(CarriedFiles.TREE + "usr/local/etc/xdg/autostart/oadx-phone.desktop");
        app.files.put(CarriedFiles.TREE + "usr/local/etc/xdg/autostart/oadx-messages.desktop", "[Desktop Entry]\n");
        assertTrue(guest.putInPlace());
        assertEquals("left as it was", 1_000_000_000_000L, in(PROGRAM).lastModified());
        assertEquals("1.1\n", read("usr/local/lib/oadx-phone/version"));
        assertFalse("what the app no longer brings", in("usr/local/etc/xdg/autostart/oadx-phone.desktop").exists());
        assertTrue(in("usr/local/etc/xdg/autostart/oadx-messages.desktop").isFile());
        assertTrue(list > 0);
    }

    @Test
    public void anIconThrownAway_staysAway_andOneThatIsThere_isKeptUpToDate() throws Exception {
        guest.putInPlace();
        app.files.put(CarriedFiles.TREE + "usr/local/share/applications/oadx-messages.desktop", "[Desktop Entry]\nName=New\n");
        guest.putInPlace();
        assertEquals("[Desktop Entry]\nName=New\n", read(ICON));
        assertTrue(in(ICON).delete());
        guest.putInPlace();
        assertFalse(in(ICON).exists());
        // Off and on again is asking for it anew.
        guest.takeAway(false);
        guest.putInPlace();
        assertTrue(in(ICON).isFile());
    }

    @Test
    public void off_leavesLinuxAsItWas() throws Exception {
        write("usr/local/bin/mine", "a script of the person's");
        write("usr/local/share/applications/mine.desktop", "[Desktop Entry]\n");
        write("root/Desktop/letter.txt", "Dear");
        TreeSet<String> before = all();
        guest.putInPlace();
        guest.socket("a.name");
        assertEquals("a.name\n", read("usr/local/lib/oadx-phone/link"));
        write("root/.local/share/oadx-phone/store", "the person's texts");
        guest.takeAway(false);
        TreeSet<String> left = all();
        assertTrue(in("root/.local/share/oadx-phone/store").isFile());
        left.removeIf(f -> f.startsWith("root/.local"));
        // usr/local's own folders may stay, empty.
        left.removeIf(f -> f.matches("usr/local/(lib|etc)"));
        assertEquals(before, left);
        assertFalse(guest.inPlace());
    }

    @Test
    public void switchedOff_theCopiesOfTheTextsGo_andWhatIsNowhereElseStays() throws Exception {
        String own = "root/.local/share/oadx-phone/";
        guest.noMoreTexts();
        assertFalse("nothing was there, so nothing is made", in("root/.local").exists());
        // With what a program leaves behind that is ended while it writes.
        for (String f : new String[]{"messages.db", "parts/12.jpg", "parts/deep/er.png", "outbox-7", "outbox-8.jpg", "drafts.json", "settings.json",
                "outbox-7.new-1234", "drafts.json.new-1234", "outbox-7.damaged"}) {
            write(own + f, "something");
        }
        guest.forgetTexts();
        assertTrue("nobody has switched them off", in(own + "messages.db").isFile());
        guest.noMoreTexts();
        files.write(LinkFiles.ON, "{}");
        guest.forgetTexts();
        assertTrue("they are on again", in(own + "messages.db").isFile());
        files.remove(LinkFiles.ON);
        guest.forgetTexts();
        TreeSet<String> left = all();
        left.removeIf(f -> !f.startsWith(own));
        assertEquals(new TreeSet<>(Arrays.asList(own + "off", own + "outbox-7", own + "outbox-8.jpg", own + "drafts.json", own + "settings.json")), left);
    }

    @Test
    public void whatWasKept_doesNotTakeThePlaceOfWhatIsNewer() throws Exception {
        String own = "root/.local/share/oadx-phone/";
        write(own + "outbox-texts.jsonl", "old");
        write(own + "drafts.json", "old");
        guest.keepTexts();
        assertFalse(in(own + "drafts.json").exists());
        write(own + "outbox-texts.jsonl", "new");
        assertTrue(guest.putInPlace());
        assertEquals("new", read(own + "outbox-texts.jsonl"));
        assertEquals("old", read(own + "drafts.json"));
        // Not lost either: it goes back when there is room for it, and the mark of "off" with it.
        assertTrue(in(own + "outbox-texts.jsonl").delete());
        assertTrue(in(own + "off").delete());
        assertTrue(guest.putInPlace());
        assertEquals("old", read(own + "outbox-texts.jsonl"));
        assertTrue(in(own + "off").isFile());
        assertFalse(LinkGuest.kept(ctx).exists());
        assertTrue(in(own + "off").delete());
        assertTrue(guest.putInPlace());
        assertFalse("once, and not at every start", in(own + "off").exists());
    }

    @Test
    public void whichProgramOpensWhichLink_isAPersonsOwnFile_onceAPersonHasWrittenIt() throws Exception {
        String links = "usr/local/etc/xdg/mimeapps.list";
        write(links, "theirs");
        app.files.put(CarriedFiles.TREE + links, "ours");
        assertTrue(guest.putInPlace());
        assertTrue(guest.inPlace());
        assertEquals("theirs", read(links));
        guest.takeAway(false);
        assertEquals("theirs", read(links));

        assertTrue(in(links).delete());
        guest.putInPlace();
        assertEquals("ours", read(links));
        app.files.put(CarriedFiles.TREE + links, "ours, and newer");
        guest.putInPlace();
        assertEquals("ours, and newer", read(links));
        write(links, "changed by hand");
        guest.putInPlace();
        guest.takeAway(false);
        assertEquals("changed by hand", read(links));

        assertTrue(in(links).delete());
        guest.putInPlace();
        guest.takeAway(false);
        assertFalse(in(links).exists());
    }

    @Test
    public void inALinuxThatWasSetUpAnew_theIconAndTheDockComeAgain() throws Exception {
        write("etc/xdg/xfce4/panel/default.xml", LinkDockTest.DEFAULT);
        String panel = "root/.config/xfce4/xfconf/xfce-perchannel-xml/xfce4-panel.xml";
        guest.putInPlace();
        guest.dock();
        // "Reinstall Linux": all of it is gone but our list, which lies outside of it.
        for (String gone : new String[]{ICON, PROGRAM, panel}) assertTrue(gone, in(gone).delete());
        for (File f : in("usr/local/lib/oadx-phone").listFiles()) assertTrue(f.delete());
        assertTrue(in("usr/local/lib/oadx-phone").delete());
        assertTrue(guest.putInPlace());
        guest.dock();
        assertTrue(in(ICON).isFile());
        assertTrue(read(panel).contains("oadx-messages.desktop"));
    }

    @Test
    public void aCopyingThatWasCutOff_isFoundByOff_andFinishedByTheNext() throws Exception {
        guest.putInPlace();
        String list = files.read(LinkFiles.PLACED).replace("\"whole\":true", "\"whole\":false");
        files.write(LinkFiles.PLACED, list);
        assertTrue(in(PROGRAM).delete());
        assertFalse(guest.inPlace());
        assertTrue(guest.putInPlace());
        assertTrue(guest.inPlace());
        files.write(LinkFiles.PLACED, list);
        guest.takeAway(false);
        assertFalse(in(PROGRAM).exists());
        assertFalse(in("usr/local/bin/oadx-messages").exists());
    }

    @Test
    public void theDock_getsItOnce_beforeADesktopStarts_andLosesItWithOff() throws Exception {
        write("etc/xdg/xfce4/panel/default.xml", LinkDockTest.DEFAULT);
        String panel = "root/.config/xfce4/xfconf/xfce-perchannel-xml/xfce4-panel.xml";
        guest.dock();
        assertFalse("nothing before our program is in Linux", in(panel).exists());
        guest.putInPlace();
        guest.dock();
        assertTrue(read(panel).contains("oadx-messages.desktop"));
        // The person takes it off the dock: it stays off.
        write(panel, LinkDockTest.DEFAULT);
        guest.dock();
        assertFalse(read(panel).contains("oadx-messages.desktop"));

        guest.takeAway(false);
        guest.putInPlace();
        guest.dock();
        assertTrue(read(panel).contains("oadx-messages.desktop"));
        // A desktop runs: its panel would write its own idea over ours, so it waits for the next start.
        guest.takeAway(true);
        assertTrue(read(panel).contains("oadx-messages.desktop"));
        assertTrue(files.has(LinkFiles.UNDOCK));
        guest.dock();
        assertFalse(read(panel).contains("oadx-messages.desktop"));
        assertFalse(files.has(LinkFiles.UNDOCK));
    }
}
