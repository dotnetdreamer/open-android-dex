package com.ccrstech.openandroiddex.launcher.phonelink;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.os.Build;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.util.ReflectionHelpers;

import java.io.IOException;
import java.io.InputStream;
import java.util.Arrays;

/**
 * The programs the app really carries. They are built elsewhere (openandroiddex-linux/phone)
 * and copied into the app's assets, so one that was forgotten, or that is for the
 * other processor, would only be missed on a phone.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34)
public class CarriedProgramsTest {

    /** The number a program has in its file for the processor it is made for (e_machine). */
    private static final int ARM = 183;
    private static final int INTEL = 62;

    private static byte[] head(String path) throws IOException {
        try (InputStream in = RuntimeEnvironment.getApplication().getAssets().open(path)) {
            byte[] head = new byte[20];
            int n = 0;
            for (int got; n < head.length && (got = in.read(head, n, head.length - n)) > 0; ) n += got;
            assertEquals(path, head.length, n);
            return head;
        }
    }

    @Test
    public void bothPrograms_forBothProcessors() throws Exception {
        for (String name : new String[]{"oadx-phone", "oadx-stage"}) {
            for (int processor : new int[]{ARM, INTEL}) {
                String path = "phonelink/bin/" + (processor == ARM ? "aarch64/" : "x86_64/") + name;
                byte[] head = head(path);
                assertArrayEquals(path + " is no program", new byte[]{0x7f, 'E', 'L', 'F', 2, 1}, Arrays.copyOf(head, 6));
                assertEquals(path + " is for another processor", processor, (head[18] & 0xff) | (head[19] & 0xff) << 8);
            }
        }
    }

    @Test
    public void aPhoneFindsItsOwn_andAVersion() {
        LinkGuest guest = new LinkGuest(RuntimeEnvironment.getApplication());
        for (String processor : new String[]{"arm64-v8a", "x86_64"}) {
            ReflectionHelpers.setStaticField(Build.class, "SUPPORTED_ABIS", new String[]{processor});
            assertTrue(processor, guest.fits());
        }
        ReflectionHelpers.setStaticField(Build.class, "SUPPORTED_ABIS", new String[]{"armeabi-v7a"});
        assertFalse("there are none for a 32-bit phone", guest.fits());
        assertFalse(guest.version().isEmpty());
    }
}
