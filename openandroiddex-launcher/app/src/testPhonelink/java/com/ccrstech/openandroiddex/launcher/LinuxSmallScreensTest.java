package com.ccrstech.openandroiddex.launcher;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Context;
import android.view.Menu;
import android.view.View;
import android.widget.TextView;

import org.json.JSONArray;
import org.json.JSONObject;
import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.Shadows;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;
import org.robolectric.annotation.LooperMode;
import org.robolectric.shadows.ShadowAlertDialog;
import org.robolectric.shadows.ShadowBinder;
import org.robolectric.shadows.ShadowPopupMenu;
import org.robolectric.util.ReflectionHelpers;
import org.robolectric.util.ReflectionHelpers.ClassParameter;

import java.io.File;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/**
 * The phone's own screens with a small Linux on it: the window that shows Linux, the
 * menu of its tile, its settings, and the list of its apps. Nothing there leads
 * nowhere, also when the one program of that Linux has gone and Linux has stayed.
 */
@RunWith(RobolectricTestRunner.class)
@LooperMode(LooperMode.Mode.PAUSED)
@GraphicsMode(GraphicsMode.Mode.LEGACY) // what is on the screen, and not how it looks
@Config(sdk = 34, qualifiers = "w1280dp-h800dp-mdpi",
        shadows = {DeskDisplayShadow.class, DeskGpuShadow.class},
        instrumentedPackages = {"com.ccrstech.openandroiddex.launcher"})
public class LinuxSmallScreensTest {

    private Context app;
    private FakeLinux linux;
    private ActivityController<? extends Activity> window;

    @Before
    public void phone() {
        DeskTestKit.phone();
        app = RuntimeEnvironment.getApplication();
        linux = new FakeLinux(app);
        DeskGpuShadow.available = true;
        ReflectionHelpers.setStaticField(LinuxActivity.class, "live", null);
        // It keeps the phone of the test before this one.
        ReflectionHelpers.setStaticField(LinuxWindows.class, "instance", null);
    }

    @After
    public void closed() throws Exception {
        if (window != null) window.pause().stop().destroy();
        linux.close();
    }

    private void small(boolean texts) {
        linux.chosenSmall();
        linux.ready();
        linux.texts(texts);
    }

    private void full() {
        linux.chosen("void", true);
        linux.ready();
    }

    private String s(int res, Object... args) {
        return app.getString(res, args);
    }

    // ── the window that shows Linux ──

    private void open(Class<? extends Activity> k) throws Exception {
        window = Robolectric.buildActivity(k).setup();
        DeskTestKit.settle(2500);
    }

    private String shown() {
        List<String> all = new ArrayList<>();
        for (View v : DeskTestKit.all(window.get().getWindow().getDecorView())) {
            if (v instanceof TextView && v.isShown() && ((TextView) v).length() > 0) all.add(((TextView) v).getText().toString());
        }
        return String.join(" | ", all);
    }

    private static View button(View in, String words) {
        for (View v : DeskTestKit.all(in)) {
            if (v instanceof TextView && v.hasOnClickListeners() && words.contentEquals(((TextView) v).getText())) return v;
        }
        return null;
    }

    private void press(String words) throws Exception {
        View b = button(window.get().getWindow().getDecorView(), words);
        assertNotNull("nothing to press says " + words + " in " + shown(), b);
        b.performClick();
        DeskTestKit.settle(2500);
    }

    @Test
    public void withItsProgram_theWindowStartsIt() throws Exception {
        small(true);
        open(LinuxActivity.class);
        assertTrue(shown(), shown().contains(s(R.string.ln_starting_small)));
        assertFalse("there is none: " + shown(), shown().toLowerCase(Locale.ROOT).contains("desktop"));
        assertTrue(linux.asked().contains("START"));
    }

    /** The setup calls the packages of the screen "desktop" as well. */
    @Test
    public void whileItIsSetUp_noDesktopIsSpokenOf() throws Exception {
        for (String word : new String[]{"installing:desktop", "installing-desktop"}) {
            linux.chosenSmall();
            linux.phase("installing-desktop", 45, word);
            open(LinuxActivity.class);
            assertTrue(shown(), shown().contains(s(R.string.ln_step_apt_install)));
            assertFalse(shown(), shown().toLowerCase(Locale.ROOT).contains("desktop"));
            window.pause().stop().destroy();
        }
        linux.chosen("void", true);
        linux.phase("installing-desktop", 45, "installing:desktop");
        open(LinuxActivity.class);
        assertTrue(shown(), shown().contains(s(R.string.ln_step_installing, "desktop")));
    }

    /** The script's word for it is the same as after a log out, which only a desktop has. */
    @Test
    public void oneThatHasEnded_isNotSaidToBeLoggedOut() throws Exception {
        full();
        Files.write(Linux.rtExit(app).toPath(), "0\n".getBytes(StandardCharsets.UTF_8));
        open(LinuxActivity.class);
        assertTrue(shown(), shown().contains(s(R.string.ln_session_ended)));
        window.pause().stop().destroy();

        small(true);
        Files.write(Linux.rtExit(app).toPath(), "0\n".getBytes(StandardCharsets.UTF_8));
        open(LinuxActivity.class);
        assertFalse(shown(), shown().contains(s(R.string.ln_session_ended)));
        assertTrue(shown(), shown().contains(s(R.string.ln_session_failed)));
        press(s(R.string.ln_session_start));
        assertTrue(linux.asked().contains("START"));
    }

    @Test
    public void withoutIt_theWindowSaysSo_andBringsInADesktop() throws Exception {
        small(false);
        open(LinuxActivity.class);
        assertTrue(shown(), shown().contains(s(R.string.hm_ready_sub_bare, "Void Linux")));
        assertTrue(shown(), shown().contains(s(R.string.hm_desktop_body)));
        assertFalse("an empty screen was asked for", linux.asked().contains("START"));

        press(s(R.string.hm_inside_desktop));
        assertTrue(Linux.addingDesktop(app));
        assertTrue(linux.asked().contains(FakeLinux.SET_UP));
        assertTrue(shown(), shown().contains(s(R.string.ln_installing)));
        assertFalse("nor is one while the desktop comes in", linux.asked().contains("START"));

        linux.ready();
        DeskTestKit.settle(2500);
        assertTrue(shown(), shown().contains(s(R.string.ln_starting)));
        assertTrue("then it is Linux like any other", linux.asked().contains("START"));
    }

    @Test
    public void aDesktopThatWillNotCome_isLeftOut_andTheWayBackIsSaid() throws Exception {
        small(false);
        linux.addDesktop();
        linux.failedAt("desktop", 45);
        open(LinuxActivity.class);
        press(s(R.string.ln_step_skip, s(R.string.ln_step_skip_desktop_name)));
        android.app.Dialog asks = org.robolectric.shadows.ShadowDialog.getLatestDialog();
        View all = asks.getWindow().getDecorView();
        List<String> words = new ArrayList<>();
        for (View v : DeskTestKit.all(all)) if (v instanceof TextView) words.add(((TextView) v).getText().toString());
        assertTrue(words.toString(), words.contains(s(R.string.ln_step_skip_desktop_tile, s(R.string.hm_inside_desktop))));
        assertFalse("this app is not that one", words.toString().contains("in LinuxOnDroid"));
        button(all, s(R.string.ln_step_skip_go)).performClick();
        DeskTestKit.settle(300);
        assertFalse(Linux.addingDesktop(app));
        assertEquals("none\nvoid\nsmall", linux.choice());
    }

    /** While a small Linux is set up its screen's packages are a step of that name too, and nobody can do without them. */
    @Test
    public void theScreenItself_cannotBeSkipped() throws Exception {
        linux.chosenSmall();
        linux.unpacked();
        linux.failedAt("desktop", 45);
        open(LinuxActivity.class);
        assertTrue(shown(), shown().contains(s(R.string.ln_retry)));
        assertFalse(shown(), shown().contains(s(R.string.ln_step_skip, s(R.string.ln_step_skip_desktop_name))));
    }

    // ── the menu of its tile ──

    /** The menu by itself: the whole desktop talks to a program on the phone when it starts. */
    private Menu menu() {
        LauncherActivity desktop = Robolectric.buildActivity(LauncherActivity.class).get();
        Activity shown = Robolectric.buildActivity(Activity.class).setup().get();
        View tile = new View(shown);
        shown.setContentView(tile);
        ReflectionHelpers.callInstanceMethod(desktop, "showLinuxMenu", ClassParameter.from(View.class, tile));
        return ShadowPopupMenu.getLatestPopupMenu().getMenu();
    }

    private static List<String> entries(Menu menu) {
        List<String> all = new ArrayList<>();
        for (int i = 0; i < menu.size(); i++) all.add(menu.getItem(i).getTitle().toString());
        return all;
    }

    @Test
    public void theMenuOfTheTile_hasAPlaceForAppsOrTheWayToOne() {
        List<String> none = entries(menu());
        assertTrue(none.toString(), none.contains(s(R.string.ln_apps_menu)));
        assertFalse(none.toString(), none.contains(s(R.string.hm_inside_desktop)));

        full();
        assertEquals("a Linux with a desktop", withUninstall(none), entries(menu()));

        small(true);
        List<String> one = entries(menu());
        assertFalse(one.toString(), one.contains(s(R.string.ln_apps_menu)));
        assertTrue(one.toString(), one.contains(s(R.string.hm_inside_desktop)));
        assertTrue(one.toString(), one.contains(s(R.string.ln_reinstall)));
        assertTrue(one.toString(), one.contains(s(R.string.ln_uninstall)));

        linux.texts(false);
        assertFalse("the same small Linux again, with nothing in it", entries(menu()).contains(s(R.string.ln_reinstall)));

        linux.addDesktop();
        assertFalse("it is on its way", entries(menu()).contains(s(R.string.hm_inside_desktop)));
        linux.ready();
        assertEquals("and then it is one like the others", withUninstall(none), entries(menu()));
    }

    private List<String> withUninstall(List<String> menu) {
        List<String> all = new ArrayList<>(menu);
        all.add(s(R.string.ln_uninstall));
        return all;
    }

    @Test
    public void aSmallLinuxThatIsStillBeingSetUp_offersNoAppsAndNoDesktop() {
        linux.chosenSmall();
        linux.phase("apt-update", 35, "update");
        List<String> all = entries(menu());
        assertFalse(all.toString(), all.contains(s(R.string.ln_apps_menu)));
        assertFalse(all.toString(), all.contains(s(R.string.hm_inside_desktop)));
    }

    // ── what else shows Linux ──

    @Test
    public void itsSettings_haveNoSwitchForAChipThatNothingUses() throws Exception {
        full();
        open(LinuxSettingsActivity.class);
        assertTrue(shown(), shown().contains(s(R.string.ln_gpu_menu)));
        window.pause().stop().destroy();
        small(true);
        open(LinuxSettingsActivity.class);
        assertFalse(shown(), shown().contains(s(R.string.ln_gpu_menu)));
    }

    private List<String> apps() throws Exception {
        CountDownLatch read = new CountDownLatch(1);
        LinuxWindows windows = LinuxWindows.get(app);
        windows.loadApps(read::countDown);
        for (int i = 0; i < 200 && read.getCount() > 0; i++) {
            DeskTestKit.settle(0);
            read.await(10, TimeUnit.MILLISECONDS);
        }
        assertEquals("the list was never read", 0, read.getCount());
        List<String> names = new ArrayList<>();
        for (LinuxApps.App a : windows.apps()) names.add(a.name);
        return names;
    }

    /** Messages as our setup puts it into Linux's menu, and a program that came along with some package. */
    private void programs() {
        linux.wrote("usr/bin/viewer", "");
        assertTrue(linux.in("usr/bin/viewer").setExecutable(true));
        linux.wrote("usr/share/applications/viewer.desktop", "[Desktop Entry]\nType=Application\nName=Viewer\nExec=viewer\n");
        linux.wrote("usr/local/bin/oadx-messages", "");
        assertTrue(linux.in("usr/local/bin/oadx-messages").setExecutable(true));
        linux.wrote("usr/local/share/applications/oadx-messages.desktop",
                "[Desktop Entry]\nType=Application\nName=Messages\nExec=/usr/local/bin/oadx-messages %u\nStartupWMClass=oadx-messages\n");
    }

    @Test
    public void itsOneProgram_isListedLikeAnyLinuxApp_andWhatCameWithItsPackagesIsNot() throws Exception {
        full();
        programs();
        assertEquals(List.of("Messages", "Viewer"), apps());
        assertFalse("with a desktop each has a window of its own", LinuxWindows.get(app).hasTheScreen());
        small(true);
        assertEquals(List.of("Messages"), apps());
        assertTrue(LinuxWindows.get(app).hasTheScreen());
        linux.texts(false);
        assertEquals("with the texts off it is not in there", List.of(), apps());
    }

    /** The list on the phone's desktop: a click opens the window that shows Linux, where Messages is all there is. */
    @Test
    public void aClickOnIt_opensTheWindowThatShowsLinux_andStartsNoWindowsForIt() throws Exception {
        small(true);
        programs();
        apps();
        LauncherActivity desktop = Robolectric.buildActivity(LauncherActivity.class).get();
        ReflectionHelpers.setStaticField(LauncherActivity.class, "live", new java.lang.ref.WeakReference<>(desktop));
        try {
            LinuxWindows.get(app).launch(LinuxWindows.get(app).apps().get(0));
            android.content.Intent opened = Shadows.shadowOf(desktop).getNextStartedActivity();
            assertNotNull("nothing was opened", opened);
            assertEquals(LinuxActivity.class.getName(), opened.getComponent().getClassName());
            assertEquals("no second display is started for it", List.of(), linux.asked());
            for (int i = 0; i < 100 && !new File(app.getFilesDir(), "phonelink/open").exists(); i++) Thread.sleep(10);
            assertTrue("Messages is to come to the front there", new File(app.getFilesDir(), "phonelink/open").exists());
        } finally {
            ReflectionHelpers.setStaticField(LauncherActivity.class, "live", null);
        }
    }

    /** The list on the computer: it is told that this one has Linux's screen, and shows that. */
    @Test
    public void aComputer_isToldThatItHasTheScreen() throws Exception {
        AppsProvider door = Robolectric.buildContentProvider(AppsProvider.class).create().get();
        ShadowBinder.setCallingUid(2000);
        try {
            full();
            programs();
            assertEquals("Messages false, Viewer false", listed(door));
            small(true);
            assertEquals("Messages true", listed(door));
            JSONObject ran = ask(door, "linux.run", new JSONObject().put("id", "oadx-messages"));
            assertFalse(ran.getBoolean("ok"));
            assertEquals("Update Open Android DeX on this computer to open Messages from here.", ran.getString("message"));
            assertEquals("no second display is started for it", List.of(), linux.asked());
        } finally {
            ShadowBinder.reset();
        }
    }

    private String listed(AppsProvider door) throws Exception {
        JSONArray list = ask(door, "linux.apps", new JSONObject()).getJSONArray("list");
        List<String> all = new ArrayList<>();
        for (int i = 0; i < list.length(); i++) {
            all.add(list.getJSONObject(i).getString("name") + " " + list.getJSONObject(i).getBoolean("screen"));
        }
        return String.join(", ", all);
    }

    /** As adb's shell asks: on a thread of its own, while the app's main thread goes on with its work. */
    private static JSONObject ask(AppsProvider door, String method, JSONObject with) throws Exception {
        String[] said = new String[1];
        Thread binder = new Thread(() -> {
            ShadowBinder.setCallingUid(2000);
            said[0] = door.call(method, with.toString(), null).getString("json");
        });
        binder.start();
        for (int i = 0; i < 500 && binder.isAlive(); i++) {
            DeskTestKit.settle(0);
            binder.join(10);
        }
        assertNotNull("no answer to " + method, said[0]);
        return new JSONObject(said[0]);
    }

    @Test
    public void nobodyStartsAnEmptyScreen() {
        small(true);
        assertNull(LinuxBoot.noDesktop(app));
        linux.texts(false);
        assertNotNull(LinuxBoot.noDesktop(app));
        RemoteHost host = ReflectionHelpers.newInstance(RemoteHost.class);
        ReflectionHelpers.setField(host, "ctx", app);
        assertEquals("none", ReflectionHelpers.callInstanceMethod(host, "desktopState",
                ClassParameter.from(Linux.Status.class, Linux.readStatus(app))));
        full();
        assertNull(LinuxBoot.noDesktop(app));
    }
}
