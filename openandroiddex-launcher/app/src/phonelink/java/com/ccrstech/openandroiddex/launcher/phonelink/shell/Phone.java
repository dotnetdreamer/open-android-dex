package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import android.content.Context;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.content.res.Resources;
import android.provider.Telephony;
import android.text.format.DateFormat;

import java.util.Locale;

/**
 * What the phone is set to: its language, its clock, its time zone, the app its
 * texts are in. Read anew each time, since a process learns these things once,
 * when it starts, and the helper runs for weeks.
 */
final class Phone {

    private final Context ctx;
    private final Store store;
    private String app, appName;

    Phone(Context ctx, Store store) {
        this.ctx = ctx;
        this.store = store;
    }

    static String zone() {
        String id = property("persist.sys.timezone");
        return id.isEmpty() ? java.util.TimeZone.getDefault().getID() : id;
    }

    /** This process speaks the phone's language from now on: the kinds of numbers ("Mobile") and the order of names come from it. */
    static Locale speak() {
        String tag = property("persist.sys.locale");
        Locale l = tag.isEmpty() ? Locale.getDefault() : Locale.forLanguageTag(tag);
        if (!l.equals(Locale.getDefault())) Locale.setDefault(l);
        Resources r = Resources.getSystem();
        Configuration c = new Configuration(r.getConfiguration());
        if (!l.equals(c.getLocales().get(0))) {
            c.setLocale(l);
            r.updateConfiguration(c, r.getDisplayMetrics());
        }
        return l;
    }

    /** As the phone writes its clock: the person's choice, else what their country does. */
    boolean clock24(Locale l) {
        String s = store.setting("system", "time_12_24");
        return s != null ? s.equals("24") : !DateFormat.getBestDateTimePattern(l, "jm").contains("a");
    }

    /** The name of the app the phone's texts are in ("Messages"), for "answer it there"; null when Android does not say. */
    synchronized String smsApp() {
        String pkg = null;
        try {
            pkg = Telephony.Sms.getDefaultSmsPackage(ctx);
        } catch (RuntimeException e) {
            // Its setting says it as well.
        }
        if (pkg == null) pkg = store.setting("secure", "sms_default_application");
        if (pkg == null || pkg.isEmpty()) return null;
        if (!pkg.equals(app)) {
            try {
                PackageManager pm = ctx.getPackageManager();
                appName = String.valueOf(pm.getApplicationLabel(pm.getApplicationInfo(pkg, 0)));
                app = pkg;
            } catch (PackageManager.NameNotFoundException | RuntimeException e) {
                return null;
            }
        }
        return appName;
    }

    /** Whether the shell may do this on this phone: makers take some of it away. */
    boolean may(String permission) {
        try {
            return ctx.getPackageManager().checkPermission("android.permission." + permission, ShellContext.SHELL) == PackageManager.PERMISSION_GRANTED;
        } catch (RuntimeException e) {
            // Tried anyway: a refusal then is said with the question it belongs to.
            return true;
        }
    }

    private static String property(String name) {
        try {
            return String.valueOf(Refl.callStatic(Refl.cls("android.os.SystemProperties"), "get", new Class<?>[]{String.class}, name));
        } catch (Exception e) {
            return "";
        }
    }
}
