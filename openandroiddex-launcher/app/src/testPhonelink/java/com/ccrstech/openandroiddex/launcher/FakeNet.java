package com.ccrstech.openandroiddex.launcher;

import static org.robolectric.Shadows.shadowOf;

import android.content.Context;
import android.net.ConnectivityManager;
import android.net.LinkProperties;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.wifi.WifiInfo;
import android.provider.Settings;

import com.ccrstech.openandroiddex.launcher.phonelink.LinkPort;

import org.robolectric.shadows.ShadowNetworkCapabilities;
import org.robolectric.shadows.ShadowWifiInfo;

import java.io.Closeable;
import java.util.function.BooleanSupplier;

/** The networks a phone is on, and its Wireless debugging, for tests without either. */
public final class FakeNet implements Closeable {

    private final Context ctx;
    private final ConnectivityManager net;
    /** How often Android has put its question about a Wi-Fi onto the screen. */
    public volatile int questions;

    public FakeNet(Context ctx) {
        this.ctx = ctx;
        net = ctx.getSystemService(ConnectivityManager.class);
    }

    /** On this Wi-Fi and nothing else, with or without the internet behind it. */
    public void wifi(String name, boolean internet) {
        wifi(name, 5180, internet);
    }

    /** ...at the access point of it that has this channel, in MHz. */
    public void wifi(String name, int channel, boolean internet) {
        on(ConnectivityManager.TYPE_WIFI, NetworkCapabilities.TRANSPORT_WIFI, internet);
        LinkProperties p = new LinkProperties();
        p.setDomains(name);
        shadowOf(net).setLinkProperties(net.getActiveNetwork(), p);
        WifiInfo info = ShadowWifiInfo.newInstance();
        shadowOf(info).setFrequency(channel);
        shadowOf(net.getNetworkCapabilities(net.getActiveNetwork())).setTransportInfo(info);
    }

    /** A VPN as well, over that Wi-Fi, and ahead of it in Android's list. */
    public void vpn() {
        NetworkCapabilities c = ShadowNetworkCapabilities.newInstance();
        shadowOf(c).addTransportType(NetworkCapabilities.TRANSPORT_WIFI);
        shadowOf(c).addTransportType(NetworkCapabilities.TRANSPORT_VPN);
        shadowOf(net).setNetworkCapabilities(net.getAllNetworks()[0], c);
        if (net.getAllNetworks()[0].equals(net.getActiveNetwork())) throw new AssertionError("that is the Wi-Fi");
    }

    /** On mobile data, as Robolectric's own phone is. */
    public void mobileData() {
        on(ConnectivityManager.TYPE_MOBILE, NetworkCapabilities.TRANSPORT_CELLULAR, true);
    }

    private void on(int type, int transport, boolean internet) {
        // Both of the pretended phone's networks are there all the time; the other one is told to be nothing.
        for (Network n : net.getAllNetworks()) shadowOf(net).setNetworkCapabilities(n, ShadowNetworkCapabilities.newInstance());
        shadowOf(net).setActiveNetworkInfo(net.getNetworkInfo(type));
        NetworkCapabilities c = ShadowNetworkCapabilities.newInstance();
        shadowOf(c).addTransportType(transport);
        if (internet) {
            shadowOf(c).addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET);
            shadowOf(c).addCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED);
        }
        shadowOf(net).setNetworkCapabilities(net.getActiveNetwork(), c);
    }

    /**
     * Wireless debugging as Android up to 16 has it. Where it may not run, the switch goes
     * back at once and a question comes onto the screen. Where it may, somebody asks for its
     * port as the first step of a start, and {@code start} is what the rest of that does.
     */
    public void wirelessDebugging(BooleanSupplier allowed, Runnable start) {
        for (String name : new String[]{Settings.Global.DEVELOPMENT_SETTINGS_ENABLED, Settings.Global.ADB_ENABLED}) {
            Settings.Global.putInt(ctx.getContentResolver(), name, 1);
        }
        PhoneLinkHost.port = (c, ms) -> {
            if (!PhoneLinkHost.wirelessOn(ctx)) return 0;
            if (!allowed.getAsBoolean()) {
                questions++;
                Settings.Global.putInt(ctx.getContentResolver(), "adb_wifi_enabled", 0);
                return 0;
            }
            start.run();
            return 1;
        };
    }

    /** The real way to look for that port again. */
    @Override
    public void close() {
        PhoneLinkHost.port = LinkPort::find;
    }
}
