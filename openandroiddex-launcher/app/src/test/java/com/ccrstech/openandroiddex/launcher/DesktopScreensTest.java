package com.ccrstech.openandroiddex.launcher;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.content.Intent;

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
import org.robolectric.util.ReflectionHelpers;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.LinkedHashSet;
import java.util.List;

/**
 * The desktop on more than one monitor: each of the computer's other monitors shows
 * another screen of the desktop (ScreenActivity), a display of its own on the phone.
 *
 * Robolectric puts every activity on display 0, so "the same display" here is that one.
 */
@RunWith(RobolectricTestRunner.class)
@LooperMode(LooperMode.Mode.PAUSED)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = 34, qualifiers = "w1280dp-h800dp-mdpi",
        shadows = {DeskDisplayShadow.class, DeskGpuShadow.class},
        instrumentedPackages = {"com.ccrstech.openandroiddex.launcher"})
public class DesktopScreensTest {

    private Context app;

    @Before
    public void phone() {
        DeskTestKit.phone();
        app = RuntimeEnvironment.getApplication();
        DeskGpuShadow.available = true;
    }

    @Test
    public void aScreenStartedAgainOnItsDisplay_closesAsItOpens_andTheFirstStays() throws Exception {
        ActivityController<ScreenActivity> first = Robolectric.buildActivity(ScreenActivity.class).setup();
        DeskTestKit.settle(300);
        ActivityController<ScreenActivity> again = Robolectric.buildActivity(ScreenActivity.class).setup();
        DeskTestKit.settle(300);
        try {
            assertTrue("the second one closes", again.get().isFinishing());
            assertFalse("the first one stays", first.get().isFinishing());
            assertEquals("one screen on the display", 1, ScreenActivity.all().size());
            assertTrue("the one there is the first", ScreenActivity.all().get(0) == first.get());
        } finally {
            again.destroy();
            first.pause().stop().destroy();
        }
        assertEquals("no screen once it is closed", 0, ScreenActivity.all().size());
    }

    @Test
    public void theDesktopItself_isNoTwinOfAScreen() throws Exception {
        ActivityController<LauncherActivity> desk = Robolectric.buildActivity(LauncherActivity.class).setup();
        DeskTestKit.settle(300);
        ActivityController<ScreenActivity> screen = Robolectric.buildActivity(ScreenActivity.class).setup();
        DeskTestKit.settle(300);
        try {
            assertFalse("a screen beside the desktop's own activity opens", screen.get().isFinishing());
            assertFalse("and the desktop stays", desk.get().isFinishing());
        } finally {
            screen.pause().stop().destroy();
            desk.pause().stop().destroy();
        }
    }

    /** What the minimised-window broadcast leaves a screen's taskbar holding. */
    private static LinkedHashSet<String> pinsAfter(LauncherActivity l, Intent minimised) throws Exception {
        l.sendBroadcast(minimised.setPackage(l.getPackageName()));
        DeskTestKit.settle(100);
        return ReflectionHelpers.getField(l, "minimisedPkgs");
    }

    @Test
    public void aMinimisedWindow_isPinnedOnTheScreenItWasMinimisedOn_only() throws Exception {
        ActivityController<LauncherActivity> desk = Robolectric.buildActivity(LauncherActivity.class).setup();
        DeskTestKit.settle(300);
        try {
            int here = desk.get().displayId();
            int elsewhere = here + 7;
            LinkedHashSet<String> pins = pinsAfter(desk.get(), new Intent(LauncherActivity.ACTION_MINIMISED)
                    .putExtra("pkgs", "com.example.here,com.example.there")
                    .putExtra("activities", "com.example.here.Main,com.example.there.Main")
                    .putExtra("displays", here + "," + elsewhere));
            assertEquals("this screen's window only", new ArrayList<>(Arrays.asList("com.example.here")),
                    new ArrayList<>(pins));
            LinkedHashSet<String> activities = ReflectionHelpers.getField(desk.get(), "minimisedActivities");
            assertEquals("and its activity, for our own windows' routing",
                    new ArrayList<>(Arrays.asList("com.example.here.Main")), new ArrayList<>(activities));

            // A sender that names no screens (a service from before screens): every
            // window is this screen's, as it always was.
            pins = pinsAfter(desk.get(), new Intent(LauncherActivity.ACTION_MINIMISED)
                    .putExtra("pkgs", "com.example.here,com.example.there")
                    .putExtra("activities", "com.example.here.Main,com.example.there.Main"));
            assertEquals("no screens named: all of them",
                    new ArrayList<>(Arrays.asList("com.example.here", "com.example.there")), new ArrayList<>(pins));

            pins = pinsAfter(desk.get(), new Intent(LauncherActivity.ACTION_MINIMISED)
                    .putExtra("pkgs", "")
                    .putExtra("activities", "")
                    .putExtra("displays", ""));
            assertTrue("nothing minimised: no pins", pins.isEmpty());
        } finally {
            desk.pause().stop().destroy();
        }
    }

    @Test
    public void aScreensTaskbar_listsItsDisplaysApps_notTheDesktopsOwn() {
        List<WmClient.Task> tasks = new ArrayList<>();
        tasks.add(task("com.example.mail"));
        tasks.add(task(app.getPackageName()));           // the screen's own task
        tasks.add(task("?"));                            // a task the daemon could not name
        tasks.add(task("com.example.maps"));
        tasks.add(task("com.example.mail"));             // a second window of the same app
        assertEquals(new ArrayList<>(Arrays.asList("com.example.mail", "com.example.maps")),
                new ArrayList<>(ScreenActivity.packagesOf(tasks, app.getPackageName())));
    }

    private static WmClient.Task task(String pkg) {
        WmClient.Task t = new WmClient.Task();
        t.pkg = pkg;
        return t;
    }
}
