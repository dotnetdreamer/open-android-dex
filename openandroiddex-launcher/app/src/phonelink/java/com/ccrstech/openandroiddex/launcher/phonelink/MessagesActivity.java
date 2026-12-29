package com.ccrstech.openandroiddex.launcher.phonelink;

import android.app.Activity;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.os.Bundle;

import com.ccrstech.openandroiddex.launcher.PhoneLinkHost;

/**
 * Messages in the PHONE's own list of apps, beside its Android apps and with the Linux mark
 * on its icon: no computer is needed to open it. It draws nothing itself. It opens the
 * window that shows the phone's Linux, on the phone's own screen, with Messages in front.
 *
 * <p>Linux has one such window and not one for each icon, so this is an activity that starts
 * it and is gone again, for all the reasons LinuxAppActivity gives.
 *
 * <p><b>The icon is there while Messages is.</b> The manifest declares it switched off. It is
 * switched on when Messages has been put into Linux, and off when it is taken out again or the
 * texts are turned off ({@link #inLine}). Android takes such an icon off the phone's home
 * screen as well.
 */
public final class MessagesActivity extends Activity {

    /** What the phone says when Linux cannot be opened is in the language chosen for this app. */
    @Override
    protected void attachBaseContext(Context base) {
        super.attachBaseContext(PhoneLinkHost.inItsLanguage(base));
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        open();
    }

    /** singleTask: tapped once more while this one is still on its way out. */
    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        open();
    }

    private void open() {
        PhoneLink.screenAppWanted(this);
        PhoneLinkHost.showLinux(this);
        finish();
    }

    /**
     * The icon in the phone's list of apps, or out of it ({@code LinkSetup#icon} knows when). Asked
     * whenever that may have changed; where it has not, nothing is done, so that no launcher reads
     * its list of apps again for it.
     */
    static void inLine(Context ctx, boolean there) {
        try {
            PackageManager pm = ctx.getPackageManager();
            ComponentName icon = new ComponentName(ctx, MessagesActivity.class);
            // Not switched off but as the manifest has it, which is off.
            int wanted = there ? PackageManager.COMPONENT_ENABLED_STATE_ENABLED : PackageManager.COMPONENT_ENABLED_STATE_DEFAULT;
            if (pm.getComponentEnabledSetting(icon) == wanted) return;
            // The app runs on: without the flag Android ends it, and Linux with it.
            pm.setComponentEnabledSetting(icon, wanted, PackageManager.DONT_KILL_APP);
            PhoneLinkHost.step("Messages is " + (there ? "in" : "no longer in") + " the phone's list of apps");
        } catch (RuntimeException e) {
            PhoneLinkHost.warn("the icon of Messages on the phone", e);
        }
    }
}
