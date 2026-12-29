package com.ccrstech.openandroiddex.launcher.phonelink;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.junit.Assert.fail;

import android.app.Application;
import android.os.Process;
import android.util.Base64;

import com.ccrstech.openandroiddex.launcher.FakeLinux;
import com.ccrstech.openandroiddex.launcher.FakeNet;

import org.json.JSONObject;
import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowBinder;

import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/** The door for the computer: who is let in, and what an answer looks like. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34)
public class PhoneLinkProviderTest {

    private static final int SHELL = 2000;
    private static final int CODE = Base64.URL_SAFE | Base64.NO_PADDING | Base64.NO_WRAP;

    private final Application app = RuntimeEnvironment.getApplication();
    private FakeLinux linux;
    private PhoneLinkProvider door;

    @Before
    public void aPhone() {
        linux = new FakeLinux(app);
        new FakeNet(app).wifi("home", true);
        door = Robolectric.buildContentProvider(PhoneLinkProvider.class).create().get();
        ShadowBinder.setCallingUid(SHELL);
    }

    @After
    public void end() throws Exception {
        ShadowBinder.reset();
        linux.close();
    }

    private JSONObject ask(String method, String arg) throws Exception {
        String said = door.call(method, arg, null).getString("result");
        assertTrue("nothing in it that a shell would take apart", said.matches("[A-Za-z0-9_-]+"));
        return new JSONObject(new String(Base64.decode(said, CODE), StandardCharsets.UTF_8));
    }

    private static String arg(String json) {
        return Base64.encodeToString(json.getBytes(StandardCharsets.UTF_8), CODE);
    }

    @Test
    public void onlyTheShellIsLetIn() throws Exception {
        for (int uid : new int[]{Process.myUid(), 10_123, 1_000, 99_123}) {
            ShadowBinder.setCallingUid(uid);
            for (String method : new String[]{"status", "on", "off", "open", "anything"}) {
                try {
                    door.call(method, null, null);
                    fail(uid + " may " + method);
                } catch (SecurityException asItShould) {
                    // nothing was done for it
                }
            }
        }
        assertFalse(LinkFiles.of(app).on());
        assertEquals(FakeLinux.NOTHING, linux.asked());
        ShadowBinder.setCallingUid(0);
        assertTrue(ask("status", null).getBoolean("ok"));
    }

    @Test
    public void onAndOff_answerWithHowThingsStand() throws Exception {
        assertFalse(ask("status", null).getBoolean("on"));
        JSONObject on = ask("on", null);
        assertTrue(on.getBoolean("on"));
        assertEquals("installing", on.getString("linux"));
        assertEquals(Arrays.asList(FakeLinux.SET_UP), linux.asked());
        JSONObject off = ask("off", null);
        assertTrue(off.getBoolean("ok"));
        assertFalse(off.getBoolean("on"));
    }

    @Test
    public void mobileData_isUsedOnlyWhenThePersonSaysSo() throws Exception {
        new FakeNet(app).mobileData();
        assertEquals("mobile", ask("on", null).getString("problem"));
        assertEquals(FakeLinux.NOTHING, linux.asked());
        assertTrue(ask("on", arg("{\"mobile\":true}")).isNull("problem"));
        assertEquals(Arrays.asList(FakeLinux.SET_UP), linux.asked());
    }

    @Test
    public void whereLinuxIsSeen_isLeftForItsSession_whileTheTextsAreOn() throws Exception {
        PhoneLink.shownOn(app, true);
        assertEquals("nobody asks for it yet", "", screen());
        ask("on", null);
        assertEquals("the window was there first", "phone", screen());
        PhoneLink.shownOn(app, false);
        assertEquals("computer", screen());
        PhoneLink.shownOn(app, null);
        assertEquals("", screen());
        PhoneLink.shownOn(app, true);
        assertEquals("phone", screen());
        ask("off", null);
        assertEquals("", screen());
        PhoneLink.shownOn(app, null);
        assertEquals("", screen());
    }

    /** What is left there once all that was put off until later is done. */
    private String screen() throws Exception {
        CountDownLatch done = new CountDownLatch(1);
        PhoneLink.later(done::countDown);
        assertTrue(done.await(60, TimeUnit.SECONDS));
        return LinkFiles.of(app).read(LinkFiles.SCREEN);
    }

    @Test
    public void whatCannotBeDone_isSaid_andNothingIsThrown() throws Exception {
        assertEquals("off", ask("open", arg("{\"what\":\"messages\"}")).getString("error"));
        assertEquals("unsupported", ask("open", arg("{\"what\":\"calls\"}")).getString("error"));
        assertEquals("unsupported", ask("format", null).getString("error"));
        for (String rubbish : new String[]{"%%%", arg("not json"), arg("[1]"), new String(new char[9000]).replace('\0', 'A')}) {
            JSONObject said = ask("open", rubbish);
            assertFalse(rubbish, said.getBoolean("ok"));
            assertEquals("failed", said.getString("error"));
        }
    }
}
