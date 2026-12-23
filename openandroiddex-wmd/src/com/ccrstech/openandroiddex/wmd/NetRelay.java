package com.ccrstech.openandroiddex.wmd;

import android.content.Context;
import android.net.ConnectivityManager;
import android.net.Credentials;
import android.net.LocalServerSocket;
import android.net.LocalSocket;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.os.BatteryManager;
import android.os.Build;
import android.os.IBinder;
import android.os.Looper;
import android.os.PowerManager;
import android.os.SystemClock;
import android.telephony.SignalStrength;
import android.telephony.TelephonyManager;

import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.net.HttpURLConnection;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * The phone's half of the computer's Internet tab (doc/phone-internet.md): the
 * computer's connections, made again from the phone.
 *
 * <p>Run by {@code app_process} as the shell, a plain process on the phone, so
 * a connection it opens goes out the way the phone's own apps' do: over mobile
 * data or Wi-Fi, through the phone's VPN when one is on, and to the carrier it
 * looks like the phone's own traffic, because it is.
 *
 * <p>It listens on an abstract socket named afresh for every run and asks the
 * kernel who each connection is (SO_PEERCRED): the shell, which adbd is, or
 * root. The computer reaches it through the adb server's own protocol
 * ({@code host:transport:<serial>}, then {@code localabstract:<name>}), so
 * nothing listens on the phone's network or on the computer's.
 *
 * <p>Each connection starts with one line from the computer:
 * <ul>
 *   <li>{@code C <host> <port>}: connect there. The answer is
 *       {@code OK <ms>} and then the bytes both ways, or {@code ER <why>}.</li>
 *   <li>{@code S}: how the phone is online, one line of JSON.</li>
 *   <li>{@code D <bytes>} and {@code U <bytes>}: the speed test's download
 *       and upload, made by the phone and timed by the computer.</li>
 * </ul>
 *
 * <p>It ends when its standard input does: the computer closing the adb shell
 * that started it, or the cable going with no other way to the phone. Nothing
 * is left running on the phone.
 */
public final class NetRelay {

    private static final int SHELL_UID = 2000;
    private static final int ROOT_UID = 0;
    /** The whole connect, every address of a name tried in turn. */
    private static final int CONNECT_BUDGET_MS = 12_000;
    /** One address of several: a dead IPv6 route must not eat the budget. */
    private static final int CONNECT_PER_ADDRESS_MS = 6_000;
    private static final int BUFFER = 64 * 1024;
    private static final int MAX_LINE = 1024;
    /** How long the phone stays awake for the computer once nothing is open. */
    private static final long AWAKE_AFTER_IDLE_MS = 60_000;
    /** The speed test's endpoints: Cloudflare's, which any size up to this answers. */
    private static final String SPEED_DOWN = "https://speed.cloudflare.com/__down?bytes=";
    private static final String SPEED_UP = "https://speed.cloudflare.com/__up";
    private static final long MAX_SPEED_BYTES = 100_000_000L;

    private static final AtomicInteger OPEN = new AtomicInteger();
    private static final CountDownLatch CONTEXT_READY = new CountDownLatch(1);
    private static volatile Context context;

    private NetRelay() {
    }

    public static void main(String[] args) {
        try {
            if (args.length < 1) {
                System.out.println("usage: NetRelay socket-name");
                System.exit(2);
            }
            // The framework's managers make Handlers, which want a looper on the
            // thread that makes the context (PhoneContext): this one.
            Looper.prepareMainLooper();
            LocalServerSocket server = new LocalServerSocket(args[0]);
            Thread accept = new Thread(() -> acceptLoop(server), "net-accept");
            accept.setDaemon(true);
            accept.start();
            watchStdin();
            say("net ready on @" + args[0] + " (Android " + Build.VERSION.RELEASE + ", API " + Build.VERSION.SDK_INT + ")");
            // After the ready line: the status is extra, the connections are the point.
            try {
                context = PhoneContext.get();
            } catch (Throwable t) {
                say("net: no Context (" + t + "), the phone's network details stay unknown");
            } finally {
                CONTEXT_READY.countDown();
            }
            keepAwakeWhileBusy();
            Looper.loop();
        } catch (Throwable t) {
            System.out.println("ERROR: the phone's internet relay could not start: " + t);
            t.printStackTrace(System.out);
            System.out.flush();
            System.exit(1);
        }
    }

    static void say(String line) {
        System.out.println("INFO: " + line);
        System.out.flush();
    }

    /**
     * A phone whose screen is off may stop its processor between packets, and a
     * download to the computer then stalls until something wakes the phone. While
     * connections are open the relay holds a partial wake lock (the screen still
     * goes off), let go a minute after the last one closed.
     */
    private static void keepAwakeWhileBusy() {
        Context ctx = context;
        if (ctx == null) return;
        PowerManager.WakeLock lock;
        try {
            PowerManager pm = (PowerManager) ctx.getSystemService(Context.POWER_SERVICE);
            lock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "openandroiddex:internet");
            lock.setReferenceCounted(false);
            // The lock names the system context's package ("android"), which the
            // power service may refuse from uid 2000: the shell's, as the others.
            try {
                Field pkg = PowerManager.WakeLock.class.getDeclaredField("mPackageName");
                pkg.setAccessible(true);
                pkg.set(lock, PhoneContext.SHELL_PACKAGE);
            } catch (Throwable ignored) {
                // an older or different WakeLock: try it as it is
            }
        } catch (Throwable t) {
            say("net: no wake lock (" + t + "), a phone with its screen off may slow the connection");
            return;
        }
        final PowerManager.WakeLock held = lock;
        Thread t = new Thread(() -> {
            long idleSince = 0;
            boolean said = false;
            while (true) {
                long now = SystemClock.uptimeMillis();
                try {
                    if (OPEN.get() > 0) {
                        idleSince = 0;
                        if (!held.isHeld()) held.acquire();
                    } else if (held.isHeld()) {
                        if (idleSince == 0) idleSince = now;
                        else if (now - idleSince >= AWAKE_AFTER_IDLE_MS) held.release();
                    }
                } catch (Throwable e) {
                    if (!said) {
                        said = true;
                        say("net: the wake lock failed (" + e + ")");
                    }
                }
                SystemClock.sleep(2_000);
            }
        }, "net-awake");
        t.setDaemon(true);
        t.start();
    }

    /** The computer is done with the relay when the adb shell that started it closes. */
    private static void watchStdin() {
        Thread t = new Thread(() -> {
            byte[] sink = new byte[256];
            try {
                while (System.in.read(sink) >= 0) {
                    // nothing is sent this way; reading only waits for the end
                }
            } catch (IOException ignored) {
            }
            say("net: the computer let go, stopping with " + OPEN.get() + " connection(s) open");
            System.exit(0);
        }, "net-stdin");
        t.setDaemon(true);
        t.start();
    }

    private static void acceptLoop(LocalServerSocket server) {
        while (true) {
            LocalSocket s;
            try {
                s = server.accept();
            } catch (IOException e) {
                say("net: accept: " + e);
                System.exit(1);
                return;
            }
            int uid;
            try {
                Credentials c = s.getPeerCredentials();
                uid = c.getUid();
            } catch (IOException e) {
                closeQuietly(s);
                continue;
            }
            if (uid != SHELL_UID && uid != ROOT_UID) {
                say("net: refused a connection from uid " + uid);
                closeQuietly(s);
                continue;
            }
            Thread t = new Thread(() -> serve(s), "net-conn");
            t.setDaemon(true);
            t.start();
        }
    }

    private static void serve(LocalSocket local) {
        Socket remote = null;
        try {
            InputStream in = local.getInputStream();
            OutputStream out = local.getOutputStream();
            String line = readLine(in);
            if (line == null) return;
            if (line.equals("S")) {
                out.write((status() + "\n").getBytes(StandardCharsets.UTF_8));
                out.flush();
                return;
            }
            if (line.startsWith("D ") || line.startsWith("U ")) {
                long n;
                try {
                    n = Long.parseLong(line.substring(2).trim());
                } catch (NumberFormatException e) {
                    n = -1;
                }
                if (n < 1 || n > MAX_SPEED_BYTES) {
                    answer(out, "ER the size is not valid");
                    return;
                }
                OPEN.incrementAndGet();
                try {
                    if (line.charAt(0) == 'D') speedDown(n, out);
                    else speedUp(n, in, out);
                } finally {
                    OPEN.decrementAndGet();
                }
                return;
            }
            if (!line.startsWith("C ")) {
                answer(out, "ER the computer asked for something this phone does not know");
                return;
            }
            String[] parts = line.split(" ");
            if (parts.length != 3) {
                answer(out, "ER the phone could not read the computer's request");
                return;
            }
            String host = parts[1];
            int port;
            try {
                port = Integer.parseInt(parts[2]);
            } catch (NumberFormatException e) {
                port = -1;
            }
            if (host.isEmpty() || host.length() > 255 || port < 1 || port > 65535) {
                answer(out, "ER the address is not valid");
                return;
            }
            long t0 = System.nanoTime();
            InetAddress[] addresses;
            try {
                addresses = InetAddress.getAllByName(host);
            } catch (IOException e) {
                answer(out, "ER the phone could not find " + host);
                return;
            }
            String connectError = null;
            for (InetAddress a : addresses) {
                // The phone's own loopback is not the internet: a server there is
                // the phone's business, not a website the computer asked for.
                if (a.isLoopbackAddress() || a.isAnyLocalAddress()) {
                    connectError = "the phone does not pass on connections to the phone's own addresses";
                    continue;
                }
                long left = CONNECT_BUDGET_MS - (System.nanoTime() - t0) / 1_000_000;
                if (left <= 0) break;
                Socket s = new Socket();
                try {
                    s.setTcpNoDelay(true);
                    s.setKeepAlive(true);
                    s.connect(new InetSocketAddress(a, port), (int) Math.min(left, CONNECT_PER_ADDRESS_MS));
                    remote = s;
                    break;
                } catch (IOException e) {
                    closeQuietly(s);
                    connectError = reason(e);
                }
            }
            if (remote == null) {
                answer(out, "ER " + (connectError == null ? "the phone could not reach " + host : connectError));
                return;
            }
            long ms = (System.nanoTime() - t0) / 1_000_000;
            answer(out, "OK " + ms);
            OPEN.incrementAndGet();
            try {
                pipe(local, remote);
            } finally {
                OPEN.decrementAndGet();
            }
        } catch (IOException e) {
            // the computer or the website went away
        } catch (Throwable t) {
            say("net: a connection failed: " + t);
        } finally {
            closeQuietly(remote);
            closeQuietly(local);
        }
    }

    // ── the speed test ──────────────────────────────────────────────────────

    /**
     * {@code D <bytes>}: the phone downloads that much from the speed test site
     * and passes every byte on as it lands, so the computer times the whole way:
     * the internet to the phone, and the phone to the computer.
     */
    private static void speedDown(long bytes, OutputStream out) throws IOException {
        HttpURLConnection c = null;
        boolean answered = false;
        try {
            c = (HttpURLConnection) new URL(SPEED_DOWN + bytes).openConnection();
            c.setConnectTimeout(10_000);
            c.setReadTimeout(15_000);
            c.setRequestProperty("User-Agent", "OpenAndroidDeX");
            int code = c.getResponseCode();
            if (code != 200) {
                answer(out, "ER the speed test site answered " + code);
                return;
            }
            answer(out, "OK");
            answered = true;
            copy(c.getInputStream(), out);
        } catch (IOException e) {
            // Once the bytes are flowing, the computer sees the end as a short count.
            if (!answered) answer(out, "ER " + reason(e));
        } finally {
            if (c != null) c.disconnect();
        }
    }

    /**
     * {@code U <bytes>}: the computer sends that much and the phone uploads each
     * piece to the speed test site as it arrives. The answer comes once the site
     * has the lot: {@code OK <ms>}, the time the upload took.
     */
    private static void speedUp(long bytes, InputStream in, OutputStream out) throws IOException {
        HttpURLConnection c = null;
        try {
            c = (HttpURLConnection) new URL(SPEED_UP).openConnection();
            c.setConnectTimeout(10_000);
            c.setReadTimeout(20_000);
            c.setDoOutput(true);
            c.setRequestMethod("POST");
            c.setFixedLengthStreamingMode(bytes);
            c.setRequestProperty("User-Agent", "OpenAndroidDeX");
            c.setRequestProperty("Content-Type", "application/octet-stream");
            answer(out, "GO");
            long t0 = System.nanoTime();
            OutputStream up = c.getOutputStream();
            byte[] buf = new byte[BUFFER];
            long left = bytes;
            while (left > 0) {
                int n = in.read(buf, 0, (int) Math.min(buf.length, left));
                if (n < 0) throw new IOException("the computer stopped sending");
                up.write(buf, 0, n);
                left -= n;
            }
            up.close();
            int code = c.getResponseCode();
            long ms = (System.nanoTime() - t0) / 1_000_000;
            if (code / 100 != 2) answer(out, "ER the speed test site answered " + code);
            else answer(out, "OK " + ms);
        } catch (IOException e) {
            answer(out, "ER " + reason(e));
        } finally {
            if (c != null) c.disconnect();
        }
    }

    /** Words for why a connect failed, the computer shows them as they are. */
    private static String reason(IOException e) {
        String m = String.valueOf(e.getMessage());
        if (e instanceof java.net.SocketTimeoutException) return "the website took too long to answer the phone";
        if (m.contains("ECONNREFUSED")) return "the website refused the connection";
        if (m.contains("ENETUNREACH") || m.contains("EHOSTUNREACH")) return "the phone has no route to the address";
        if (m.contains("EACCES") || m.contains("EPERM")) return "the phone does not allow the connection";
        return "the phone could not connect (" + m + ")";
    }

    /**
     * Both ways at once, until either side ends. An adb stream has no half
     * close (its CLSE ends both directions), so the first end is the end of
     * the whole connection: what the website sent is passed on first.
     */
    private static void pipe(LocalSocket local, Socket remote) throws IOException {
        final InputStream localIn = local.getInputStream();
        final OutputStream localOut = local.getOutputStream();
        final InputStream remoteIn = remote.getInputStream();
        final OutputStream remoteOut = remote.getOutputStream();
        final Socket remoteSocket = remote;
        Thread up = new Thread(() -> {
            copy(localIn, remoteOut);
            // The computer's side ended: so has the connection.
            closeQuietly(remoteSocket);
        }, "net-up");
        up.setDaemon(true);
        up.start();
        copy(remoteIn, localOut);
        // The website's side ended: everything it sent is passed on, now let go.
        closeQuietly(remote);
        try {
            local.shutdownOutput();
        } catch (IOException ignored) {
        }
        try {
            up.join(2_000);
        } catch (InterruptedException ignored) {
        }
    }

    private static void copy(InputStream from, OutputStream to) {
        byte[] buf = new byte[BUFFER];
        try {
            int n;
            while ((n = from.read(buf)) > 0) {
                to.write(buf, 0, n);
            }
        } catch (IOException ignored) {
        }
    }

    private static void answer(OutputStream out, String line) throws IOException {
        out.write((line + "\n").getBytes(StandardCharsets.UTF_8));
        out.flush();
    }

    /** One line, without its newline; null when the computer closed first. */
    private static String readLine(InputStream in) throws IOException {
        StringBuilder sb = new StringBuilder();
        while (true) {
            int b = in.read();
            if (b < 0) return null;
            if (b == '\n') break;
            if (b != '\r') sb.append((char) b);
            if (sb.length() > MAX_LINE) throw new IOException("line too long");
        }
        return sb.toString();
    }

    // ── how the phone is online ─────────────────────────────────────────────

    private static ConnectivityManager connectivity;
    private static TelephonyManager telephony;

    /**
     * The phone's managers, made with the shell's context. The system context's
     * own (getSystemService) names the package "android", and a service that
     * checks the caller's package refuses it from uid 2000 ("Package android
     * does not belong to 2000"): getNetworkCapabilities did, on a Galaxy A13.
     * Made through each class's own hidden constructor, as the app server
     * makes its ClipboardManager (AppClipboard).
     */
    static synchronized ConnectivityManager connectivity(Context ctx) {
        if (connectivity == null) {
            try {
                IBinder b = (IBinder) Refl.callStatic(Refl.cls("android.os.ServiceManager"), "getService",
                        new Class<?>[]{String.class}, Context.CONNECTIVITY_SERVICE);
                Class<?> stub = Refl.cls("android.net.IConnectivityManager$Stub");
                Object service = Refl.callStatic(stub, "asInterface", new Class<?>[]{IBinder.class}, b);
                Constructor<ConnectivityManager> make = ConnectivityManager.class.getDeclaredConstructor(
                        Context.class, Refl.cls("android.net.IConnectivityManager"));
                make.setAccessible(true);
                connectivity = make.newInstance(ctx, service);
            } catch (Throwable t) {
                say("net: no ConnectivityManager of the shell's own (" + t + "), using the system's");
                connectivity = (ConnectivityManager) ctx.getSystemService(Context.CONNECTIVITY_SERVICE);
            }
        }
        return connectivity;
    }

    private static synchronized TelephonyManager telephony(Context ctx) {
        if (telephony == null) {
            try {
                Constructor<TelephonyManager> make = TelephonyManager.class.getDeclaredConstructor(Context.class);
                make.setAccessible(true);
                telephony = make.newInstance(ctx);
            } catch (Throwable t) {
                telephony = (TelephonyManager) ctx.getSystemService(Context.TELEPHONY_SERVICE);
            }
        }
        return telephony;
    }

    /**
     * The phone's connection as its owner knows it: Wi-Fi or mobile data, the
     * carrier, the signal, whether a VPN is on, the battery. Each part is asked
     * for on its own: a phone that refuses one still answers the rest.
     */
    private static String status() {
        try {
            CONTEXT_READY.await(4, TimeUnit.SECONDS);
        } catch (InterruptedException ignored) {
        }
        Context ctx = context;
        Json j = new Json();
        j.num("open", OPEN.get());
        j.num("sdk", Build.VERSION.SDK_INT);
        if (ctx == null) return j.done();

        String transport = "none";
        boolean vpn = false;
        boolean validated = false;
        boolean metered = false;
        int rssi = Integer.MIN_VALUE;
        int downKbps = 0;
        int upKbps = 0;
        try {
            ConnectivityManager cm = connectivity(ctx);
            Network active = cm.getActiveNetwork();
            NetworkCapabilities caps = active == null ? null : cm.getNetworkCapabilities(active);
            if (caps != null) {
                vpn = caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN);
                validated = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED);
                metered = !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED);
                downKbps = caps.getLinkDownstreamBandwidthKbps();
                upKbps = caps.getLinkUpstreamBandwidthKbps();
                transport = transportOf(caps);
                if (Build.VERSION.SDK_INT >= 29) rssi = caps.getSignalStrength();
                // A VPN's own capabilities may not name what carries it: the
                // network under it, the one with the internet that is not a VPN.
                if (vpn && ("other".equals(transport) || "none".equals(transport))) {
                    @SuppressWarnings("deprecation")
                    Network[] all = cm.getAllNetworks();
                    for (Network n : all) {
                        NetworkCapabilities c = cm.getNetworkCapabilities(n);
                        if (c == null || c.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) continue;
                        if (!c.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)) continue;
                        transport = transportOf(c);
                        if (Build.VERSION.SDK_INT >= 29) rssi = c.getSignalStrength();
                        metered = !c.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED);
                        break;
                    }
                }
            }
        } catch (Throwable t) {
            j.str("connectivityError", String.valueOf(t));
        }
        j.str("transport", transport);
        j.bool("vpn", vpn);
        j.bool("validated", validated);
        j.bool("metered", metered);
        if (downKbps > 0) j.num("downKbps", downKbps);
        if (upKbps > 0) j.num("upKbps", upKbps);

        int signal = -1;
        if ("wifi".equals(transport) && rssi != Integer.MIN_VALUE && rssi < 0) {
            signal = rssi >= -55 ? 4 : rssi >= -66 ? 3 : rssi >= -77 ? 2 : rssi >= -88 ? 1 : 0;
        }
        try {
            TelephonyManager tm = telephony(ctx);
            if (tm != null) {
                String carrier = tm.getNetworkOperatorName();
                if (carrier == null || carrier.isEmpty()) carrier = tm.getSimOperatorName();
                if (carrier != null && !carrier.isEmpty()) j.str("carrier", carrier);
                if ("cellular".equals(transport) && Build.VERSION.SDK_INT >= 28) {
                    SignalStrength ss = tm.getSignalStrength();
                    if (ss != null) signal = ss.getLevel();
                }
                if ("cellular".equals(transport)) {
                    try {
                        String gen = generation(tm.getDataNetworkType());
                        if (gen != null) j.str("gen", gen);
                    } catch (SecurityException noPermission) {
                        // the phone keeps which kind of mobile data from the shell
                    }
                }
            }
        } catch (Throwable t) {
            j.str("telephonyError", String.valueOf(t));
        }
        j.num("signal", signal);

        try {
            BatteryManager bm = (BatteryManager) ctx.getSystemService(Context.BATTERY_SERVICE);
            if (bm != null) {
                int level = bm.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY);
                if (level >= 0 && level <= 100) j.num("battery", level);
                j.bool("charging", bm.isCharging());
            }
        } catch (Throwable t) {
            j.str("batteryError", String.valueOf(t));
        }
        return j.done();
    }

    private static String transportOf(NetworkCapabilities c) {
        if (c.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)) return "wifi";
        if (c.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR)) return "cellular";
        if (c.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)) return "ethernet";
        if (c.hasTransport(NetworkCapabilities.TRANSPORT_BLUETOOTH)) return "bluetooth";
        if (Build.VERSION.SDK_INT >= 31 && c.hasTransport(NetworkCapabilities.TRANSPORT_USB)) return "usb";
        return "other";
    }

    /** A mobile network type as people say it. */
    private static String generation(int type) {
        switch (type) {
            case 20: // NETWORK_TYPE_NR
                return "5G";
            case TelephonyManager.NETWORK_TYPE_LTE:
            case 19: // NETWORK_TYPE_LTE_CA
                return "4G";
            case TelephonyManager.NETWORK_TYPE_HSPAP:
            case TelephonyManager.NETWORK_TYPE_HSPA:
            case TelephonyManager.NETWORK_TYPE_HSDPA:
            case TelephonyManager.NETWORK_TYPE_HSUPA:
            case TelephonyManager.NETWORK_TYPE_UMTS:
            case TelephonyManager.NETWORK_TYPE_EVDO_0:
            case TelephonyManager.NETWORK_TYPE_EVDO_A:
            case TelephonyManager.NETWORK_TYPE_EVDO_B:
            case TelephonyManager.NETWORK_TYPE_EHRPD:
            case TelephonyManager.NETWORK_TYPE_TD_SCDMA:
                return "3G";
            case TelephonyManager.NETWORK_TYPE_GPRS:
            case TelephonyManager.NETWORK_TYPE_EDGE:
            case TelephonyManager.NETWORK_TYPE_CDMA:
            case TelephonyManager.NETWORK_TYPE_1xRTT:
            case TelephonyManager.NETWORK_TYPE_IDEN:
            case TelephonyManager.NETWORK_TYPE_GSM:
                return "2G";
            default:
                return null;
        }
    }

    /** A flat JSON object, enough for the status line. */
    private static final class Json {
        private final StringBuilder sb = new StringBuilder("{");

        private void key(String k) {
            if (sb.length() > 1) sb.append(',');
            sb.append('"').append(k).append("\":");
        }

        void num(String k, long v) {
            key(k);
            sb.append(v);
        }

        void bool(String k, boolean v) {
            key(k);
            sb.append(v);
        }

        void str(String k, String v) {
            key(k);
            sb.append('"');
            for (int i = 0; i < v.length(); i++) {
                char c = v.charAt(i);
                if (c == '"' || c == '\\') sb.append('\\').append(c);
                else if (c < 0x20) sb.append(String.format("\\u%04x", (int) c));
                else sb.append(c);
            }
            sb.append('"');
        }

        String done() {
            return sb.append('}').toString();
        }
    }

    private static void closeQuietly(LocalSocket s) {
        if (s == null) return;
        try {
            s.close();
        } catch (IOException ignored) {
        }
    }

    private static void closeQuietly(Socket s) {
        if (s == null) return;
        try {
            s.close();
        } catch (IOException ignored) {
        }
    }
}
