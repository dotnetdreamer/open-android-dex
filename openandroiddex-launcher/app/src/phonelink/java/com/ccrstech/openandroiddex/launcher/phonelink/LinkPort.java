package com.ccrstech.openandroiddex.launcher.phonelink;

import android.content.Context;
import android.net.nsd.NsdManager;
import android.net.nsd.NsdServiceInfo;

import com.ccrstech.openandroiddex.launcher.PhoneLinkHost;

import java.io.IOException;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.NetworkInterface;
import java.net.Socket;
import java.net.SocketException;
import java.util.Collections;
import java.util.HashSet;
import java.util.Set;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;

/**
 * Where Wireless debugging listens on this phone. The port is another one each time
 * it is switched on, and Android tells it to the network only, for computers. So
 * the phone looks there for itself.
 *
 * <p>What it finds may be old. Some phones go on naming the ports of before for as
 * long as they run, and give the new one a "(2)", a "(3)" behind its name: on such
 * a phone the first one found is hardly ever the right one. So each is tried from
 * inside the phone, and only one where somebody listens counts.
 */
public final class LinkPort {

    private static final String SERVICE = "_adb-tls-connect._tcp";
    /** Nothing more shows up for this long: asked anew, for what was told since. */
    private static final long QUIET_MS = 1_500;
    private static final long RESOLVE_MS = 2_000;
    private static final int KNOCK_MS = 500;

    private LinkPort() {
    }

    /** 0 when there is none within {@code ms}. Never on the main thread. */
    public static int find(Context ctx, long ms) {
        NsdManager nsd = ctx.getSystemService(NsdManager.class);
        long until = System.currentTimeMillis() + ms;
        try {
            for (long left; nsd != null && (left = until - System.currentTimeMillis()) > 0; ) {
                int port = look(nsd, left);
                if (port > 0) return port;
            }
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        } catch (RuntimeException e) {
            PhoneLinkHost.warn("looking for Wireless debugging on this phone", e);
        }
        return 0;
    }

    private static int look(NsdManager nsd, long ms) throws InterruptedException {
        long until = System.currentTimeMillis() + ms;
        Set<String> mine = ownAddresses();
        Found found = new Found();
        nsd.discoverServices(SERVICE, NsdManager.PROTOCOL_DNS_SD, found);
        try {
            NsdServiceInfo one;
            while ((one = found.names.poll(Math.min(QUIET_MS, Math.max(0, until - System.currentTimeMillis())), TimeUnit.MILLISECONDS)) != null) {
                NsdServiceInfo whole = resolve(nsd, one);
                if (whole != null && isOurs(whole, mine) && listens(whole.getPort())) return whole.getPort();
            }
        } finally {
            try {
                nsd.stopServiceDiscovery(found);
            } catch (RuntimeException neverBegan) {
                // nothing to stop
            }
        }
        return 0;
    }

    private static final class Found implements NsdManager.DiscoveryListener {
        final BlockingQueue<NsdServiceInfo> names = new LinkedBlockingQueue<>();

        @Override
        public void onServiceFound(NsdServiceInfo info) {
            names.add(info);
        }

        @Override
        public void onServiceLost(NsdServiceInfo info) {
        }

        @Override
        public void onDiscoveryStarted(String type) {
        }

        @Override
        public void onDiscoveryStopped(String type) {
        }

        @Override
        public void onStartDiscoveryFailed(String type, int error) {
            PhoneLinkHost.warn("Android does not look for Wireless debugging: error " + error);
        }

        @Override
        public void onStopDiscoveryFailed(String type, int error) {
        }
    }

    /** With its address and port; null when nobody tells them in time. */
    @SuppressWarnings("deprecation") // what takes its place is Android 14's
    private static NsdServiceInfo resolve(NsdManager nsd, NsdServiceInfo name) throws InterruptedException {
        CountDownLatch done = new CountDownLatch(1);
        NsdServiceInfo[] got = new NsdServiceInfo[1];
        nsd.resolveService(name, new NsdManager.ResolveListener() {
            @Override
            public void onServiceResolved(NsdServiceInfo info) {
                got[0] = info;
                done.countDown();
            }

            @Override
            public void onResolveFailed(NsdServiceInfo info, int error) {
                done.countDown();
            }
        });
        done.await(RESOLVE_MS, TimeUnit.MILLISECONDS);
        return got[0];
    }

    /** Other phones on this Wi-Fi may have theirs on as well. */
    @SuppressWarnings("deprecation")
    private static boolean isOurs(NsdServiceInfo info, Set<String> mine) {
        InetAddress host = info.getHost();
        return host != null && info.getPort() > 0 && (host.isLoopbackAddress() || mine.contains(plain(host)));
    }

    private static Set<String> ownAddresses() {
        Set<String> all = new HashSet<>();
        try {
            for (NetworkInterface n : Collections.list(NetworkInterface.getNetworkInterfaces())) {
                for (InetAddress a : Collections.list(n.getInetAddresses())) all.add(plain(a));
            }
        } catch (SocketException e) {
            PhoneLinkHost.warn("the phone's own addresses: " + e.getMessage());
        }
        return all;
    }

    /** Without the name of the network card, which stands behind some of them after a "%". */
    private static String plain(InetAddress a) {
        return String.valueOf(a.getHostAddress()).split("%", 2)[0];
    }

    /** Somebody answers at this port of the phone. */
    static boolean listens(int port) {
        try (Socket s = new Socket()) {
            s.connect(new InetSocketAddress(InetAddress.getLoopbackAddress(), port), KNOCK_MS);
            return true;
        } catch (IOException nobody) {
            return false;
        }
    }
}
