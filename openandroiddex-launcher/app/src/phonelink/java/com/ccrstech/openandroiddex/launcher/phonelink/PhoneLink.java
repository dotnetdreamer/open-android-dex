package com.ccrstech.openandroiddex.launcher.phonelink;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.os.Handler;
import android.os.Looper;

import com.ccrstech.openandroiddex.launcher.PhoneLinkHost;

import org.json.JSONException;
import org.json.JSONObject;

import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * The phone's text messages in the phone's own Linux: what the rest of the
 * launcher sees of it.
 *
 * <p>The person switches it on from the computer, once ({@link PhoneLinkProvider}).
 * From then on the phone goes on alone: it sets Linux up if there was none ({@link
 * LinkSetup}), keeps our program in it ({@link LinkGuest}), and lets that program
 * reach the texts while Linux runs ({@link LinkSession}) through a helper that runs
 * as Android's shell and may read and send them. Nobody has to give this app, or
 * Linux, a right to the texts.
 *
 * <p>The methods here are called by their names, by {@code PhoneLinkHook}: the
 * classes that call it are LinuxOnDroid's too, which has none of this.
 */
public final class PhoneLink {

    /** What may take longer than its caller has: one thing after the other. */
    private static final ExecutorService LATER = Executors.newSingleThreadExecutor(r -> {
        Thread t = new Thread(r, "phone-link-later");
        t.setDaemon(true);
        return t;
    });
    private static final AtomicBoolean GOING_ON = new AtomicBoolean();
    private static final long RECEIVER_MS = 8_000;
    /** What Linux's window said last. Its process is the one the switch is pressed in, too. */
    private static volatile String screen;

    private PhoneLink() {
    }

    // ── called by PhoneLinkHook ──

    public static void sessionStarting(Context ctx, String display) {
        LinkSession.of(ctx).starting(display);
    }

    public static void sessionEnded(Context ctx, String display, boolean asked) {
        LinkSession.of(ctx).ended(display, asked);
    }

    /** A run of the setup is about to begin on this thread. */
    public static boolean setupWaits(Context ctx) {
        if (new LinkSetup(ctx).waits()) return true;
        LinkMeter.watch(ctx, Thread.currentThread());
        return false;
    }

    public static void setupEnded(Context ctx) {
        LinkMeter.end(ctx);
        new LinkSetup(ctx).ended();
    }

    /** All of Linux is still there, and goes when this is done. */
    public static void removing(Context ctx) {
        new LinkSetup(ctx).removing();
    }

    public static void removed(Context ctx) {
        new LinkSetup(ctx).removed();
    }

    public static boolean sticky(Context ctx) {
        return new LinkSetup(ctx).sticky();
    }

    /** Linux is to run on when nothing of it is on the screen: its program waits for texts. */
    public static boolean unattended(Context ctx) {
        return new LinkSetup(ctx).unattended();
    }

    /**
     * Linux's window shows the desktop on the phone's own screen, where a program has
     * to draw everything larger to be read at all, or on another one. null: it no
     * longer does.
     */
    public static void shownOn(Context ctx, Boolean phone) {
        screen = phone == null ? null : phone ? "phone" : "computer";
        tellScreen(ctx.getApplicationContext());
    }

    /**
     * {@code receiver}: null, or what holds Android back from ending a receiver's
     * process, and its leave to start a service with it, until this is done. Android
     * waits ten seconds for that, so it is let go of before.
     */
    public static void resume(Context ctx, String why, BroadcastReceiver.PendingResult receiver) {
        Context app = ctx.getApplicationContext();
        if (receiver == null) {
            later(() -> new LinkSetup(app).resume(why));
            return;
        }
        AtomicBoolean told = new AtomicBoolean();
        Runnable done = () -> {
            if (told.compareAndSet(false, true)) receiver.finish();
        };
        new Handler(Looper.getMainLooper()).postDelayed(done, RECEIVER_MS);
        // Not behind whatever else waits its turn.
        Thread t = new Thread(() -> {
            try {
                new LinkSetup(app).resume(why);
            } catch (RuntimeException e) {
                PhoneLinkHost.warn("the texts after " + why, e);
            } finally {
                done.run();
            }
        }, "phone-link-resume");
        t.start();
    }

    /** Messages is what a small Linux has on its screen, and with the texts off it is not in there. */
    public static boolean screenEmpty(Context ctx) {
        return !LinkFiles.of(ctx).on();
    }

    /** Messages, by its name in Linux's menu, for the lists of apps on the phone and on the computer. null with the texts off. */
    public static String screenApp(Context ctx) {
        return screenEmpty(ctx) ? null : LinkGuest.ENTRY.substring(0, LinkGuest.ENTRY.lastIndexOf('.'));
    }

    /** Somebody opens Messages on the phone. The window that shows Linux is the caller's, and starts it if need be. */
    public static void screenAppWanted(Context ctx) {
        Context app = ctx.getApplicationContext();
        later(() -> new LinkSetup(app).wanted());
    }

    /** Nobody has closed Linux: it is on its way, or the phone's next look brings it back. */
    public static boolean comesUp(Context ctx) {
        return new LinkSetup(ctx).comesUp();
    }

    public static void describe(Context ctx, JSONObject out) throws JSONException {
        boolean on = LinkFiles.of(ctx).on();
        // The computer takes the app's rights to the phone's settings back when it
        // leaves, except while they are needed: the texts need them to start the helper,
        // and after "off" to put back what that had switched on.
        out.put("texts", on || new LinkSetup(ctx).left());
        if (on) out.put("slowdownOurs", true);
    }

    // ── for the classes beside this one ──

    /** Left where ":linux" finds it, which tells our program ({@link LinkSession}); only while the texts are on. */
    static void tellScreen(Context ctx) {
        later(() -> {
            LinkFiles files = LinkFiles.of(ctx);
            String now = screen;
            if (now == null || !files.on()) files.remove(LinkFiles.SCREEN);
            else if (!now.equals(files.read(LinkFiles.SCREEN))) files.write(LinkFiles.SCREEN, now);
        });
    }

    /** The next step of whatever is not finished, on a thread of its own; never two at a time. */
    static void goOnLater(Context ctx) {
        if (!GOING_ON.compareAndSet(false, true)) return;
        later(() -> {
            try {
                LinkSetup setup = new LinkSetup(ctx);
                setup.goOn(false);
                setup.back(LinkSetup.MISSED);
                setup.takeLinuxOff();
            } finally {
                GOING_ON.set(false);
            }
        });
    }

    static void later(Runnable job) {
        LATER.execute(() -> {
            try {
                job.run();
            } catch (RuntimeException e) {
                // On a thread where it would end the app.
                PhoneLinkHost.warn("a step of the texts", e);
            }
        });
    }
}
