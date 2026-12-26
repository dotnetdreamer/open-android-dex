package com.ccrstech.openandroiddex.wmd;

import android.view.InputEvent;

import java.lang.reflect.Field;

/**
 * The app server on a phone that keeps the shell from making input, as some
 * (Xiaomi's) do until a switch in their developer options is on. Its input
 * service is stood in for by one that refuses as theirs does, so that any phone
 * can be it, and nothing pressed here reaches the phone. Run beside the dex by
 * test/phone-screen-test.mjs.
 */
public final class BarredServer {

    /** The one call of the input service's that AppInput makes. */
    public static final class Refusing {
        public boolean injectInputEvent(InputEvent event, int mode) {
            throw new SecurityException("Injecting to another application requires INJECT_EVENTS permission");
        }
    }

    public static void main(String[] args) throws Exception {
        Field service = AppInput.class.getDeclaredField("inputManager");
        service.setAccessible(true);
        service.set(null, new Refusing());
        AppServer.main(args);
    }
}
