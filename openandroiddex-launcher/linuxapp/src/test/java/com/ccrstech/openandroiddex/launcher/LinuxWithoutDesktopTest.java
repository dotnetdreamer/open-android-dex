package com.ccrstech.openandroiddex.launcher;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.app.Activity;
import android.app.AlertDialog;
import android.app.Dialog;
import android.content.Context;
import android.content.Intent;
import android.graphics.Insets;
import android.provider.Settings;
import android.view.View;
import android.view.WindowInsets;
import android.widget.CheckBox;
import android.widget.EditText;
import android.widget.TextView;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;
import org.robolectric.annotation.LooperMode;
import org.robolectric.shadows.ShadowDialog;
import org.robolectric.shadows.ShadowPopupMenu;
import org.robolectric.shadows.ShadowToast;
import org.robolectric.util.ReflectionHelpers;

import java.io.File;
import java.io.RandomAccessFile;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.nio.channels.FileLock;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.List;
import java.util.Map;

/**
 * Linux without a desktop on LinuxOnDroid's screens (doc/linux-without-a-desktop.md):
 * what the chooser begins with and hands to setup, the home screen of such a
 * Linux, the card of the program it keeps running, its sheets, and a desktop
 * added later. Pictures of each when asked for
 * ({@code ./gradlew :linuxapp:testDebugUnitTest -PbrowserShots=<folder>}).
 *
 * <p>Off a phone: the guest is the files setup leaves behind, and what runs in
 * it is what the {@code :linux} process would have written, with its lock held
 * by the test.
 */
@RunWith(RobolectricTestRunner.class)
@LooperMode(LooperMode.Mode.PAUSED)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = 34, qualifiers = "w412dp-h892dp-xxhdpi",
        shadows = {BrowserDisplayShadow.class, BrowserAddressShadow.class, CoresShadow.class},
        instrumentedPackages = {"com.ccrstech.openandroiddex.launcher"})
public class LinuxWithoutDesktopTest {

    private Context app;
    private File root;
    private RandomAccessFile lockFile;
    private FileLock lock;
    private RandomAccessFile desktopFile;

    @Before
    public void phone() throws Exception {
        BrowserTestKit.phone();
        app = RuntimeEnvironment.getApplication();
        root = Linux.root(app);
        BrowserAddressShadow.wifi("192.168.2.25");
        Settings.Global.putString(app.getContentResolver(), ChildProcessLimit.FLAG, "false");
        shadowOf(app.getSystemService(android.os.PowerManager.class))
                .setIgnoringBatteryOptimizations(app.getPackageName(), true);
        app.getSharedPreferences("linux-boot", Context.MODE_PRIVATE).edit().clear().commit();
        ShadowToast.reset();
        BrowserTestKit.drainServices();
    }

    @After
    public void quiet() throws Exception {
        if (lock != null) lock.release();
        if (lockFile != null) lockFile.close();
        if (desktopFile != null) desktopFile.close();
    }

    // ── what a phone would have ──

    private static void put(File f, String text) throws Exception {
        File dir = f.getParentFile();
        if (dir != null) dir.mkdirs();
        Files.write(f.toPath(), text.getBytes(StandardCharsets.UTF_8));
    }

    private void state(String phase) throws Exception {
        put(new File(root, "state.env"), "VERSION=" + Linux.PAYLOAD_VERSION + "\nFEATURES="
                + Linux.FEATURE_LEVEL + "\nPHASE=" + phase + "\nPCT=100\nMSG=" + phase + "\n");
    }

    /** As linux-setup.sh leaves an install without a desktop behind. */
    private void bare(LinuxDistro distro, String apps) throws Exception {
        assertTrue(Linux.select(app, distro, true, apps.isEmpty() ? List.of() : List.of(apps.split(" "))));
        put(new File(root, "rootfs/etc/passwd"), "root:x:0:0:root:/root:/bin/sh\n");
        put(new File(root, "rootfs/bin/sh"), "");
        put(new File(root, "rootfs/root/.profile"), "");
        if (apps.contains("git")) put(new File(root, "rootfs/usr/bin/git"), "");
        if (apps.contains("nodejs")) put(new File(root, "rootfs/usr/bin/node"), "");
        put(new File(root, "apps.done"), (apps.isEmpty() ? "none" : apps) + "\n");
        put(new File(root, ".stamp-base"), "");
        put(new File(root, ".no-desktop"), "");
        put(new File(root, ".stamp-rootfs"), "");
        put(new File(root, ".stamp-version"), Linux.PAYLOAD_VERSION + "\n");
        state("ready");
        assertFalse("a finished install has nothing to do", Linux.needsProvision(app));
    }

    /** What the {@code :linux} process writes and holds while something of the guest runs. */
    private void running(LinuxHeadless.Now now) throws Exception {
        put(new File(app.getFilesDir(), "linux-live"), now.pack());
        lockFile = new RandomAccessFile(new File(app.getFilesDir(), "linux-live.lock"), "rw");
        lock = lockFile.getChannel().lock();
    }

    /** The same for a desktop: what the {@code :linux} process leaves and holds while one is up. */
    private void desktopRuns() throws Exception {
        put(new File(root, "rt.pid"), "4321\n");
        desktopFile = new RandomAccessFile(Linux.rtLock(app), "rw");
        desktopFile.getChannel().lock();
    }

    private static long pageNow() {
        return org.robolectric.shadows.ShadowSystem.currentTimeMillis();
    }

    // ── what is on the screen ──

    private ActivityController<LinuxHomeActivity> home() throws Exception {
        ActivityController<LinuxHomeActivity> c = Robolectric.buildActivity(LinuxHomeActivity.class).setup();
        BrowserTestKit.settle(1500);
        return c;
    }

    private ActivityController<LinuxActivity> chooser() throws Exception {
        ActivityController<LinuxActivity> c = Robolectric.buildActivity(LinuxActivity.class,
                new Intent(app, LinuxActivity.class)).setup();
        BrowserTestKit.settle(2500);
        return c;
    }

    private static View decor(Activity a) {
        return a.getWindow().getDecorView();
    }

    private String joined(View root) {
        return String.join(" | ", BrowserTestKit.texts(root)).replace("\n", " / ");
    }

    /** What a tap on these words presses. */
    private static View button(View root, String words) {
        for (View v : BrowserTestKit.all(root)) {
            if (!(v instanceof TextView) || !v.isShown() || !words.contentEquals(((TextView) v).getText())) continue;
            if (v.hasOnClickListeners()) return v;
            for (android.view.ViewParent p = v.getParent(); p instanceof View; p = p.getParent()) {
                if (((View) p).hasOnClickListeners()) return (View) p;
            }
        }
        throw new AssertionError("nothing to press says " + words + " in " + BrowserTestKit.texts(root));
    }

    private static boolean ticked(View row) {
        for (View v : BrowserTestKit.all(row)) if (v instanceof CheckBox) return ((CheckBox) v).isChecked();
        throw new AssertionError("no box in the row");
    }

    private String s(int res, Object... args) {
        return app.getString(res, args);
    }

    private void shot(Activity a, String name) throws Exception {
        BrowserTestKit.save(BrowserTestKit.window(a), name);
    }

    private void shot(Activity a, Dialog d, String name) throws Exception {
        BrowserTestKit.save(BrowserTestKit.overlay(BrowserTestKit.window(a),
                BrowserTestKit.window(d.getWindow())), name);
    }

    /** What is pressed there, as the whole page shows it: a screen's height at a time. */
    private void page(Activity a, String name) throws Exception {
        for (View v : BrowserTestKit.all(decor(a))) {
            if (v instanceof android.widget.ScrollView && v.canScrollVertically(1)) {
                shot(a, name + "-1");
                int step = v.getHeight() * 3 / 4;
                for (int i = 2; v.canScrollVertically(1) && i < 5; i++) {
                    v.scrollBy(0, step);
                    BrowserTestKit.settle(200);
                    shot(a, name + "-" + i);
                }
                return;
            }
        }
        shot(a, name + "-1");
    }

    // ── the chooser ──

    @Test
    public void theChooserBeginsWithoutADesktopAndWithAlpine() throws Exception {
        ActivityController<LinuxActivity> c = chooser();
        View r = decor(c.get());
        System.out.println("chooser: " + joined(r));
        View bare = button(r, s(R.string.ln_bare));
        assertTrue("ticked to begin with", ticked(bare));
        List<String> texts = BrowserTestKit.texts(r);
        assertTrue("ahead of everything there is to choose",
                texts.indexOf(s(R.string.ln_bare)) < texts.indexOf(LinuxDistro.ALPINE.label + "  ▾"));
        assertTrue("Alpine is picked", texts.contains(LinuxDistro.ALPINE.label + "  ▾"));
        assertTrue(texts.contains(s(R.string.ln_bare_body)));
        assertTrue("Git needs no window", texts.contains(s(R.string.ln_apps_git)));
        assertTrue("nor does Node.js", texts.contains(s(R.string.ln_apps_node)));
        for (int windowed : new int[]{R.string.ln_apps_firefox, R.string.ln_apps_chromium,
                R.string.ln_apps_code, R.string.ln_apps_gimp, R.string.ln_apps_intellij}) {
            assertFalse(s(windowed) + " has nowhere to open", texts.contains(s(windowed)));
        }
        assertFalse("nothing is fetched that nobody asked for", ticked(button(r, s(R.string.ln_apps_git))));
        assertFalse(ticked(button(r, s(R.string.ln_apps_node))));
        quietScrolling(r);
        shot(c.get(), "chooser-bare");

        button(r, s(R.string.ln_apps_node)).performClick();
        button(r, s(R.string.ln_apps_go)).performClick();
        BrowserTestKit.settle(300);
        assertEquals("nodejs\nalpine\nnodesktop", Linux.selection(app));
        assertTrue(Linux.headless(app));
        Map<String, String> env = Linux.scriptEnv(app);
        assertEquals("alpine", env.get("LINUX_DISTRO"));
        assertEquals("nodejs", env.get("LINUX_APPS"));
        assertEquals("0", env.get("LINUX_DESKTOP"));
        assertEquals("the third kind is the launcher's alone", "full", env.get("LINUX_SESSION"));
        assertNull("a phone whose cores are all alike", env.get("LINUX_FAST_CORES"));
        CoresShadow.fast = 0xc0;
        assertEquals("c0", Linux.scriptEnv(app).get("LINUX_FAST_CORES"));
        assertTrue("the install was asked for", BrowserTestKit.actions(BrowserTestKit.drainServices())
                .contains("PROVISION"));
        c.pause().stop().destroy();
    }

    /** Everything as it was before there was a choice: Ubuntu, its four apps, one line on disk. */
    @Test
    public void untickedTheChooserIsWhatItHasAlwaysBeen() throws Exception {
        ActivityController<LinuxActivity> c = chooser();
        View r = decor(c.get());
        button(r, s(R.string.ln_bare)).performClick();
        BrowserTestKit.settle(300);
        assertFalse(ticked(button(r, s(R.string.ln_bare))));
        List<String> texts = BrowserTestKit.texts(r);
        assertTrue(texts.contains(LinuxDistro.UBUNTU.label + "  ▾"));
        assertTrue(texts.contains(s(R.string.ln_apps_body)));
        for (int id : new int[]{R.string.ln_apps_firefox, R.string.ln_apps_chromium, R.string.ln_apps_code,
                R.string.ln_apps_git}) {
            assertTrue(s(id), ticked(button(r, s(id))));
        }
        for (int id : new int[]{R.string.ln_apps_node, R.string.ln_apps_gimp, R.string.ln_apps_intellij}) {
            assertFalse(s(id), ticked(button(r, s(id))));
        }
        assertTrue(joined(r), joined(r).replace('\u00a0', ' ').contains("3.7 GB"));
        shot(c.get(), "chooser-desktop");
        button(r, s(R.string.ln_apps_go)).performClick();
        BrowserTestKit.settle(300);
        assertEquals("firefox chromium code git", Linux.selection(app));
        assertFalse(Linux.headless(app));
        assertEquals("1", Linux.scriptEnv(app).get("LINUX_DESKTOP"));
        assertEquals("full", Linux.scriptEnv(app).get("LINUX_SESSION"));
        assertEquals("ubuntu", Linux.scriptEnv(app).get("LINUX_DISTRO"));
        c.pause().stop().destroy();
    }

    /** What follows the box is twice as long with it unticked, and the page is centred on the screen. */
    @Test
    public void theBoxStaysUnderTheFinger() throws Exception {
        ActivityController<LinuxActivity> c = chooser();
        View r = decor(c.get());
        int at = top(button(r, s(R.string.ln_bare)));
        assertTrue("centred to begin with", at > 200);
        for (int i = 0; i < 3; i++) {
            button(r, s(R.string.ln_bare)).performClick();
            BrowserTestKit.settle(300);
            assertEquals("after tap " + (i + 1), at, top(button(r, s(R.string.ln_bare))));
        }
        // Turned and turned back, the page is centred again: longer now, so its top is higher up.
        int w = r.getWidth();
        int h = r.getHeight();
        r.measure(View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY));
        r.layout(0, 0, h, w);
        BrowserTestKit.settle(300);
        assertEquals("the window has its own size again", w, r.getWidth());
        int centred = top(button(r, s(R.string.ln_bare)));
        assertTrue(centred + " is not above " + at, centred < at);
        c.pause().stop().destroy();
    }

    private static int top(View v) {
        int[] at = new int[2];
        v.getLocationInWindow(at);
        return at[1];
    }

    /** All of it, and not under anything's edge. */
    private static boolean inSight(View v) {
        android.graphics.Rect seen = new android.graphics.Rect();
        return v.getGlobalVisibleRect(seen) && seen.height() == v.getHeight() && seen.width() == v.getWidth();
    }

    /** With a desktop the list is longer than a small phone's screen: Install is not at the end of it. */
    @Test
    @Config(qualifiers = "w360dp-h720dp-xhdpi")
    public void installIsInSightHoweverLongTheList() throws Exception {
        ActivityController<LinuxActivity> c = chooser();
        View r = decor(c.get());
        View go = button(r, s(R.string.ln_apps_go));
        assertTrue(inSight(go));
        int at = top(go);
        shot(c.get(), "chooser-small");
        button(r, s(R.string.ln_bare)).performClick();
        BrowserTestKit.settle(300);
        shot(c.get(), "chooser-small-desktop");
        assertFalse("the list fits, which proves nothing", inSight(button(r, s(R.string.ln_apps_intellij))));
        assertTrue("Install went below the screen", inSight(go));
        assertEquals("and stays in its place", at, top(go));
        // Nobody has to scroll to reach Install, so the rest of the list has to be seen to be there.
        View list = button(r, s(R.string.ln_bare));
        while (!(list instanceof android.widget.ScrollView)) list = (View) list.getParent();
        assertTrue(list.canScrollVertically(1));
        assertFalse("its bar hides", list.isScrollbarFadingEnabled());
        c.pause().stop().destroy();
    }

    /** The same on a phone held sideways, where not even the short list fits. */
    @Test
    @Config(qualifiers = "w720dp-h336dp-land-xhdpi")
    public void installIsInSightOnItsSide() throws Exception {
        ActivityController<LinuxActivity> c = chooser();
        View r = decor(c.get());
        shot(c.get(), "chooser-landscape");
        assertTrue(inSight(button(r, s(R.string.ln_apps_go))));
        assertTrue("the box is what the screen begins with", top(button(r, s(R.string.ln_bare))) < r.getHeight() * 2 / 3);
        c.pause().stop().destroy();
    }

    /** A distribution picked by hand is kept, whichever way the box goes after it. */
    @Test
    public void aPickedDistributionOutlivesTheBox() throws Exception {
        ActivityController<LinuxActivity> c = chooser();
        View r = decor(c.get());
        button(r, LinuxDistro.ALPINE.label + "  ▾").performClick();
        AlertDialog list = (AlertDialog) ShadowDialog.getLatestDialog();
        BrowserTestKit.settle(300);
        shot(c.get(), list, "chooser-distros");
        android.widget.ListAdapter all = list.getListView().getAdapter();
        LinuxDistro[] options = LinuxDistro.options(true);
        assertEquals(options.length, all.getCount());
        assertEquals(LinuxDistro.ALPINE, options[0]);
        for (int i = 0; i < options.length; i++) {
            String size = all.getItem(i).toString().replaceFirst("^" + java.util.regex.Pattern.quote(options[i].label)
                    + "\n", "").replace('\u00a0', ' ');
            assertTrue(all.getItem(i) + ": its size under its name", size.matches("\\d+ MB"));
            if (i > 0) assertTrue("smallest first", Linux.bareMb(options[i - 1]) <= Linux.bareMb(options[i]));
        }
        int debian = java.util.Arrays.asList(options).indexOf(LinuxDistro.TRIXIE);
        shadowOf(list.getListView()).performItemClick(debian);
        BrowserTestKit.settle(300);
        assertTrue(BrowserTestKit.texts(r).contains(LinuxDistro.TRIXIE.label + "  ▾"));
        button(r, s(R.string.ln_bare)).performClick();
        assertTrue("still Debian with a desktop",
                BrowserTestKit.texts(r).contains(LinuxDistro.TRIXIE.label + "  ▾"));
        button(r, s(R.string.ln_bare)).performClick();
        assertTrue(BrowserTestKit.texts(r).contains(LinuxDistro.TRIXIE.label + "  ▾"));
        button(r, s(R.string.ln_apps_go)).performClick();
        assertEquals("none\ntrixie\nnodesktop", Linux.selection(app));
        c.pause().stop().destroy();
    }

    /** The room it asks for is what an install takes at its largest, and never less than the script needs. */
    @Test
    public void theRoomASmallLinuxNeeds() {
        long mb = 1_000_000L;
        for (LinuxDistro d : LinuxDistro.options(true)) {
            assertTrue(d.id, Linux.barePeakMb(d) > Linux.bareMb(d));
            assertTrue(d + " is smaller than with a desktop", Linux.barePeakMb(d) < Linux.baseMb(d) / 2);
            long alone = Linux.spaceNeeded(d, true, List.of(), true);
            assertEquals((Linux.BARE_HEADROOM_MB + Linux.barePeakMb(d)) * mb, alone);
            long both = Linux.spaceNeeded(d, true, List.of("git", "nodejs"), true);
            assertTrue(d.id, both >= (Linux.BARE_HEADROOM_MB + Linux.bareMb(d)
                    + Linux.bareAppMb(d, "git") + Linux.bareAppMb(d, "nodejs")) * mb);
            // Add apps: the guest is there already.
            assertEquals((Linux.BARE_HEADROOM_MB + Linux.bareAppMb(d, "git")) * mb,
                    Linux.spaceNeeded(d, true, List.of("git"), false));
        }
        assertEquals(65 * mb, Linux.spaceNeeded(LinuxDistro.ALPINE, true, List.of(), true));
        assertEquals("with a desktop as ever", Linux.spaceNeeded(LinuxDistro.ALPINE, List.of("git"), true),
                Linux.spaceNeeded(LinuxDistro.ALPINE, false, List.of("git"), true));
    }

    // ── what is stored, and what setup is asked for ──

    /** A guest from before the choice has a desktop, and nothing takes it away. */
    @Test
    public void aLinuxWithADesktopStaysOne() throws Exception {
        assertTrue(Linux.select(app, LinuxDistro.UBUNTU, List.of("git")));
        assertEquals("git", Linux.selection(app));
        put(new File(root, "rootfs/usr/bin/git"), "");
        put(new File(root, "apps.done"), "git\n");
        state("ready");
        assertFalse(Linux.headless(app));
        assertFalse(Linux.needsProvision(app));
        assertFalse("not without uninstalling", Linux.select(app, LinuxDistro.UBUNTU, true, List.of("git")));
        assertFalse(Linux.leaveDesktopOut(app));
        assertEquals("git", Linux.selection(app));
        assertFalse(LinuxHeadless.now(app).on);
        ActivityController<LinuxHomeActivity> c = home();
        List<String> texts = BrowserTestKit.texts(decor(c.get()));
        assertTrue(texts.contains(s(R.string.hm_ready_go)));
        assertTrue(texts.contains("XFCE"));
        assertFalse(texts.contains(s(R.string.pg_header)));
        assertFalse(texts.contains(s(R.string.hm_inside_desktop)));
        assertFalse(texts.contains(s(R.string.te_open)));
        c.pause().stop().destroy();
    }

    @Test
    public void addingAppsKeepsItWithoutADesktop() throws Exception {
        bare(LinuxDistro.ALPINE, "git");
        assertTrue(Linux.setApps(app, List.of("git", "nodejs", "firefox")));
        assertEquals("Firefox has nowhere to open", "git nodejs\nalpine\nnodesktop", Linux.selection(app));
        assertTrue(Linux.needsProvision(app));
        assertEquals("0", Linux.scriptEnv(app).get("LINUX_DESKTOP"));
    }

    /** With a desktop Debian's list is what it was, and a 32-bit phone has no Node.js to offer. */
    @Test
    public void debianHasNodeJsWithoutADesktop() throws Exception {
        for (LinuxDistro d : new LinuxDistro[]{LinuxDistro.TRIXIE, LinuxDistro.BOOKWORM}) {
            assertTrue(d.offers("nodejs", true));
            assertFalse(d.offers("nodejs", false));
            assertFalse("no window to show it in", d.offers("firefox", true));
        }
        bare(LinuxDistro.TRIXIE, "git nodejs");
        assertEquals("git nodejs\ntrixie\nnodesktop", Linux.selection(app));
        assertFalse(Linux.appMissing(app, "nodejs"));
        assertTrue(new File(root, "rootfs/usr/bin/node").delete());
        assertTrue("an install that failed is noticed", Linux.appMissing(app, "nodejs"));
        org.robolectric.util.ReflectionHelpers.setStaticField(android.os.Build.class, "SUPPORTED_ABIS",
                new String[]{"armeabi-v7a"});
        assertFalse(LinuxDistro.TRIXIE.offers("nodejs", true));
        assertTrue(LinuxDistro.TRIXIE.offers("git", true));
    }

    @Test
    public void aDesktopCanBeAddedAndLeftOutAgain() throws Exception {
        bare(LinuxDistro.ALPINE, "nodejs");
        assertTrue(Linux.addDesktop(app));
        assertEquals("nodejs\nalpine", Linux.selection(app));
        assertFalse(Linux.headless(app));
        assertTrue("setup has a desktop to bring in", Linux.needsProvision(app));
        assertEquals("1", Linux.scriptEnv(app).get("LINUX_DESKTOP"));
        // It would not install: back to how it was, with nothing left to do.
        assertTrue(Linux.leaveDesktopOut(app));
        assertTrue(Linux.headless(app));
        assertFalse(Linux.needsProvision(app));
        // Once more, and this time setup finishes: it takes its marker away.
        assertTrue(Linux.addDesktop(app));
        assertTrue(new File(root, ".no-desktop").delete());
        assertFalse(Linux.needsProvision(app));
        assertFalse("there is a desktop now", Linux.leaveDesktopOut(app));
    }

    // ── the home screen ──

    @Test
    public void aPhoneWithoutLinuxIsOfferedBoth() throws Exception {
        ActivityController<LinuxHomeActivity> c = home();
        View r = decor(c.get());
        System.out.println("new: " + joined(r));
        List<String> texts = BrowserTestKit.texts(r);
        assertTrue(texts.contains(s(R.string.hm_new_sub)));
        assertTrue(texts.contains(s(R.string.hm_get_desktop)));
        assertTrue(texts.contains(s(R.string.hm_get_server)));
        page(c.get(), "home-new");
        c.pause().stop().destroy();
    }

    @Test
    public void readyWithoutADesktopOpensTheTerminal() throws Exception {
        bare(LinuxDistro.ALPINE, "nodejs");
        ActivityController<LinuxHomeActivity> c = home();
        View r = decor(c.get());
        System.out.println("ready: " + joined(r));
        List<String> texts = BrowserTestKit.texts(r);
        assertTrue(texts.contains(s(R.string.hm_ready_sub_bare, LinuxDistro.ALPINE.label)));
        assertTrue(texts.contains(s(R.string.pg_none)));
        assertTrue(texts.contains(s(R.string.hm_inside_desktop)));
        assertFalse("there is no XFCE in it", texts.contains("XFCE"));
        page(c.get(), "home-ready");
        BrowserTestKit.drainServices();
        shadowOf(RuntimeEnvironment.getApplication()).clearNextStartedActivities();
        button(r, s(R.string.te_open)).performClick();
        BrowserTestKit.settle(300);
        Intent next = shadowOf(RuntimeEnvironment.getApplication()).getNextStartedActivity();
        assertNotNull("something opens", next);
        assertEquals(LinuxTerminalActivity.class.getName(), next.getComponent().getClassName());
        c.pause().stop().destroy();
    }

    @Test
    public void theProgramIsWrittenSavedAndStarted() throws Exception {
        bare(LinuxDistro.ALPINE, "nodejs");
        ActivityController<LinuxHomeActivity> c = home();
        View r = decor(c.get());
        button(r, s(R.string.pg_set_up)).performClick();
        Dialog sheet = ShadowDialog.getLatestDialog();
        BrowserTestKit.settle(300);
        View in = sheet.getWindow().getDecorView();
        System.out.println("sheet: " + joined(in));
        EditText box = null;
        for (View v : BrowserTestKit.all(in)) if (v instanceof EditText) box = (EditText) v;
        assertNotNull(box);
        assertTrue("a server is there to be there", ticked(button(in, s(R.string.hm_set_boot))));
        assertTrue(ticked(button(in, s(R.string.pg_awake))));
        assertTrue("nothing written yet", BrowserTestKit.texts(in).contains(s(R.string.hm_apps_save)));
        shot(c.get(), sheet, "program-sheet-empty");
        box.setText("cd /root/site\nnode server.js\n");
        BrowserTestKit.settle(200);
        shot(c.get(), sheet, "program-sheet");
        BrowserTestKit.drainServices();
        button(in, s(R.string.pg_save)).performClick();
        BrowserTestKit.settle(1500);
        assertFalse(sheet.isShowing());
        File script = LinuxHeadless.program(app);
        assertEquals("#!/bin/sh\ncd /root/site\nnode server.js\n", Linux.readFile(script));
        assertTrue(LinuxBoot.enabled(app));
        assertTrue(LinuxHeadless.keepAwake(app));
        assertTrue(BrowserTestKit.actions(BrowserTestKit.drainServices()).contains("PROGRAM_RESTART"));
        List<String> texts = BrowserTestKit.texts(r);
        assertTrue("the card is called what runs", texts.contains("node server.js"));
        assertTrue(texts.contains(s(R.string.pg_off)));
        c.pause().stop().destroy();
    }

    /** Its buttons stay above the keyboard, and a tap beside it does not throw away what was typed. */
    @Test
    public void theSheetGivesWayToTheKeyboard() throws Exception {
        bare(LinuxDistro.ALPINE, "nodejs");
        ActivityController<LinuxHomeActivity> c = home();
        button(decor(c.get()), s(R.string.pg_set_up)).performClick();
        Dialog sheet = ShadowDialog.getLatestDialog();
        BrowserTestKit.settle(300);
        View in = sheet.getWindow().getDecorView();
        View save = button(in, s(R.string.hm_apps_save));
        assertEquals("the window is the screen's", decor(c.get()).getHeight(), in.getHeight());
        int before = top(save);
        for (int keyboard : new int[]{1100, 1700}) {
            in.dispatchApplyWindowInsets(new WindowInsets.Builder()
                    .setInsets(WindowInsets.Type.systemBars(), Insets.of(0, 72, 0, 144))
                    .setInsets(WindowInsets.Type.ime(), Insets.of(0, 0, 0, keyboard)).build());
            BrowserTestKit.settle(300);
            int end = top(save) + save.getHeight();
            assertTrue(end + " is behind a keyboard of " + keyboard, end <= in.getHeight() - keyboard);
            assertTrue("moved up for it", top(save) < before);
            assertTrue("and not off the screen: " + top(save), top(save) > 72);
        }
        shot(c.get(), sheet, "program-sheet-keyboard");
        View room = room(in);
        room.performClick();
        BrowserTestKit.settle(300);
        assertTrue("gone with what was typed", sheet.isShowing());
        sheet.dismiss();
        // The log has nothing to lose, and closes as every other sheet does.
        assertTrue(LinuxHeadless.saveProgram(app, "node server.js"));
        BrowserTestKit.settle(5000);
        button(decor(c.get()), s(R.string.pg_log)).performClick();
        sheet = ShadowDialog.getLatestDialog();
        BrowserTestKit.settle(300);
        in = sheet.getWindow().getDecorView();
        room(in).performClick();
        BrowserTestKit.settle(300);
        assertFalse(sheet.isShowing());
        c.pause().stop().destroy();
    }

    /** What fills a sheet's window, and the sheet in it. Neither is one for a real keyboard's keys to land on. */
    private static View room(View window) {
        View room = ((android.view.ViewGroup) window.findViewById(android.R.id.content)).getChildAt(0);
        assertFalse("all of it would light up", room.isFocusable());
        assertFalse("the sheet would light up", ((android.view.ViewGroup) room).getChildAt(0).isFocusable());
        quietScrolling(window);
        return room;
    }

    /** Where the focus begins in a window opened after a real keyboard was used: nothing to draw all of lighter. */
    private static void quietScrolling(View window) {
        int found = 0;
        for (View v : BrowserTestKit.all(window)) {
            if (!(v instanceof android.widget.ScrollView)) continue;
            assertFalse("all of what scrolls would light up", v.getDefaultFocusHighlightEnabled());
            found++;
        }
        assertTrue("something scrolls", found > 0);
    }

    @Test
    public void aRunningServerShowsWhereToReachIt() throws Exception {
        bare(LinuxDistro.ALPINE, "nodejs");
        assertTrue(LinuxHeadless.saveProgram(app, "cd /root/site\nnode server.js"));
        // The card asks the phone which of the numbers it reads is a port in
        // use: here this computer, at an address both of them have.
        InetAddress here = InetAddress.getByName("127.0.0.1");
        BrowserAddressShadow.wifi("127.0.0.2");
        try (ServerSocket open = new ServerSocket(0, 5, InetAddress.getByName("0.0.0.0"))) {
            int port = open.getLocalPort();
            put(LinuxHeadless.programLog(app), "--- 2026-12-22 17:00:00 ---\nlistening on 9\n"
                    + "--- 2026-12-22 17:20:00 ---\nserver ready on http://0.0.0.0:" + port + "\n");
            LinuxHeadless.Now now = new LinuxHeadless.Now();
            now.program = LinuxKeeper.RUNNING;
            now.at = pageNow() - 3_723_000;
            now.terminals = 1;
            running(now);
            ActivityController<LinuxHomeActivity> c = home();
            View r = decor(c.get());
            System.out.println("running: " + joined(r));
            List<String> texts = BrowserTestKit.texts(r);
            assertTrue(joined(r), texts.contains("127.0.0.2:" + port));
            assertTrue(joined(r), joined(r).contains(s(R.string.pg_running, "1:02:")));
            assertTrue(texts.contains(s(R.string.hm_running_title)));
            assertFalse(texts.contains(s(R.string.pg_only_here)));
            page(c.get(), "home-running");
            BrowserTestKit.drainServices();
            button(r, s(R.string.wb_stop)).performClick();
            assertEquals(List.of("PROGRAM_STOP"), BrowserTestKit.actions(BrowserTestKit.drainServices()));
            c.pause().stop().destroy();
        }
        // The same server for this phone alone.
        try (ServerSocket shut = new ServerSocket(0, 5, here)) {
            put(LinuxHeadless.programLog(app), "--- 2026-12-22 17:20:00 ---\nlistening on 127.0.0.1:"
                    + shut.getLocalPort() + "\n");
            ActivityController<LinuxHomeActivity> c = home();
            List<String> texts = BrowserTestKit.texts(decor(c.get()));
            assertTrue(texts.toString(), texts.contains("127.0.0.1:" + shut.getLocalPort()));
            assertTrue(texts.contains(s(R.string.pg_only_here)));
            c.pause().stop().destroy();
        }
    }

    private static final String RUN = "--- 2026-12-22 17:20:00 ---\n";

    /** What the home screen says with this program running, and this printed by it since it started. */
    private List<String> withProgram(String commands, String printed) throws Exception {
        assertTrue(LinuxHeadless.saveProgram(app, commands));
        String earlier = "--- 2026-12-21 09:00:00 ---\nan older run\n" + RUN;
        put(LinuxHeadless.programLog(app), earlier + printed);
        LinuxHeadless.Now now = new LinuxHeadless.Now();
        now.program = LinuxKeeper.RUNNING;
        now.at = pageNow() - 60_000;
        now.log = earlier.length();
        if (lock == null) running(now);
        else put(new File(app.getFilesDir(), "linux-live"), now.pack());
        ActivityController<LinuxHomeActivity> c = home();
        List<String> texts = BrowserTestKit.texts(decor(c.get()));
        c.pause().stop().destroy();
        return texts;
    }

    /** A server that logs every request named its port long before the last of them. */
    @Test
    public void aBusyServerKeepsItsAddress() throws Exception {
        bare(LinuxDistro.ALPINE, "nodejs");
        BrowserAddressShadow.wifi("127.0.0.2");
        try (ServerSocket open = new ServerSocket(0, 5, InetAddress.getByName("0.0.0.0"))) {
            StringBuilder printed = new StringBuilder("ready on " + open.getLocalPort() + "\n");
            while (printed.length() < 40_000) printed.append("GET /page 200 in 3 ms\n");
            List<String> texts = withProgram("node server.js", printed.toString());
            assertTrue(texts.toString(), texts.contains("127.0.0.2:" + open.getLocalPort()));
        }
    }

    /** The commands name the database first, which only this phone reaches. */
    @Test
    public void theWebServerIsShownAndNotItsDatabase() throws Exception {
        bare(LinuxDistro.ALPINE, "nodejs");
        BrowserAddressShadow.wifi("127.0.0.2");
        try (ServerSocket db = new ServerSocket(0, 5, InetAddress.getByName("127.0.0.1"));
             ServerSocket web = new ServerSocket(0, 5, InetAddress.getByName("0.0.0.0"))) {
            List<String> texts = withProgram("export DB=localhost:" + db.getLocalPort() + "\nnode server.js",
                    "ready on " + web.getLocalPort() + "\n");
            assertTrue(texts.toString(), texts.contains("127.0.0.2:" + web.getLocalPort()));
            assertFalse(texts.toString(), texts.contains("127.0.0.1:" + db.getLocalPort()));
            assertFalse(texts.contains(s(R.string.pg_only_here)));
        }
    }

    /** One that prints nothing at all has its port in the file it runs. */
    @Test
    public void aSilentServerIsFoundByItsFile() throws Exception {
        bare(LinuxDistro.ALPINE, "nodejs");
        BrowserAddressShadow.wifi("127.0.0.2");
        try (ServerSocket open = new ServerSocket(0, 5, InetAddress.getByName("0.0.0.0"))) {
            put(new File(root, "rootfs/root/site/server.js"),
                    "require('http').createServer(answer).listen(process.env.PORT || " + open.getLocalPort() + ")\n");
            List<String> texts = withProgram("cd site && exec node 'server.js'", "");
            assertTrue(texts.toString(), texts.contains("127.0.0.2:" + open.getLocalPort()));
        }
    }

    /** nginx prints nothing either, and is started by its name alone: its port is in its settings, on Debian behind a link. */
    @Test
    public void nginxIsFoundByItsSettings() throws Exception {
        bare(LinuxDistro.ALPINE, "");
        BrowserAddressShadow.wifi("127.0.0.2");
        File etc = new File(root, "rootfs/etc/nginx");
        put(new File(etc, "nginx.conf"), "events { worker_connections 1024; }\n");
        try (ServerSocket open = new ServerSocket(0, 5, InetAddress.getByName("0.0.0.0"))) {
            String at = "127.0.0.2:" + open.getLocalPort();
            String site = "server {\n\tlisten " + open.getLocalPort() + " default_server;\n}\n";
            assertFalse("not found by chance", withProgram("nginx -g 'daemon off;'", "").contains(at));
            File alpine = new File(etc, "http.d/default.conf");
            put(alpine, site);
            List<String> texts = withProgram("nginx -g 'daemon off;'", "");
            assertTrue(texts.toString(), texts.contains(at));
            assertTrue(alpine.delete());
            put(new File(etc, "sites-available/default"), site);
            File debian = new File(etc, "sites-enabled/default");
            assertTrue(debian.getParentFile().mkdirs());
            Files.createSymbolicLink(debian.toPath(), java.nio.file.Paths.get("/etc/nginx/sites-available/default"));
            texts = withProgram("/usr/sbin/nginx", "");
            assertTrue(texts.toString(), texts.contains(at));
        }
    }

    /** Android had ended Linux, and brought it back where a phone keeps what nobody looks at. */
    @Test
    public void aProgramOnFewCoresSaysSoAndIsStartedAgainFromHere() throws Exception {
        bare(LinuxDistro.ALPINE, "nodejs");
        assertTrue(LinuxHeadless.saveProgram(app, "node server.js"));
        LinuxHeadless.Now now = new LinuxHeadless.Now();
        now.program = LinuxKeeper.RUNNING;
        now.at = pageNow() - 60_000;
        now.pid = 4711;
        running(now);
        CoresShadow.born(now.pid, 3);
        ActivityController<LinuxHomeActivity> c = home();
        View r = decor(c.get());
        System.out.println("slow: " + joined(r));
        assertTrue(BrowserTestKit.texts(r).contains(s(R.string.pg_cores, 3, 8)));
        page(c.get(), "home-few-cores");
        BrowserTestKit.drainServices();
        button(r, s(R.string.pg_restart)).performClick();
        // The bind that brings Linux's process to the front (LinuxService.lift), then the start.
        assertEquals(List.of("(none)", "PROGRAM_RESTART"), BrowserTestKit.actions(BrowserTestKit.drainServices()));
        // Started again from here it has all of them, and there is nothing to say.
        CoresShadow.born(now.pid, 8);
        BrowserTestKit.settle(5000);
        assertFalse(BrowserTestKit.texts(r).contains(s(R.string.pg_cores, 3, 8)));
        assertFalse(joined(r), BrowserTestKit.texts(r).contains(s(R.string.pg_restart)));
        c.pause().stop().destroy();
        CoresShadow.reset();
    }

    @Test
    public void aServerThatIsTurnedAwayFromItsPortSaysWhy() throws Exception {
        bare(LinuxDistro.TRIXIE, "");
        assertTrue(LinuxHeadless.saveProgram(app, "nginx -g 'daemon off;'"));
        put(LinuxHeadless.programLog(app), "--- 2026-12-22 17:20:00 ---\n2026/12/22 17:20:00 [emerg] 41#41: "
                + "bind() to 0.0.0.0:80 failed (13: Permission denied)\n");
        LinuxHeadless.Now now = new LinuxHeadless.Now();
        now.program = LinuxKeeper.WAITING;
        now.exit = 1;
        now.restarts = 2;
        now.at = pageNow() + 60_000;
        running(now);
        shadowOf(app.getSystemService(android.os.PowerManager.class))
                .setIgnoringBatteryOptimizations(app.getPackageName(), false);
        ActivityController<LinuxHomeActivity> c = home();
        View r = decor(c.get());
        System.out.println("waiting: " + joined(r));
        List<String> texts = BrowserTestKit.texts(r);
        assertTrue(texts.contains(s(R.string.pg_refused)));
        assertTrue("asked for once there is something to lose", texts.contains(s(R.string.pg_battery)));
        page(c.get(), "home-waiting");

        button(r, s(R.string.pg_log)).performClick();
        Dialog sheet = ShadowDialog.getLatestDialog();
        BrowserTestKit.settle(300);
        assertTrue(joined(sheet.getWindow().getDecorView()).contains("Permission denied"));
        shot(c.get(), sheet, "program-log");
        sheet.dismiss();
        c.pause().stop().destroy();
    }

    /** "Linux did not start with the phone", tapped: once. Android opens a task from the recent apps with that tap's words. */
    @Test
    public void openedAgainFromTheRecentAppsItStartsNothing() throws Exception {
        bare(LinuxDistro.ALPINE, "git");
        assertTrue(LinuxHeadless.saveProgram(app, "node server.js"));
        for (int flags : new int[]{0, Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY}) {
            BrowserTestKit.drainServices();
            ActivityController<LinuxHomeActivity> c = Robolectric.buildActivity(LinuxHomeActivity.class,
                    new Intent(app, LinuxHomeActivity.class).putExtra(LinuxHomeActivity.EXTRA_PROGRAM, true)
                            .addFlags(flags)).setup();
            BrowserTestKit.settle(300);
            assertEquals(flags == 0, BrowserTestKit.actions(BrowserTestKit.drainServices()).contains("PROGRAM_START"));
            assertEquals("what was stopped since stays so", flags == 0, LinuxHeadless.wanted(app));
            LinuxHeadless.setWanted(app, false);
            c.pause().stop().destroy();
        }
    }

    @Test
    public void addADesktopFromTheHomeScreen() throws Exception {
        bare(LinuxDistro.ALPINE, "git");
        ActivityController<LinuxHomeActivity> c = home();
        View r = decor(c.get());
        button(r, s(R.string.hm_inside_desktop)).performClick();
        Dialog d = ShadowDialog.getLatestDialog();
        BrowserTestKit.settle(300);
        View in = d.getWindow().getDecorView();
        System.out.println("add a desktop: " + joined(in));
        assertTrue(joined(in).contains(s(R.string.hm_desktop_body)));
        shot(c.get(), d, "add-desktop");
        BrowserTestKit.drainServices();
        button(in, s(R.string.ln_apps_go)).performClick();
        BrowserTestKit.settle(1500);
        assertFalse(Linux.headless(app));
        assertTrue(BrowserTestKit.actions(BrowserTestKit.drainServices()).contains("PROVISION"));
        assertTrue("the page shows it on its way", BrowserTestKit.texts(r).contains(s(R.string.hm_installing_title)));
        c.pause().stop().destroy();
    }

    @Test
    public void addAppsOffersOnlyWhatNeedsNoWindow() throws Exception {
        bare(LinuxDistro.ALPINE, "git");
        ActivityController<LinuxHomeActivity> c = home();
        button(decor(c.get()), s(R.string.hm_inside_add)).performClick();
        Dialog d = ShadowDialog.getLatestDialog();
        BrowserTestKit.settle(300);
        List<String> texts = BrowserTestKit.texts(d.getWindow().getDecorView());
        System.out.println("add apps: " + texts);
        assertTrue(texts.contains(s(R.string.ln_bare_body_again)));
        assertTrue(texts.contains(s(R.string.ln_apps_node)));
        assertFalse(texts.contains(s(R.string.ln_apps_gimp)));
        quietScrolling(d.getWindow().getDecorView());
        shot(c.get(), d, "add-apps");
        d.dismiss();
        c.pause().stop().destroy();
    }

    // ── while something is added to it ──

    /** The window that a press on these words opens. */
    private String opens(View root, int words) throws Exception {
        shadowOf(RuntimeEnvironment.getApplication()).clearNextStartedActivities();
        button(root, s(words)).performClick();
        BrowserTestKit.settle(300);
        Intent next = shadowOf(RuntimeEnvironment.getApplication()).getNextStartedActivity();
        assertNotNull("something opens", next);
        return next.getComponent().getClassName();
    }

    /**
     * A server works on while setup brings something in beside it, and after
     * that did not work out. Its card stays for as long, and so does the way to
     * a terminal; what setup says is still a press away in its own window.
     */
    @Test
    public void whatRunsStaysInReachWhileSomethingIsAdded() throws Exception {
        bare(LinuxDistro.ALPINE, "git");
        assertTrue(LinuxHeadless.saveProgram(app, "node server.js"));
        LinuxHeadless.Now now = new LinuxHeadless.Now();
        now.program = LinuxKeeper.RUNNING;
        now.at = pageNow() - 60_000;
        running(now);
        for (boolean desktop : new boolean[]{false, true}) {
            assertTrue(desktop ? Linux.addDesktop(app) : Linux.setApps(app, List.of("git", "nodejs")));
            for (String phase : new String[]{"installing-desktop", "error"}) {
                state(phase);
                boolean failed = phase.equals("error");
                String what = (desktop ? "a desktop, " : "an app, ") + phase;
                assertTrue(what, LinuxTerminalActivity.possible(app));
                ActivityController<LinuxHomeActivity> c = home();
                View r = decor(c.get());
                System.out.println(what + ": " + joined(r));
                List<String> texts = BrowserTestKit.texts(r);
                assertTrue(what, texts.contains(s(failed ? R.string.hm_failed_title : R.string.hm_installing_title)));
                assertTrue(what, texts.contains("node server.js"));
                page(c.get(), "home-" + (desktop ? "desktop-" : "app-") + (failed ? "failed" : "added"));
                assertEquals(what, LinuxTerminalActivity.class.getName(), opens(r, R.string.te_open));
                assertEquals(what, LinuxActivity.class.getName(),
                        opens(r, failed ? R.string.hm_failed_more : R.string.hm_installing_go));
                BrowserTestKit.drainServices();
                button(r, s(R.string.wb_stop)).performClick();
                assertEquals(what, List.of("PROGRAM_STOP"), BrowserTestKit.actions(BrowserTestKit.drainServices()));
                c.pause().stop().destroy();
            }
        }
    }

    /**
     * With no network, adding a desktop stops at the package lists, before the
     * step that has its name. It can be left out from there as well: whoever has
     * a working Linux is not to be left with Retry alone.
     */
    @Test
    public void aDesktopThatDoesNotGetInCanBeLeftOutWhereverItStopped() throws Exception {
        String leaveOut = s(R.string.ln_step_skip, s(R.string.ln_step_skip_desktop_name));
        assertTrue(Linux.select(app, LinuxDistro.ALPINE, true, List.of()));
        for (String what : new String[]{"a first install", "an app", "a desktop", "a desktop, at its own step"}) {
            if (!what.equals("a first install")) bare(LinuxDistro.ALPINE, "git");
            if (what.equals("an app")) assertTrue(Linux.setApps(app, List.of("git", "nodejs")));
            if (what.startsWith("a desktop")) assertTrue(Linux.addDesktop(app));
            state("error");
            if (what.endsWith("step")) {
                File f = new File(root, "state.env");
                put(f, Linux.readFile(f) + "STEP=desktop\n");
            }
            ActivityController<LinuxActivity> c = chooser();
            View r = decor(c.get());
            List<String> texts = BrowserTestKit.texts(r);
            System.out.println(what + ": " + texts);
            assertTrue(what, texts.contains(s(R.string.ln_retry)));
            assertEquals(what, what.startsWith("a desktop"), texts.contains(leaveOut));
            if (what.equals("a desktop")) {
                shot(c.get(), "desktop-stopped");
                button(r, leaveOut).performClick();
                BrowserTestKit.settle(300);
                BrowserTestKit.drainServices();
                button(ShadowDialog.getLatestDialog().getWindow().getDecorView(),
                        s(R.string.ln_step_skip_go)).performClick();
                BrowserTestKit.settle(300);
                assertTrue("without one again", Linux.headless(app));
                assertTrue(BrowserTestKit.actions(BrowserTestKit.drainServices()).contains("RERUN"));
            }
            c.pause().stop().destroy();
        }
    }

    /** Before there is a Linux there is neither, and nothing says there will be. */
    @Test
    public void aFirstInstallHasNoTerminalAndNoProgramYet() throws Exception {
        assertTrue(Linux.select(app, LinuxDistro.ALPINE, true, List.of()));
        for (String phase : new String[]{"extracting", "error"}) {
            state(phase);
            assertFalse(phase, LinuxTerminalActivity.possible(app));
            ActivityController<LinuxHomeActivity> c = home();
            List<String> texts = BrowserTestKit.texts(decor(c.get()));
            assertFalse(phase, texts.contains(s(R.string.te_open)));
            assertFalse(phase, texts.contains(s(R.string.pg_header)));
            c.pause().stop().destroy();
        }
    }

    /** A desktop added later takes away neither the terminal nor the program, whatever else is brought in after it. */
    @Test
    public void aDesktopAddedLaterTakesNothingAway() throws Exception {
        bare(LinuxDistro.ALPINE, "git");
        assertTrue(LinuxHeadless.saveProgram(app, "node server.js"));
        assertTrue(Linux.addDesktop(app));
        assertTrue(new File(root, ".no-desktop").delete());
        put(new File(root, ".stamp-desktop"), "");
        String terminal = s(R.string.te_open);
        for (String phase : new String[]{"installing-desktop", "error", "ready", "running"}) {
            state(phase.equals("running") ? "ready" : phase);
            if (phase.equals("running")) desktopRuns();
            assertTrue(phase, LinuxTerminalActivity.possible(app));
            ActivityController<LinuxHomeActivity> c = home();
            View r = decor(c.get());
            List<String> texts = BrowserTestKit.texts(r);
            System.out.println(phase + ": " + texts);
            assertTrue(phase, texts.contains("node server.js"));
            page(c.get(), "home-with-desktop-" + phase);
            assertEquals(phase, LinuxTerminalActivity.class.getName(), opens(r, R.string.te_open));
            if (phase.equals("ready")) {
                assertEquals("Start is the desktop's", LinuxActivity.class.getName(), opens(r, R.string.hm_ready_go));
            } else if (phase.equals("running")) {
                assertTrue(texts.indexOf(s(R.string.hm_running_go)) < texts.indexOf(terminal));
                assertTrue("Shut down is the last", texts.indexOf(terminal)
                        < texts.indexOf(s(R.string.ln_close_shutdown)));
            }
            c.pause().stop().destroy();
        }
        // One that had its desktop from the start has neither: a start.sh in it is its user's own.
        assertTrue(new File(root, ".stamp-base").delete());
        for (String phase : new String[]{"running", "installing-desktop", "error", "ready"}) {
            if (!phase.equals("running")) state(phase);
            ActivityController<LinuxHomeActivity> c = home();
            List<String> texts = BrowserTestKit.texts(decor(c.get()));
            assertFalse(phase, texts.contains("node server.js"));
            assertFalse(phase, texts.contains(terminal));
            c.pause().stop().destroy();
        }
    }

    /** Shut down ends an added desktop and nothing beside it. The question says so, on both screens that ask it. */
    @Test
    public void shuttingDownAnAddedDesktopSaysWhatGoesOn() throws Exception {
        bare(LinuxDistro.ALPINE, "git");
        assertTrue(LinuxHeadless.saveProgram(app, "node server.js"));
        assertTrue(Linux.addDesktop(app));
        assertTrue(new File(root, ".no-desktop").delete());
        put(new File(root, ".stamp-desktop"), "");
        desktopRuns();
        for (boolean more : new boolean[]{false, true}) {
            if (more) {
                LinuxHeadless.Now now = new LinuxHeadless.Now();
                now.program = LinuxKeeper.RUNNING;
                now.at = pageNow() - 60_000;
                running(now);
            }
            ActivityController<LinuxHomeActivity> home = home();
            button(decor(home.get()), s(R.string.ln_close_shutdown)).performClick();
            BrowserTestKit.settle(300);
            Dialog d = ShadowDialog.getLatestDialog();
            asks(d, more, R.string.hm_stop_body);
            if (more) shot(home.get(), d, "home-shut-down-desktop");
            BrowserTestKit.drainServices();
            button(d.getWindow().getDecorView(), s(R.string.ln_close_shutdown)).performClick();
            BrowserTestKit.settle(300);
            List<String> sent = BrowserTestKit.actions(BrowserTestKit.drainServices());
            assertTrue(sent.toString(), sent.contains("STOP") && !sent.contains("SHUTDOWN"));
            home.pause().stop().destroy();

            ActivityController<LinuxActivity> window = chooser();
            window.get().onBackPressed();
            BrowserTestKit.settle(300);
            d = ShadowDialog.getLatestDialog();
            asks(d, more, R.string.ln_close_body_phone);
            if (more) shot(window.get(), d, "window-shut-down-desktop");
            d.dismiss();
            window.pause().stop().destroy();
        }
    }

    private void asks(Dialog d, boolean more, int usual) {
        List<String> texts = BrowserTestKit.texts(d.getWindow().getDecorView());
        assertEquals(texts.toString(), more, texts.contains(s(R.string.te_desktop_title)));
        assertEquals(texts.toString(), more, texts.contains(s(R.string.te_desktop_body)));
        assertEquals(texts.toString(), !more, texts.contains(s(R.string.ln_close_title)));
        assertEquals(texts.toString(), !more, texts.contains(s(usual)));
    }

    /** Reinstall is confirmed: what is about to be deleted is not offered for its last second. */
    @Test
    public void afterReinstallNothingOfTheOldOneIsOffered() throws Exception {
        for (String phase : new String[]{"ready", "installing-desktop", "error"}) {
            bare(LinuxDistro.ALPINE, "git");
            assertTrue(LinuxHeadless.saveProgram(app, "node server.js"));
            state(phase);
            ActivityController<LinuxHomeActivity> c = home();
            View r = decor(c.get());
            assertTrue(phase, BrowserTestKit.texts(r).contains("node server.js"));
            for (View v : BrowserTestKit.all(r)) {
                if (s(R.string.hm_more).contentEquals(String.valueOf(v.getContentDescription()))) v.performClick();
            }
            assertTrue(ShadowPopupMenu.getLatestPopupMenu().getMenu().performIdentifierAction(1, 0));
            BrowserTestKit.settle(300);
            BrowserTestKit.drainServices();
            button(ShadowDialog.getLatestDialog().getWindow().getDecorView(), s(R.string.ln_reinstall_go)).performClick();
            BrowserTestKit.settle(1500);
            assertTrue(BrowserTestKit.actions(BrowserTestKit.drainServices()).contains("RESET"));
            List<String> texts = BrowserTestKit.texts(r);
            assertFalse(phase, texts.contains("node server.js"));
            assertFalse(phase, texts.contains(s(R.string.te_open)));
            c.pause().stop().destroy();
        }
    }

    // ── Settings ──

    /** Settings says what such a Linux has: files for a browser, and nothing that draws. */
    @Test
    public void settingsLeavesOutWhatNeedsADesktop() throws Exception {
        String quality = s(R.string.bw_set_quality);
        File browser = new File(app.getFilesDir(), "browser");
        put(new File(browser, "state"), "listening 7443\n");
        for (boolean desktop : new boolean[]{false, true}) {
            if (desktop) assertTrue(new File(root, ".no-desktop").delete());
            else bare(LinuxDistro.ALPINE, "git");
            new LinuxBrowser(browser).setOn(true);
            ActivityController<LinuxSettingsActivity> c = Robolectric.buildActivity(LinuxSettingsActivity.class).setup();
            BrowserTestKit.settle(400);
            View r = decor(c.get());
            System.out.println("settings, desktop " + desktop + ": " + joined(r));
            List<String> texts = BrowserTestKit.texts(r);
            assertTrue("the address to type", texts.contains("192.168.2.25:7443"));
            assertEquals(!desktop, texts.contains(s(R.string.bw_set_sub_bare)));
            assertEquals(desktop, texts.contains(s(R.string.bw_set_sub)));
            assertEquals("Low, Medium and High are of a picture", desktop, texts.contains(quality));
            assertEquals("no Linux app that draws", desktop, texts.contains(s(R.string.hm_set_graphics)));
            assertTrue("starts with the phone all the same", texts.contains(s(R.string.hm_set_startup)));
            page(c.get(), desktop ? "settings-desktop" : "settings-bare");
            c.pause().stop().destroy();
        }
    }

    // ── the other languages ──

    /** Pictures only, so only when asked for: the same pages in every other language, on a narrow and long screen. */
    @Test
    public void picturesInEveryLanguage() throws Exception {
        org.junit.Assume.assumeFalse("no pictures asked for", System.getProperty("browser.shots", "").isEmpty());
        for (String lang : new String[]{"de", "es", "fr", "pt", "zh", "ar", "hi", "gu"}) {
            RuntimeEnvironment.setQualifiers(lang + "-w360dp-h1100dp-xhdpi");
            app = RuntimeEnvironment.getApplication();
            deleteAll(root);
            new File(app.getFilesDir(), "linux-apps").delete();
            ActivityController<LinuxHomeActivity> fresh = home();
            shot(fresh.get(), "lang-" + lang + "-new");
            fresh.pause().stop().destroy();
            ActivityController<LinuxActivity> choose = chooser();
            shot(choose.get(), "lang-" + lang + "-chooser");
            choose.pause().stop().destroy();

            bare(LinuxDistro.ALPINE, "nodejs");
            ActivityController<LinuxHomeActivity> c = home();
            shot(c.get(), "lang-" + lang + "-ready");
            button(decor(c.get()), s(R.string.pg_set_up)).performClick();
            Dialog sheet = ShadowDialog.getLatestDialog();
            BrowserTestKit.settle(300);
            shot(c.get(), sheet, "lang-" + lang + "-sheet");
            sheet.dismiss();
            c.pause().stop().destroy();

            assertTrue(LinuxHeadless.saveProgram(app, "node server.js"));
            put(LinuxHeadless.programLog(app), "--- 2026-12-22 17:20:00 ---\nbind() to 0.0.0.0:80 failed (13: Permission denied)\n");
            LinuxHeadless.Now now = new LinuxHeadless.Now();
            now.program = LinuxKeeper.WAITING;
            now.exit = 1;
            now.at = pageNow() + 60_000;
            running(now);
            shadowOf(app.getSystemService(android.os.PowerManager.class))
                    .setIgnoringBatteryOptimizations(app.getPackageName(), false);
            c = home();
            shot(c.get(), "lang-" + lang + "-waiting");
            c.pause().stop().destroy();
            quiet();
            lock = null;
            lockFile = null;
            assertTrue(LinuxHeadless.saveProgram(app, ""));
        }
    }

    private static void deleteAll(File f) {
        File[] in = f.listFiles();
        if (in != null) for (File g : in) deleteAll(g);
        f.delete();
    }

    // ── the small things behind the card ──

    @Test
    public void portsAreReadFromWhatTheRunPrinted() {
        assertEquals(List.of(3000), LinuxHomeProgram.portsIn("Server listening at http://0.0.0.0:3000"));
        assertEquals(List.of(8080, 8443), LinuxHomeProgram.portsIn("http 8080, https 8443, again 8080"));
        assertEquals("a version, an address and what is too large or too small are none", List.of(),
                LinuxHomeProgram.portsIn("v24.11.1 192.168.1.20 81 1023 99999 1234567"));
        assertEquals("the web's own two are", List.of(80, 443),
                LinuxHomeProgram.portsIn("listen 80 default_server; listen [::]:80; listen 443 ssl; # not 800"));
        assertEquals("\nsecond\n", LinuxHomeProgram.thisRun(
                "--- 2026-12-22 10:00:00 ---\nfirst\n--- 2026-12-22 10:05:00 ---\nsecond\n"));
        assertEquals("no mark", LinuxHomeProgram.thisRun("no mark"));
    }

    @Test
    public void theClockAndTheName() {
        assertEquals("0:00:00", LinuxHomeProgram.clock(-3));
        assertEquals("0:01:05", LinuxHomeProgram.clock(65));
        assertEquals("23:59:59", LinuxHomeProgram.clock(86_399));
        assertEquals("1:00:00:00", LinuxHomeProgram.clock(86_400));
        assertEquals("12:13:14:15", LinuxHomeProgram.clock(12 * 86_400 + 13 * 3600 + 14 * 60 + 15));
        assertEquals("node server.js", LinuxHomeProgram.lastCommand("# mine\n\ncd /root/x\nexport A=1\nnode server.js\n"));
        assertEquals("cd /root/x", LinuxHomeProgram.lastCommand("cd /root/x"));
        assertEquals("start.sh", LinuxHomeProgram.lastCommand("# nothing yet"));
        assertEquals("start.sh", LinuxHomeProgram.lastCommand(""));
        // The last one is the server, whatever is done before it.
        assertEquals("nginx", LinuxHomeProgram.lastCommand("mkdir -p /run/nginx\nphp-fpm84\nexec nginx"));
        assertEquals("npm start", LinuxHomeProgram.lastCommand("echo hi\ncd /root/app && export A=1; npm start"));
        assertEquals("node a.js --port 3000 --host 0.0.0.0",
                LinuxHomeProgram.lastCommand("node a.js \\\n  --port 3000 \\\n  --host 0.0.0.0\n"));
        assertEquals("node b.js", LinuxHomeProgram.lastCommand("if [ -f b.js ]; then\n  node b.js\nfi\nwait"));
        assertEquals("node c.js", LinuxHomeProgram.lastCommand("#!/bin/bash\nnode c.js"));
        // Python's lines are not commands.
        assertEquals("start.sh", LinuxHomeProgram.lastCommand("#!/usr/bin/env python3\nprint(1)"));
    }

    /** What the log's sheet shows of what a program wrote for a terminal. */
    @Test
    public void theLogReadsAsText() throws Exception {
        assertEquals("ready on 3000\n", LinuxHeadless.printed("\033[32mready\033[0m on \033[1m3000\033[0m\r\n"));
        assertEquals("a line drawn over again, as it was last", "100%\ndone\n",
                LinuxHeadless.printed("10%\r55%\r100%\r\ndone\n"));
        assertEquals("55%", LinuxHeadless.printed("10%\r55%\r"));
        assertEquals("a\tb", LinuxHeadless.printed("a\tb\007"));
        assertEquals("", LinuxHeadless.printed("\033]0;title\007"));
        File log = LinuxHeadless.programLog(app);
        assertEquals("", LinuxHeadless.logTail(app, 100));
        put(log, "first line\nsecond line\nthird é\n");
        assertEquals("first line\nsecond line\nthird é\n", LinuxHeadless.logTail(app, 1000));
        assertEquals("whole lines only", "third é\n", LinuxHeadless.logTail(app, 15));
    }

    private static String text(File f) throws Exception {
        return new String(Files.readAllBytes(f.toPath()), StandardCharsets.UTF_8);
    }

    /** A server that logs every request: the last MB is kept beside a log that begins again, with the run's beginning. */
    @Test
    public void aBigLogIsCut() throws Exception {
        File log = LinuxHeadless.programLog(app);
        StringBuilder b = new StringBuilder("--- 2026-12-21 09:00:00 ---\nan older run\n" + RUN);
        long from = b.length();
        b.append("ready on 3000\n");
        for (int i = 0; b.length() < 6 << 20; i++) b.append("GET /page/").append(i).append(" 200\n");
        String all = b.toString();
        put(log, all);
        long now = LinuxHeadless.trim(log, from);
        File old = new File(log.getPath() + ".1");
        assertEquals(1 << 20, old.length());
        assertTrue(all.endsWith(text(old)));
        String kept = text(log);
        assertTrue(kept.substring(0, 80), kept.startsWith(RUN + "ready on 3000\nGET /page/0 200\n"));
        assertTrue("whole lines, and a sign of the cut", kept.endsWith(" 200\n…\n"));
        assertTrue(kept.length() + " is little", kept.length() < 9000);
        assertEquals(RUN.length(), now);
        assertTrue(LinuxHeadless.logHead(app, now, 100).startsWith("ready on 3000\nGET /page/0 200\n"));
        // It goes on, and is cut again some weeks later: the beginning is still the same.
        put(log, kept + all.substring((int) from));
        assertEquals(now, LinuxHeadless.trim(log, now));
        assertTrue(text(log).startsWith(RUN + "ready on 3000\nGET /page/0 200\n"));

        // Nothing is kept of a run that is over, nor of a file someone wrote anew.
        put(log, all);
        assertEquals(0, LinuxHeadless.trim(log, 0));
        assertEquals(0, log.length());
        put(log, all);
        assertEquals(0, LinuxHeadless.trim(log, from + 5));
        assertEquals(0, log.length());
        put(log, all);
        assertEquals(0, LinuxHeadless.trim(log, 9L << 20));
        assertEquals(0, log.length());

        put(log, "small\n");
        assertEquals(from, LinuxHeadless.trim(log, from));
        assertEquals(6, log.length());
    }

    /** Ubuntu's shell begins with a complaint about every group without a name, and Android gives an app its own. */
    @Test
    public void androidsGroupsGetNames() {
        String has = "root:x:0:\naid_inet:x:3003:\n";
        assertEquals("aid_9997:x:9997:\naid_20275:x:20275:\naid_50275:x:50275:\n",
                LinuxHeadless.unnamed(has, "Name:\tlinux\nGroups:\t3003 9997 20275 50275 \nVmPeak:\t1 kB\n"));
        assertEquals("all of them have one", "", LinuxHeadless.unnamed(has, "Groups:\t3003 \n"));
        assertEquals("in none", "", LinuxHeadless.unnamed(has, "Groups:\t \n"));
        assertEquals("a number inside another is not it", "aid_300:x:300:\n",
                LinuxHeadless.unnamed(has, "Groups:\t300\n"));
    }

    /** The first lines of a run, for the port they name: whole ones when there are more, or as far as they go. */
    @Test
    public void howARunBegan() throws Exception {
        File log = LinuxHeadless.programLog(app);
        assertEquals("", LinuxHeadless.logHead(app, 28, 100));
        put(log, RUN + "\033[32mready\033[0m on 3000\nand 4000");
        assertEquals("ready on 3000\nand 4000", LinuxHeadless.logHead(app, RUN.length(), 100));
        assertEquals("cut off, the last one is no line", "ready on 3000\n",
                LinuxHeadless.logHead(app, RUN.length(), 28));
        assertEquals("no telling where", "", LinuxHeadless.logHead(app, 0, 100));
        assertEquals("written anew, and shorter", "", LinuxHeadless.logHead(app, 5000, 100));
    }

    @Test
    public void whatRunsIsReadAsItWasWritten() throws Exception {
        LinuxHeadless.Now n = new LinuxHeadless.Now();
        n.program = LinuxKeeper.WAITING;
        n.at = 1_798_000_000_123L;
        n.exit = 137;
        n.restarts = 4;
        n.log = 5_000_000_000L;
        n.terminals = 2;
        n.left = 1;
        assertEquals(n.pack(), LinuxHeadless.Now.unpack(n.pack()).pack());
        assertEquals(5_000_000_000L, LinuxHeadless.Now.unpack(n.pack()).log);
        // Killed with everything it ran: the words stay behind, the lock does not.
        put(new File(app.getFilesDir(), "linux-live"), n.pack());
        LinuxHeadless.Now now = LinuxHeadless.now(app);
        assertFalse(now.on);
        assertEquals(LinuxKeeper.OFF, now.program);
        assertEquals(0, now.terminals);
        running(n);
        now = LinuxHeadless.now(app);
        assertTrue(now.on);
        assertEquals(LinuxKeeper.WAITING, now.program);
        assertEquals(137, now.exit);
        assertEquals(2, now.terminals);
        assertEquals("an empty or torn file is no program", LinuxKeeper.OFF,
                LinuxHeadless.Now.unpack("program=\nat=x\nte").program);
    }

    /**
     * Android 11's setsid is over before what it starts is, unless it is told to
     * wait, and the app takes that for the end of the script. The ones before it
     * do not know the word, and refuse to start anything.
     */
    @Test
    public void onlyAndroid11sSetsidIsToldToWait() throws Exception {
        int was = android.os.Build.VERSION.SDK_INT;
        try {
            for (int sdk : new int[]{26, 29, 30, 31, 34, 36}) {
                ReflectionHelpers.setStaticField(android.os.Build.VERSION.class, "SDK_INT", sdk);
                assertEquals("API " + sdk, sdk == 30 ? "-w" : null, Linux.scriptEnv(app).get("LINUX_SETSID_WAIT"));
            }
        } finally {
            ReflectionHelpers.setStaticField(android.os.Build.VERSION.class, "SDK_INT", was);
        }
        int scripts = 0;
        for (String f : app.getAssets().list("linux")) {
            if (!f.endsWith(".sh")) continue;
            String text = new String(app.getAssets().open("linux/" + f).readAllBytes(), StandardCharsets.UTF_8);
            for (String line : text.split("\n")) {
                if (!line.contains("/system/bin/setsid") || line.contains("[ -z")) continue;
                scripts++;
                assertTrue(f + ": " + line, line.contains("/system/bin/setsid $LINUX_SETSID_WAIT"));
            }
        }
        assertEquals("setup, rt, win, app, ssh and run", 6, scripts);
    }

    /** Node.js counts the cores by the lines of /proc/stat, which Android hides from apps. */
    @Test
    public void theCoresNodeCounts() {
        String s = LinuxHeadless.procStat(8, 1_797_000_000L);
        assertEquals(8, s.lines().filter(l -> l.matches("cpu\\d+ .*")).count());
        assertTrue(s, s.startsWith("cpu  "));
        assertTrue(s, s.contains("\nbtime 1797000000\n"));
        for (String l : s.split("\n")) {
            if (l.startsWith("cpu")) assertEquals(l, 10, l.trim().split("\\s+").length - 1);
        }
    }

    @Test
    public void commandsKeepTheirOwnFirstLine() throws Exception {
        bare(LinuxDistro.ALPINE, "");
        assertTrue(LinuxHeadless.saveProgram(app, "#!/usr/bin/env python3\r\nprint(1)\r\n"));
        assertEquals("#!/usr/bin/env python3\nprint(1)\n", Linux.readFile(LinuxHeadless.program(app)));
        assertEquals("#!/usr/bin/env python3\nprint(1)", LinuxHeadless.programText(app));
        assertTrue(LinuxHeadless.saveProgram(app, "nginx"));
        assertEquals("nginx", LinuxHeadless.programText(app));
        assertTrue(LinuxHeadless.saveProgram(app, "  \n"));
        assertFalse("with nothing in it there is none", LinuxHeadless.program(app).exists());
        assertEquals("", LinuxHeadless.programText(app));
        assertFalse(LinuxHeadless.wanted(app));
    }

    @Test
    public void aFreePortIsNotTakenAndABusyOneIs() throws Exception {
        try (ServerSocket busy = new ServerSocket(0, 1, InetAddress.getByName("127.0.0.1"))) {
            assertTrue(LinuxHomeProgram.taken("127.0.0.1", busy.getLocalPort()));
        }
        int free;
        try (ServerSocket s = new ServerSocket(0, 1, InetAddress.getByName("127.0.0.1"))) {
            free = s.getLocalPort();
        }
        assertFalse(LinuxHomeProgram.taken("127.0.0.1", free));
    }
}
