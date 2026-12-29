package com.ccrstech.openandroiddex.launcher.phonelink;

import android.content.Context;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;

import com.ccrstech.openandroiddex.launcher.PhoneLinkHost;

/**
 * While a setup of Linux fetches hundreds of megabytes: the moment the phone goes
 * from Wi-Fi to mobile data ({@link LinkSetup#leftWifi}). Android tells it at once,
 * where a look now and then would be some hundred megabytes late.
 */
final class LinkMeter {

    private static ConnectivityManager.NetworkCallback told;

    private LinkMeter() {
    }

    /** {@code fetching}: the thread the run has begun on. */
    static synchronized void watch(Context ctx, Thread fetching) {
        end(ctx);
        ConnectivityManager net = ctx.getSystemService(ConnectivityManager.class);
        if (net == null || !LinkFiles.of(ctx).on()) return;
        ConnectivityManager.NetworkCallback c = new ConnectivityManager.NetworkCallback() {
            @Override
            public void onCapabilitiesChanged(Network n, NetworkCapabilities now) {
                if (now.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)) return;
                PhoneLink.later(() -> new LinkSetup(ctx).leftWifi(fetching));
            }
        };
        try {
            net.registerDefaultNetworkCallback(c);
            told = c;
        } catch (RuntimeException e) {
            // Android keeps a count of these for each app. The setup's next run looks again.
            PhoneLinkHost.warn("the phone's network cannot be watched", e);
        }
    }

    static synchronized void end(Context ctx) {
        ConnectivityManager net = ctx.getSystemService(ConnectivityManager.class);
        if (told != null && net != null) net.unregisterNetworkCallback(told);
        told = null;
    }
}
