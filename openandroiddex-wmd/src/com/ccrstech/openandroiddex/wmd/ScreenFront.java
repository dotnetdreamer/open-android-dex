package com.ccrstech.openandroiddex.wmd;

import android.os.Handler;
import android.os.HandlerThread;

import java.util.concurrent.atomic.AtomicBoolean;

/**
 * Which app the phone's own screen shows, told to the computer
 * (doc/phone-screen.md, "Game controls"): the controls a person has set up
 * belong to one app, and rest while another is in front, or none is: at home,
 * among the recent apps, on the lock screen, under a question of Android's own.
 *
 * <p>Looked at whenever Android says that its tasks have changed, and now and
 * then besides ({@link AppScreen#watchTick}), for what it does not speak of: the
 * lock screen. On a thread of its own, since an app's name is read out of its
 * package the first time, which takes a slow phone a while, and that is just
 * when a game turns the screen and the picture has to be made anew.
 */
final class ScreenFront {

    /** Who is told. False: nobody heard it, and it is said again when it is asked for ({@link #again}). */
    interface Told {
        boolean front(String pkg, String label);
    }

    private static final String TASKS = "android.app.ITaskStackListener";
    /**
     * How soon the phone is looked at after a hint. What is seen then has to be
     * there still at the next look, as long after: one app goes, another comes,
     * and for a moment neither is there.
     */
    private static final long SOON_MS = 60;

    private final AppServer server;
    private final Told told;
    private final HandlerThread looking = new HandlerThread("app-screen-front");
    private final Handler looks;
    private final Runnable look = this::look;
    /** A look is on its way: a phone that changes all the time does not put it off. */
    private final AtomicBoolean asked = new AtomicBoolean();
    /** Android's word that its tasks have changed; null: it would not give it. */
    private Object listener;

    // on `looking`
    /** What the last look saw: a package, "" for no app, null before the first one. */
    private String seen;
    /** What the computer was told last; null: nothing yet, or it was away since. */
    private String said;

    ScreenFront(AppServer server, Told told) {
        this.server = server;
        this.told = told;
        looking.start();
        looks = new Handler(looking.getLooper());
    }

    /** Told from here on, and told anew: a computer that has come back knows nothing. */
    void again() {
        looks.post(() -> {
            if (listener == null) listen();
            seen = null;
            said = null;
            hint();
        });
    }

    /** Something may be in front that was not. From any thread, as often as one likes. */
    void hint() {
        if (asked.compareAndSet(false, true)) looks.postDelayed(look, SOON_MS);
    }

    void stop() {
        looks.post(() -> {
            if (listener != null) {
                try {
                    Refl.callSig(Wm.atm(), "unregisterTaskStackListener", new Class<?>[]{Refl.cls(TASKS)}, listener);
                } catch (Refl.WmError ignored) {
                    // it was never heard
                }
            }
            looking.quit();
        });
    }

    private void listen() {
        try {
            Object ears = PhoneScreen.Watch.listen(TASKS, this::hint);
            Refl.callSig(Wm.atm(), "registerTaskStackListener", new Class<?>[]{Refl.cls(TASKS)}, ears);
            listener = ears;
        } catch (Refl.WmError e) {
            AppServer.log("the phone does not say when another app comes to its front (" + e.getMessage() + "): it is looked at now and then");
        }
    }

    private void look() {
        asked.set(false);
        String now;
        try {
            now = now();
        } catch (Throwable t) {
            return; // Android will not say: what was said stands, and it is asked again soon
        }
        if (!now.equals(seen)) {
            seen = now;
            hint();
            return;
        }
        if (now.equals(said)) return;
        if (told.front(now, now.isEmpty() ? "" : server.catalog().label(now))) said = now;
    }

    /** The app in front, by its package; "" for none a person would have opened. */
    private String now() {
        if (!AppServer.phoneAwake() || PhoneScreen.locked()) return "";
        AppTasks.Task t = AppTasks.front(android.view.Display.DEFAULT_DISPLAY);
        // Android's own questions (may this app use the microphone?) lie in the app's task, and are nobody's game.
        return t == null || t.pkg.isEmpty() || server.catalog().component(t.pkg, null) == null ? "" : t.pkg;
    }
}
