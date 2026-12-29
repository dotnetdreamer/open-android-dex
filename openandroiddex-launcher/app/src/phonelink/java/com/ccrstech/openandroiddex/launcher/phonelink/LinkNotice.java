package com.ccrstech.openandroiddex.launcher.phonelink;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.provider.Settings;

import com.ccrstech.openandroiddex.launcher.PhoneLinkHost;
import com.ccrstech.openandroiddex.launcher.R;

import org.json.JSONException;
import org.json.JSONObject;

/**
 * One quiet line among the phone's notices when no text has been able to reach
 * Linux for hours: that it is so, and the one thing that helps. Messages says the
 * same on the Linux desktop, but the phone may lie at home with nobody looking at
 * that. The line goes as soon as the way is open again.
 */
final class LinkNotice {

    /** Besides the words of {@link LinkKeeper}: Linux should run and does not, or it runs without Messages in it. */
    static final String CLOSED = "closed";
    static final String ENDED = "ended";

    /** Most of what can be in the way passes by itself, a router that restarts for one. */
    private static final long QUIET_MS = 3 * 60 * 60_000L;
    private static final String CHANNEL = "phonelink";
    private static final int ID = 0x4c4b02;

    private LinkNotice() {
    }

    /**
     * A look now and then. {@code stands}: how the way to Linux is now; null when
     * nobody expects texts there. What has been said is not said again, also when a
     * person has wiped it away.
     */
    static void look(Context ctx, String stands) {
        if (stands == null || LinkKeeper.READY.equals(stands)) {
            gone(ctx);
            return;
        }
        LinkFiles files = LinkFiles.of(ctx);
        JSONObject silent = files.json(LinkFiles.SILENT);
        long now = System.currentTimeMillis(), since = silent.optLong("since");
        if (since == 0 || since > now) {
            remember(files, now, "");
            return;
        }
        int say = words(stands);
        String said = ctx.getResources().getResourceEntryName(say);
        if (now - since < QUIET_MS || said.equals(silent.optString("said"))) return;
        if (show(ctx, stands, say)) remember(files, since, said);
    }

    private static void remember(LinkFiles files, long since, String said) {
        try {
            files.write(LinkFiles.SILENT, new JSONObject().put("since", since).put("said", said).toString());
        } catch (JSONException never) {
            // a number and a name
        }
    }

    /** The app is back after a restart, or a forced stop. Both take an app's notices away, so what was said is said again. */
    static void back(Context ctx) {
        LinkFiles files = LinkFiles.of(ctx);
        long since = files.json(LinkFiles.SILENT).optLong("since");
        if (since != 0) remember(files, since, "");
    }

    /** Texts come through, or nobody wants them there any more. */
    static void gone(Context ctx) {
        LinkFiles files = LinkFiles.of(ctx);
        if (!files.has(LinkFiles.SILENT)) return;
        files.remove(LinkFiles.SILENT);
        NotificationManager nm = ctx.getSystemService(NotificationManager.class);
        if (nm != null) nm.cancel(ID);
    }

    private static int words(String stands) {
        switch (stands) {
            case LinkKeeper.WIFI: return R.string.pl_notice_wifi;
            case LinkKeeper.ASK: return R.string.pl_notice_ask;
            case LinkKeeper.DEV_OFF: return R.string.pl_notice_usb;
            case CLOSED: return R.string.pl_notice_linux;
            case ENDED: return R.string.pl_notice_messages;
            // Whatever the phone cannot do for itself, a computer does.
            default: return R.string.pl_notice_pc;
        }
    }

    private static PendingIntent tap(Context ctx, String stands) {
        int flags = PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT;
        if (LinkKeeper.ASK.equals(stands)) {
            return PendingIntent.getBroadcast(ctx, ID, new Intent(ctx, Again.class), flags);
        }
        Intent open = LinkKeeper.WIFI.equals(stands) ? new Intent(Settings.ACTION_WIFI_SETTINGS)
                : LinkKeeper.DEV_OFF.equals(stands) ? new Intent(Settings.ACTION_APPLICATION_DEVELOPMENT_SETTINGS)
                : PhoneLinkHost.linuxWindow(ctx);
        return PendingIntent.getActivity(ctx, ID, open.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), flags);
    }

    /** False when it cannot be seen: from Android 13 on the computer has to have allowed this app's notices. */
    private static boolean show(Context ctx, String stands, int words) {
        NotificationManager nm = ctx.getSystemService(NotificationManager.class);
        if (nm == null || !nm.areNotificationsEnabled()) return false;
        try {
            NotificationChannel ch = new NotificationChannel(CHANNEL, ctx.getString(R.string.pl_notice_channel),
                    NotificationManager.IMPORTANCE_LOW);
            ch.setShowBadge(false);
            nm.createNotificationChannel(ch);
            String text = ctx.getString(words);
            nm.notify(ID, new Notification.Builder(ctx, CHANNEL)
                    .setSmallIcon(android.R.drawable.stat_notify_chat)
                    .setContentTitle(ctx.getString(R.string.pl_notice_title))
                    .setContentText(text)
                    .setStyle(new Notification.BigTextStyle().bigText(text))
                    .setContentIntent(tap(ctx, stands))
                    .setAutoCancel(true)
                    .build());
            PhoneLinkHost.step("no text has reached Linux for hours: the phone says so (" + stands + ")");
            return true;
        } catch (RuntimeException e) {
            PhoneLinkHost.warn("the notice about the texts", e);
            return false;
        }
    }

    /** Tapped where Android asks a person first: that person is there now, so the question comes onto the screen. */
    public static final class Again extends BroadcastReceiver {
        @Override
        public void onReceive(Context ctx, Intent intent) {
            LinkSession.retry();
        }
    }
}
