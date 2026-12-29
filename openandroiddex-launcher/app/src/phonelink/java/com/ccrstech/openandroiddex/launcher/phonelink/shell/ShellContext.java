package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import android.annotation.TargetApi;
import android.app.Application;
import android.content.AttributionSource;
import android.content.ContentResolver;
import android.content.Context;
import android.content.ContextWrapper;
import android.content.pm.ApplicationInfo;
import android.os.Build;
import android.os.Process;

/**
 * A Context for the helper, which is no app: started with app_process, it has
 * no Application and no ActivityThread, and Android's own classes for texts,
 * SIMs and changes want a Context. So a bare ActivityThread is made the
 * current one, and its system context is wrapped to carry the shell's name:
 * every service checks that the package a call names belongs to the caller's
 * uid, and com.android.shell is uid 2000's (openandroiddex-wmd's PhoneContext
 * does the same for the app windows; this has what texts need of it).
 */
final class ShellContext extends ContextWrapper {

    static final String SHELL = "com.android.shell";

    private static ShellContext instance;
    private ContentResolver resolver;
    private Object telephonyRegistry;

    private ShellContext(Context base) {
        super(base);
    }

    /** Made once, on a thread with a looper: ActivityThread's own handler wants one. */
    static synchronized ShellContext get() throws Exception {
        if (instance == null) {
            Class<?> at = Refl.cls("android.app.ActivityThread");
            Object thread = Refl.make(at, new Class<?>[]{});
            Refl.set(at, null, "sCurrentActivityThread", thread);
            Refl.set(at, thread, "mSystemThread", true);
            ShellContext c = new ShellContext((Context) Refl.call(thread, "getSystemContext", new Class<?>[]{}));
            nameTheThread(at, thread, c);
            openTelephony();
            instance = c;
        }
        return instance;
    }

    /**
     * Whom the thread says it is: Android's SmsManager asks the current thread
     * for the caller's package, through its Application (Android 11 and later)
     * or through what it was bound to (Android 10).
     */
    private static void nameTheThread(Class<?> at, Object thread, Context c) throws Exception {
        Application app = new Application();
        Refl.call(app, "attach", new Class<?>[]{Context.class}, c);
        Refl.set(at, thread, "mInitialApplication", app);
        try {
            Class<?> data = Refl.cls("android.app.ActivityThread$AppBindData");
            Object bound = Refl.make(data, new Class<?>[]{});
            ApplicationInfo info = new ApplicationInfo();
            info.packageName = SHELL;
            Refl.set(data, bound, "appInfo", info);
            Refl.set(at, thread, "mBoundApplication", bound);
        } catch (Exception e) {
            if (Build.VERSION.SDK_INT < 30) throw e;
        }
    }

    /** From Android 11 on the telephony classes get their services through a door an app's start opens for them. */
    private static void openTelephony() throws Exception {
        if (Build.VERSION.SDK_INT < 30) return;
        Class<?> door = Refl.cls("android.telephony.TelephonyFrameworkInitializer");
        Class<?> manager = Refl.cls("android.os.TelephonyServiceManager");
        Refl.callStatic(door, "setTelephonyServiceManager", new Class<?>[]{manager}, Refl.make(manager, new Class<?>[]{}));
    }

    @Override
    public String getPackageName() {
        return SHELL;
    }

    @Override
    public String getOpPackageName() {
        return SHELL;
    }

    @Override
    public Context getApplicationContext() {
        return this;
    }

    /**
     * From Android 11 on changes of the SIMs are told by a class that signs
     * with the context it was made for. Android's own has the bare system's
     * name in it, which is not the shell's, and is refused. Kept: it knows
     * whom to stop telling.
     */
    @Override
    public synchronized Object getSystemService(String name) {
        if (!name.equals("telephony_registry") || Build.VERSION.SDK_INT < 30) return super.getSystemService(name);
        try {
            if (telephonyRegistry == null) {
                telephonyRegistry = Refl.make(Refl.cls("android.telephony.TelephonyRegistryManager"), new Class<?>[]{Context.class}, this);
            }
            return telephonyRegistry;
        } catch (Exception e) {
            return super.getSystemService(name);
        }
    }

    /** One that names the shell: the system context's names "android", which is not uid 2000's. */
    @Override
    public synchronized ContentResolver getContentResolver() {
        if (resolver == null) {
            try {
                Class<?> at = Refl.cls("android.app.ActivityThread");
                Object thread = Refl.callStatic(at, "currentActivityThread", new Class<?>[]{});
                resolver = (ContentResolver) Refl.make(Refl.cls("android.app.ContextImpl$ApplicationContentResolver"),
                        new Class<?>[]{Context.class, at}, this, thread);
            } catch (Exception e) {
                resolver = super.getContentResolver();
            }
        }
        return resolver;
    }

    /** Android 12 and later: who a call is from, carried with it. */
    @TargetApi(31)
    @Override
    public AttributionSource getAttributionSource() {
        return new AttributionSource.Builder(Process.myUid()).setPackageName(SHELL).build();
    }

    /** Android 14 and later: which device a call comes from. 0 is the phone itself. */
    @Override
    public int getDeviceId() {
        return 0;
    }
}
