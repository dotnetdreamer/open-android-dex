package com.ccrstech.openandroiddex.wmd;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.os.Handler;
import android.os.Looper;
import android.os.PersistableBundle;

import java.lang.reflect.Constructor;

/**
 * Whether what is on the phone's clipboard carries Android's mark for a text
 * that nobody should see: "private", "open", or "none" with nothing there.
 * Never the text itself. Run beside the dex by test/phone-screen-test.mjs.
 */
public final class ClipMark {

    public static void main(String[] args) throws Exception {
        Looper.prepareMainLooper();
        Constructor<ClipboardManager> make = ClipboardManager.class.getDeclaredConstructor(Context.class, Handler.class);
        make.setAccessible(true);
        ClipData clip = make.newInstance(PhoneContext.get(), new Handler(Looper.getMainLooper())).getPrimaryClip();
        PersistableBundle said = clip == null ? null : clip.getDescription().getExtras();
        System.out.println(clip == null ? "none" : said != null && said.getBoolean("android.content.extra.IS_SENSITIVE") ? "private" : "open");
        System.exit(0);
    }
}
