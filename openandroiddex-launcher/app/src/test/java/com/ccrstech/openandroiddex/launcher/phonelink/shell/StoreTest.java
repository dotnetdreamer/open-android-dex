package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertThrows;

import android.net.Uri;
import android.os.Bundle;
import android.os.DeadObjectException;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

import java.io.IOException;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/** A provider whose process goes with its answer: whether it has done what it was asked for, nobody can say. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 35)
public class StoreTest {

    private final Uri text = Uri.parse("content://sms/5");
    private final Store store = new Store(null);
    private final Provider first = new Provider(true), second = new Provider(false);
    private final List<String> went = new ArrayList<>();

    /** One of Android's providers, as this process sees it. */
    public static final class Provider {
        private final boolean goes;
        private int asked;

        private Provider(boolean goes) {
            this.goes = goes;
        }

        @SuppressWarnings("unused")
        public int delete(String who, Uri uri, Bundle how) throws DeadObjectException {
            asked++;
            if (goes) throw new DeadObjectException();
            return 1;
        }
    }

    private static Object held(Provider p) throws Exception {
        Class<?> c = Refl.cls(Store.class.getName() + "$Held");
        Object h = Refl.make(c, new Class<?>[]{});
        Refl.set(c, h, "provider", p);
        return h;
    }

    /** Android starts the process again for whoever asks next. */
    @Before
    public void aPhone() throws Exception {
        Object after = held(second);
        Map<String, Object> held = new HashMap<>() {
            @Override
            public boolean remove(Object authority, Object h) {
                boolean was = super.remove(authority, h);
                if (was) put((String) authority, after);
                return was;
            }
        };
        held.put("sms", held(first));
        Refl.set(Store.class, store, "held", held);
        store.whenOneGoes(went::add);
    }

    @Test
    public void askedOnceMoreOfTheOneAfterIt() throws Exception {
        assertEquals(1, store.delete(text, "date=7", null));
        assertEquals(1, first.asked);
        assertEquals(1, second.asked);
        assertEquals(List.of("sms"), went);
    }

    /** The one after it may have something else under the same id. */
    @Test
    public void aDeleteByTheIdAloneIsNotAskedAgain() throws Exception {
        assertThrows(IOException.class, () -> store.deleteOnce(text));
        assertEquals(1, first.asked);
        assertEquals(0, second.asked);
        assertEquals(List.of("sms"), went);
        assertEquals(1, store.deleteOnce(text));
        assertEquals(1, second.asked);
    }
}
