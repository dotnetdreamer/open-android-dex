package com.ccrstech.openandroiddex.wmd;

import android.content.Context;
import android.net.ConnectivityManager;
import android.net.Credentials;
import android.net.LinkProperties;
import android.net.LocalServerSocket;
import android.net.LocalSocket;
import android.net.LocalSocketAddress;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.NetworkRequest;
import android.os.Binder;
import android.os.Build;
import android.os.IBinder;
import android.os.Looper;
import android.os.Parcel;
import android.os.ParcelFileDescriptor;
import android.os.RemoteException;
import android.os.SystemClock;
import android.system.ErrnoException;
import android.system.Os;
import android.system.OsConstants;
import android.system.StructPollfd;

import java.io.FileDescriptor;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.lang.reflect.Array;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.net.Inet4Address;
import java.net.InetAddress;
import java.net.NetworkInterface;
import java.nio.charset.StandardCharsets;
import java.util.Collections;
import java.util.Enumeration;
import java.util.concurrent.atomic.AtomicLong;

/**
 * The phone's half of "Every program through the phone" (doc/phone-internet.md).
 *
 * <p>A computer on the phone's USB tethering sends every program's packets to
 * the phone, and Android's tethering passes them on to its upstream: the
 * phone's Wi-Fi or mobile data, never the phone's VPN, and to the carrier as
 * shared traffic. This class makes itself the upstream instead. The packets
 * come out of a TUN interface held here and go to the computer's Internet
 * tab over adb, where each connection is made again through the tab's relay
 * (NetRelay): by the phone, as the phone's own traffic, through the VPN when
 * one is on.
 *
 * <p>Nothing here needs root. The steps are the ones Android's own tethering
 * tests take (EthernetTetheringTest), with permissions the adb shell holds:
 * <ol>
 *   <li>Tethering is told to prefer test networks (setPreferTestNetworks)</li>
 *   <li>A test network is asked for and made on a TUN interface
 *       (TestNetworkManager). With nobody asking for a network Android takes
 *       the network down within a moment: the request is what keeps the
 *       network up</li>
 *   <li>Tethering picks an upstream when the sharing starts. Where the sharing
 *       runs already, the sharing on the USB interface is stopped and started
 *       again, the USB port itself left alone: the computer keeps its address
 *       (Android 11 to 15; later releases ignore those two calls)</li>
 * </ol>
 *
 * <p>The computer talks to an abstract socket, as with NetRelay. Each
 * connection starts with one line:
 * <ul>
 *   <li>{@code N}: bring the test network up, for a phone asked before its
 *       USB port is switched to sharing: tethering then takes the test
 *       network from the start. The answer is {@code OK <tun>} or
 *       {@code ER <why>}</li>
 *   <li>{@code T <restart 0|1>}: bring the test network up where it is not,
 *       and with restart 1 start the sharing again. The answer is
 *       {@code OK <tun> <interface|-> <untether> <tether>} or {@code ER <why>},
 *       and from there the connection carries packets both ways, each with
 *       two bytes of length in front</li>
 *   <li>{@code B <functions|->}: what to set the USB port back to when the
 *       computer goes away without a word</li>
 *   <li>{@code P}: {@code OK <tun|-> <packets from the computer's programs>
 *       <packets to them>}</li>
 *   <li>{@code V}: the phone's networks, {@link #networks()}</li>
 *   <li>{@code A 1 <note line>}: the computer has turned airplane mode on for
 *       the start, its note on the phone ({@link #NOTE}) being that line;
 *       {@code A 0}: airplane mode is the computer's own to turn off (off
 *       already, or left on until the USB port is back). The tap's end
 *       ({@link #release}) turns that airplane mode off only once a fresh read
 *       says the USB port shares no more, and only while the note is still
 *       that line. Nothing the tap does to let go of the sharing depends on
 *       this word: a word lost changes nothing there</li>
 *   <li>{@code Q}: stop now</li>
 * </ul>
 *
 * <p>{@code NetTap --networks} answers {@link #networks()} once and ends,
 * for a computer that asks before any tap runs.
 *
 * <p>The tap is started on its own, not tied to the adb shell that started
 * it: on a phone whose USB port switches without restarting adb's service,
 * the tap must live through the switch, with no link to the computer for a
 * few seconds. It ends at {@code Q}, after {@link #ALONE_MS} with no
 * computer connected, or at once when its network is gone: then the USB port
 * is set back too, so a computer left on the phone's tethering is not left
 * sharing the plain way. It lets go of its network only once a fresh read
 * says the USB port shares no more ({@link #release}).
 */
public final class NetTap {

    private static final int SHELL_UID = 2000;
    private static final int ROOT_UID = 0;
    private static final String TETHERING = "android.net.ITetheringConnector";
    private static final String RESULT = "android.net.IIntResultListener";
    private static final int TRANSPORT_TEST = 7;
    /** The TUN's own address and the name server the computer is told (openandroiddex-tun's dns.rs). */
    private static final String TUN_ADDRESS = "198.18.0.1";
    private static final String NAME_SERVER = "198.18.0.2";
    /** How long the tap stays with no computer connected. */
    private static final long ALONE_MS = 20_000;
    /**
     * The note that airplane mode is on for the sharing (every.rs,
     * {@code AIRPLANE_NOTE}), one line: the computer's start's, or this
     * tap's own. Written here only when this tap turns airplane mode on
     * itself, removed here only by its line and only once airplane mode reads
     * back as off.
     */
    private static final String NOTE = "/data/local/tmp/oadx-airplane";
    /**
     * The note that this tap turned the phone's Wi-Fi off (every.rs,
     * {@code WIFI_NOTE}), one line of this tap's own: written before Wi-Fi
     * goes off, removed only by its line once Wi-Fi reads back as on.
     */
    private static final String WIFI_NOTE = "/data/local/tmp/oadx-wifi";
    /**
     * Every change of a note, the computer's and this tap's alike, is made
     * with this file locked ({@code flock}, every.rs {@code NOTE_LOCK}): a
     * removal by line never takes a note written in between, and a radio is
     * given back only while the note still says so.
     */
    private static final String NOTE_LOCK = "/data/local/tmp/oadx-airplane.lock";
    /** How often a tap that holds the sharing tries the port's set back and airplane mode again. */
    private static final long HOLD_AGAIN_MS = 10_000;
    private static final int MAX_PACKET = 65535;
    private static final int MAX_LINE = 256;

    private static final Object LOCK = new Object();
    private static final AtomicLong FROM_PROGRAMS = new AtomicLong();
    private static final AtomicLong TO_PROGRAMS = new AtomicLong();
    private static IBinder tethering;
    private static FileDescriptor tun;
    private static ParcelFileDescriptor tunHeld;
    private static String tunName;
    private static Binder alive;
    private static volatile Context context;
    private static volatile Link link;
    private static volatile long aloneSince = SystemClock.elapsedRealtime();
    private static volatile String usbBack;
    /**
     * The note line of the computer's start whose airplane mode is on
     * ({@code A 1 <line>}): the tap's to turn off, should the computer go
     * away, while the note is still this line. Null: none.
     */
    private static volatile String airplaneNote;
    /**
     * The tap's network is gone (Android's word on it, or the TUN interface
     * ended): nothing holds the sharing on it any more, and Android shares by
     * the phone's own networks from that moment.
     */
    private static volatile boolean netLost;
    /** The tap's network, once up: asked of Android afresh before any answer says the tap is alive. */
    private static volatile Network tapNetwork;
    /** The end is on its way: it is made once. */
    private static final java.util.concurrent.atomic.AtomicBoolean ENDING = new java.util.concurrent.atomic.AtomicBoolean();

    private NetTap() {
    }

    /** The computer's connection that carries the packets. */
    private static final class Link {
        final LocalSocket socket;
        final OutputStream out;

        Link(LocalSocket socket, OutputStream out) {
            this.socket = socket;
            this.out = out;
        }
    }

    public static void main(String[] args) {
        try {
            if (args.length < 1) {
                System.out.println("usage: NetTap socket-name | --networks");
                System.exit(2);
            }
            if (args[0].equals("--networks")) {
                Looper.prepareMainLooper();
                try {
                    context = PhoneContext.get();
                } catch (Throwable t) {
                    System.out.println("ER the phone gave no Context (" + t + ")");
                    System.exit(1);
                }
                System.out.println(networks());
                System.out.flush();
                System.exit(0);
            }
            // The framework's managers make Handlers, which want a looper on the
            // thread that makes the context (PhoneContext): this one.
            Looper.prepareMainLooper();
            LocalServerSocket server = listen(args[0]);
            // Made here, on the thread with the looper: before the first connection asks for the network.
            try {
                context = PhoneContext.get();
            } catch (Throwable t) {
                say("tap: no Context (" + t + "), the test network cannot be asked for");
            }
            Thread accept = new Thread(() -> acceptLoop(server), "tap-accept");
            accept.setDaemon(true);
            accept.start();
            Thread alone = new Thread(NetTap::endWhenAlone, "tap-alone");
            alone.setDaemon(true);
            alone.start();
            say("tap ready on @" + args[0] + " (Android " + Build.VERSION.RELEASE + ", API " + Build.VERSION.SDK_INT + ")");
            Looper.loop();
        } catch (Throwable t) {
            System.out.println("ERROR: the phone's tap could not start: " + t);
            t.printStackTrace(System.out);
            System.out.flush();
            System.exit(1);
        }
    }

    static void say(String line) {
        System.out.println("INFO: " + line);
        System.out.flush();
    }

    /** The socket, taken from a tap left over from before: that tap is told to stop. */
    private static LocalServerSocket listen(String name) throws IOException {
        IOException last = null;
        for (int tries = 0; tries < 4; tries++) {
            try {
                return new LocalServerSocket(name);
            } catch (IOException taken) {
                last = taken;
                LocalSocket old = new LocalSocket();
                try {
                    old.connect(new LocalSocketAddress(name, LocalSocketAddress.Namespace.ABSTRACT));
                    old.getOutputStream().write("Q\n".getBytes(StandardCharsets.UTF_8));
                    old.getOutputStream().flush();
                } catch (IOException gone) {
                    // nobody answers there: the name frees itself
                } finally {
                    closeQuietly(old);
                }
                SystemClock.sleep(700);
            }
        }
        throw last;
    }

    private static void acceptLoop(LocalServerSocket server) {
        while (true) {
            LocalSocket s;
            try {
                s = server.accept();
            } catch (IOException e) {
                end("accept: " + e);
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
                say("tap: refused a connection from uid " + uid);
                closeQuietly(s);
                continue;
            }
            Thread t = new Thread(() -> serve(s), "tap-conn");
            t.setDaemon(true);
            t.start();
        }
    }

    private static void serve(LocalSocket local) {
        Link mine = null;
        try {
            InputStream in = local.getInputStream();
            OutputStream out = local.getOutputStream();
            String line = readLine(in);
            if (line == null) return;
            // The computer is there: a start that asks the tap one thing after
            // another (its networks off and on, the switch, the sharing) before
            // its link is made is not taken for a computer gone away.
            if (link == null) aloneSince = SystemClock.elapsedRealtime();
            if (line.equals("V")) {
                answer(out, networks());
                return;
            }
            if (line.startsWith("A ")) {
                // "A 1 <the start's note line>", or "A 0".
                String rest = line.substring(2).trim();
                airplaneNote = rest.startsWith("1 oadx-airplane ") ? rest.substring(2).trim() : null;
                answer(out, "OK");
                return;
            }
            if (line.equals("Q")) {
                answer(out, "OK");
                end("the computer said stop");
                return;
            }
            // With the tap's network gone, nothing of the tap's is alive: no
            // answer of the tap's says so, no network comes up, no link is made.
            if ((line.equals("P") || line.equals("N") || line.startsWith("T ")) && gone()) {
                answer(out, "ER the tap's network is gone");
                return;
            }
            if (line.equals("P")) {
                String name;
                synchronized (LOCK) {
                    name = tunName;
                }
                answer(out, "OK " + (name == null ? "-" : name) + " " + FROM_PROGRAMS.get() + " " + TO_PROGRAMS.get());
                return;
            }
            if (line.startsWith("B ")) {
                String back = line.substring(2).trim();
                usbBack = back.isEmpty() || back.equals("-") || !back.matches("[a-z0-9_,]+") ? null : back;
                answer(out, "OK");
                return;
            }
            if (line.equals("N")) {
                try {
                    up();
                } catch (Throwable t) {
                    answer(out, "ER " + words(t));
                    return;
                }
                String name;
                synchronized (LOCK) {
                    name = tunName;
                }
                answer(out, "OK " + name);
                return;
            }
            if (!line.startsWith("T ")) {
                answer(out, "ER the computer asked for something this phone does not know");
                return;
            }
            String[] parts = line.split(" ");
            boolean restart = parts.length > 1 && parts[1].equals("1");
            String served = "-";
            int off = 0;
            int on = 0;
            try {
                up();
                if (restart) {
                    String iface = serving();
                    if (iface == null) {
                        answer(out, "ER the phone shares over no USB interface");
                        return;
                    }
                    served = iface;
                    off = serve("untether", iface);
                    SystemClock.sleep(400);
                    on = serve("tether", iface);
                    say("tap: the sharing on " + iface + " was started again (" + off + ", " + on + ")");
                }
            } catch (Throwable t) {
                answer(out, "ER " + words(t));
                return;
            }
            String name;
            synchronized (LOCK) {
                name = tunName;
            }
            answer(out, "OK " + name + " " + served + " " + off + " " + on);
            mine = new Link(local, out);
            Link before = link;
            link = mine;
            aloneSince = 0;
            if (before != null) endLink(before.socket);
            toTun(in);
        } catch (IOException e) {
            say("tap: the computer's connection failed: " + e);
        } catch (Throwable t) {
            say("tap: a connection failed: " + t);
        } finally {
            // Every way out of a link (its end, a failure of the socket or of
            // the TUN interface): the link is no more, and the tap's wait for
            // a computer starts from here.
            if (mine != null && link == mine) {
                link = null;
                aloneSince = SystemClock.elapsedRealtime();
                say("tap: the computer's link has ended");
            }
            closeQuietly(local);
        }
    }

    /** The computer's packets into the TUN: to the computer's programs, by way of Android's tethering. */
    private static void toTun(InputStream in) throws IOException {
        byte[] packet = new byte[MAX_PACKET];
        FileDescriptor fd;
        synchronized (LOCK) {
            fd = tun;
        }
        while (true) {
            int hi = in.read();
            int lo = in.read();
            if (hi < 0 || lo < 0) return;
            int len = (hi << 8) | lo;
            int got = 0;
            while (got < len) {
                int n = in.read(packet, got, len - got);
                if (n < 0) return;
                got += n;
            }
            if (len == 0) continue;
            try {
                Os.write(fd, packet, 0, len);
                TO_PROGRAMS.incrementAndGet();
            } catch (ErrnoException e) {
                // A full queue or a packet the interface will not take: the packet is lost, as on any network.
                if (e.errno != OsConstants.EAGAIN && e.errno != OsConstants.EINVAL && e.errno != OsConstants.EINTR) {
                    throw new IOException("the TUN interface: " + e.getMessage());
                }
            } catch (java.io.InterruptedIOException e) {
                // tried again with the next packet
            }
        }
    }

    /** The TUN's packets to the computer: what the computer's programs sent. */
    private static void fromTun(FileDescriptor fd) {
        byte[] frame = new byte[MAX_PACKET + 2];
        StructPollfd poll = new StructPollfd();
        poll.fd = fd;
        poll.events = (short) OsConstants.POLLIN;
        StructPollfd[] polls = {poll};
        while (true) {
            try {
                poll.revents = 0;
                if (Os.poll(polls, 1000) <= 0) continue;
                int len = Os.read(fd, frame, 2, MAX_PACKET);
                if (len <= 0) continue;
                Link to = link;
                // Only what a computer's program sent: IPv4. The phone's own chatter on the interface stays here.
                if (to == null || (frame[2] >> 4 & 0xF) != 4) continue;
                frame[0] = (byte) (len >> 8);
                frame[1] = (byte) len;
                try {
                    synchronized (to) {
                        to.out.write(frame, 0, len + 2);
                    }
                    FROM_PROGRAMS.incrementAndGet();
                } catch (IOException gone) {
                    endLink(to.socket);
                }
            } catch (ErrnoException e) {
                if (e.errno == OsConstants.EAGAIN || e.errno == OsConstants.EINTR) continue;
                lost("the TUN interface has ended: " + e.getMessage());
                return;
            } catch (java.io.InterruptedIOException e) {
                // read again
            }
        }
    }

    /** With no computer connected for a while, the tap ends, and sets the USB port back when told to. */
    private static void endWhenAlone() {
        while (true) {
            SystemClock.sleep(1000);
            long since = aloneSince;
            if (since != 0 && SystemClock.elapsedRealtime() - since >= ALONE_MS) {
                end("no computer for " + ALONE_MS / 1000 + " s");
                return;
            }
        }
    }

    /** The tap ends, once, on a thread of its own ({@link #release}): whoever asks first. */
    private static void end(String why) {
        if (!ENDING.compareAndSet(false, true)) return;
        say("tap: ending: " + why);
        new Thread(NetTap::release, "tap-end").start();
    }

    /**
     * The tap's network is gone: marked so before anything else (an end on
     * its way already acts on it from its next look), the computer's link
     * closed (packets into the TUN go nowhere now, and the computer sees the
     * link end), and the end made.
     */
    private static void lost(String why) {
        netLost = true;
        Link l = link;
        if (l != null) endLink(l.socket);
        end(why);
    }

    /**
     * The tap's network is gone: marked so, or no longer known to Android
     * though it was up, read afresh here (and then marked so), so no answer
     * of the tap's comes from a moment before the loss. A network not up yet
     * is not gone.
     */
    private static boolean gone() {
        if (netLost) return true;
        Network n = tapNetwork;
        Context ctx = context;
        if (n == null || ctx == null) return false;
        try {
            if (NetRelay.connectivity(ctx).getNetworkCapabilities(n) == null) {
                lost("the test network is no longer there");
                return true;
            }
        } catch (Throwable t) {
            say("tap: the test network was not read: " + t);
        }
        return false;
    }

    /**
     * A computer's link ended from here: shut down both ways first, which
     * wakes the link's own thread blocked reading it and tells the computer
     * at once. A close alone does neither while that read is on its way (the
     * Redmi 9A, 2026-11-29: the computer saw the link end only 42 s later,
     * when adb's service restarted).
     */
    private static void endLink(LocalSocket s) {
        try {
            s.shutdownInput();
        } catch (IOException | RuntimeException ignored) {
            // shut already, or closed
        }
        try {
            s.shutdownOutput();
        } catch (IOException | RuntimeException ignored) {
            // shut already, or closed
        }
        closeQuietly(s);
    }

    /**
     * The end. The tap lets go of its network only once a fresh read says the
     * USB port shares no more: letting go with the port sharing hands the
     * sharing to the phone's own networks, around the phone's VPN, the moment
     * one of them is up, and a phone's networks that read as down now can be
     * back a second later (Wi-Fi coming back by itself). Until then the tap
     * holds its network and the sharing stays on it (the computer gets nothing
     * through, and nothing goes around the VPN).
     *
     * <p>While it holds with no computer for {@link #ALONE_MS}, every
     * {@link #HOLD_AGAIN_MS}: the USB port set back where told, and with the
     * phone's VPN on or not said, airplane mode on, this tap's own note
     * first ({@link #NOTE}), for the computer's next run to turn off once the
     * port is off. A computer whose link is up is left to it, its network
     * there.
     *
     * <p>With the tap's network gone, a computer's link up or not, nothing
     * holds the sharing, and Android shares by the phone's own networks from
     * that moment. At once, then: the sharing on the USB interface stopped
     * (the old untether call: Android 11 to 15 stop it with no radio and no
     * port changed; Android 16 and later ignore the call, and the interface
     * reads as served still); with the phone's VPN on or not said, airplane
     * mode on; and where the interface is still served and Wi-Fi still up a
     * moment after airplane mode (a phone that keeps Wi-Fi on in airplane
     * mode), Wi-Fi off, this tap's Wi-Fi note first ({@link #WIFI_NOTE}).
     * Then the port's set back as above, each tried again while the port
     * shares.
     *
     * <p>Airplane mode is turned off here only with the port read as sharing
     * no more, and only while the phone's note is still the line of an
     * airplane mode the tap knows (its own, or the start's, {@code A 1}): a
     * note changed since is somebody else's airplane mode. The note goes only
     * once airplane mode reads back as off, and only by its line. Wi-Fi the
     * same, by this tap's Wi-Fi note. The computer's word ({@code A 0}) is
     * needed for none of this.
     */
    private static void release() {
        String own = null;
        String ownWifi = null;
        long nextBack = 0;
        long nextAirplane = 0;
        long nextUntether = 0;
        long nextWifi = 0;
        boolean wifiLooked = false;
        String said = "";
        while (true) {
            Boolean shares = portSharesRead();
            if (Boolean.FALSE.equals(shares)) {
                airplaneOffIfKnown(own != null ? own : airplaneNote);
                wifiOnIfKnown(ownWifi);
                break;
            }
            String nets = networks();
            boolean lost = netLost;
            boolean linked = !lost && link != null;
            // With the network gone: the USB interface still served, read afresh.
            String served = lost ? serving() : null;
            String now = "tap: " + (lost ? "this tap's network is gone, " + (served != null ? served + " still served" : "the USB interface served no more") : "holding the sharing on this tap's network")
                    + ": the USB port " + (shares == null ? "did not say what it does" : "still shares")
                    + ", the phone's networks " + nets + (linked ? ", a computer's link up" : "");
            if (!now.equals(said)) {
                say(now);
                said = now;
            }
            long t = SystemClock.elapsedRealtime();
            long since = aloneSince;
            boolean act = lost || (!linked && since != 0 && t - since >= ALONE_MS);
            boolean guard = vpnOnOrNotSaid(nets);
            if (lost && served != null && t >= nextUntether) {
                // First the sharing on the interface stopped: no radio and no
                // port changed, and nothing goes through at once where Android
                // takes the call.
                nextUntether = t + HOLD_AGAIN_MS;
                untether(served);
                continue;
            }
            if (lost && guard && t >= nextAirplane) {
                // Then airplane mode: the phone's own networks go within a
                // moment of it (the Redmi 9A: 0.1 s), sooner than a port's set
                // back takes, and on a phone whose adb service restarts with
                // the port, the set back ends this process.
                nextAirplane = t + HOLD_AGAIN_MS;
                own = airplaneOnForTheSharing(own);
                // Wi-Fi looked at a moment after: the phone's own networks go
                // within 0.1 s of airplane mode on the 9A, and Android 16 puts
                // the sharing on Wi-Fi within 0.6 s of the loss (the N55).
                if (nextWifi == 0) nextWifi = SystemClock.elapsedRealtime() + 300;
                continue;
            }
            if (lost && guard && served != null && nextWifi != 0 && t >= nextWifi) {
                // Still served: Wi-Fi up a moment after airplane mode goes off.
                nextWifi = t + HOLD_AGAIN_MS;
                wifiLooked = true;
                if (plainHas(nets, "wifi")) {
                    ownWifi = wifiOffForTheSharing(ownWifi);
                    continue;
                }
            }
            // With the network gone and the interface still served, the set
            // back waits for the first look at Wi-Fi: its own wait for the port
            // would hold that look up for seconds.
            boolean wifiFirst = lost && guard && served != null && !wifiLooked;
            if (act && usbBack != null && t >= nextBack && !wifiFirst) {
                nextBack = t + HOLD_AGAIN_MS;
                setBack(usbBack);
                continue;
            }
            if (!lost && act && guard && t >= nextAirplane) {
                nextAirplane = t + HOLD_AGAIN_MS;
                own = airplaneOnForTheSharing(own);
                continue;
            }
            SystemClock.sleep(lost ? 250 : 1000);
        }
        try {
            IBinder t;
            synchronized (LOCK) {
                t = tethering;
            }
            if (t != null) preferTestNetworks(t, false);
        } catch (Throwable ignored) {
            // the switch matters only while a test network is up, and ours goes with this process
        }
        say("tap: ended");
        System.out.flush();
        System.exit(0);
    }

    /** The port set back to {@code back}, read until the change shows (a phone whose adb service restarts with the port ends this process right here). */
    private static void setBack(String back) {
        say("tap: setting the USB port back to " + back);
        try {
            Process p = Runtime.getRuntime().exec(new String[]{"svc", "usb", "setFunctions", back});
            p.waitFor();
        } catch (Throwable t) {
            say("tap: the USB port was not set back: " + t);
        }
        long until = SystemClock.elapsedRealtime() + 5000;
        while (!Boolean.FALSE.equals(portSharesRead()) && SystemClock.elapsedRealtime() < until) {
            SystemClock.sleep(250);
        }
    }

    /**
     * Airplane mode on so the sharing cannot go by the phone's own networks,
     * this tap's own note first: the line of the note now this tap's (the
     * one given, or a new one), or null where none is. Airplane mode on
     * already is left as it is: somebody's (the start's, or the person's), and
     * the hold goes on. Airplane mode that does not say whether it is on is
     * left as it is too: an airplane mode on already would be named this
     * tap's by the note, and turned off by this tap later. Airplane mode goes
     * on only with this tap's note read back: an airplane mode no note names
     * could not be given back by the computer's next run. An enable that did
     * not take, airplane mode read back as off, leaves no note behind. Each
     * of these is tried again later, the sharing held meanwhile.
     */
    private static String airplaneOnForTheSharing(String own) {
        String mode = airplaneMode();
        if ("enabled".equals(mode)) {
            say("tap: airplane mode is on already: the hold goes on");
            return own;
        }
        if (mode == null) {
            say("tap: airplane mode did not say whether it is on: left as it is, tried again in a moment");
            return own;
        }
        // Off now: an airplane mode of this tap's from before is over (somebody turned it off), and its note with it.
        String line = own != null ? own : ownNoteLine("oadx-airplane");
        if (!writeNote(NOTE, line)) {
            if (own != null) deleteNote(NOTE, own);
            say("tap: the note was not kept: airplane mode not turned on, tried again in a moment");
            return null;
        }
        say("tap: the USB port still shares, the phone's VPN on or not said: airplane mode on");
        output("cmd", "connectivity", "airplane-mode", "enable");
        if (airplaneReads("enabled")) {
            say("tap: airplane mode reads on");
            return line;
        }
        if ("disabled".equals(airplaneMode())) {
            deleteNote(NOTE, line);
            say("tap: airplane mode did not turn on, and reads off: no note left; tried again in a moment");
            return null;
        }
        say("tap: airplane mode did not say whether it is on: the note stays");
        return line;
    }

    /**
     * With the port read as sharing no more: airplane mode off where the
     * phone's note is still {@code line} (an airplane mode the tap knows), the
     * note and the port read again with the notes' lock held right before, and
     * the note gone once airplane mode reads back as off.
     */
    private static void airplaneOffIfKnown(String line) {
        if (line == null) return;
        String w = giveBack(NOTE, line, "cmd connectivity airplane-mode disable");
        if (!"ran".equals(w)) {
            say("tap: airplane mode left as it is: " + left(w));
            return;
        }
        say("tap: airplane mode asked off, the USB port shares no more");
        if (airplaneReads("disabled")) {
            airplaneNote = null;
            say(deleteNote(NOTE, line) ? "tap: airplane mode reads off; the note is gone" : "tap: airplane mode reads off; the note stays");
        } else {
            say("tap: airplane mode did not read back as off; the note stays");
        }
    }

    /**
     * Wi-Fi off so the sharing cannot go by it, this tap's own Wi-Fi note
     * first: the line of the Wi-Fi note now this tap's (the one given, or a
     * new one), or null where none is. Wi-Fi goes off only with the note read
     * back (Wi-Fi no note names could not be given back by the computer's next
     * run); an off that did not take, Wi-Fi read back as on, leaves no note.
     */
    private static String wifiOffForTheSharing(String ownWifi) {
        String line = ownWifi != null ? ownWifi : ownNoteLine("oadx-wifi");
        if (!writeNote(WIFI_NOTE, line)) {
            if (ownWifi != null) deleteNote(WIFI_NOTE, ownWifi);
            say("tap: the Wi-Fi note was not kept: Wi-Fi left on, tried again in a moment");
            return null;
        }
        say("tap: this tap's network is gone, the USB interface still served, and Wi-Fi up with airplane mode on: Wi-Fi off");
        output("sh", "-c", "cmd wifi set-wifi-enabled disabled >/dev/null 2>&1 || svc wifi disable >/dev/null 2>&1");
        if (wifiReads(false)) {
            say("tap: Wi-Fi reads off");
            return line;
        }
        if (Boolean.TRUE.equals(wifiOn())) {
            deleteNote(WIFI_NOTE, line);
            say("tap: Wi-Fi did not turn off, and reads on: no Wi-Fi note left; tried again in a moment");
            return null;
        }
        say("tap: Wi-Fi did not say whether it is on: the Wi-Fi note stays");
        return line;
    }

    /** As {@link #airplaneOffIfKnown}, for Wi-Fi this tap turned off: on again, then its note gone. */
    private static void wifiOnIfKnown(String line) {
        if (line == null) return;
        String w = giveBack(WIFI_NOTE, line, "{ cmd wifi set-wifi-enabled enabled || svc wifi enable; }");
        if (!"ran".equals(w)) {
            say("tap: Wi-Fi left as it is: " + left(w));
            return;
        }
        if (wifiReads(true)) {
            say(deleteNote(WIFI_NOTE, line) ? "tap: Wi-Fi reads on; the Wi-Fi note is gone" : "tap: Wi-Fi reads on; the Wi-Fi note stays");
        } else {
            say("tap: Wi-Fi did not read back as on; the Wi-Fi note stays");
        }
    }

    /** The phone's Wi-Fi on (TRUE), off (FALSE), or null where the phone did not say. */
    private static Boolean wifiOn() {
        Boolean said = wifiWord(output("cmd", "wifi", "status"));
        return said != null ? said : wifiWord(output("dumpsys", "wifi"));
    }

    /** "Wifi is enabled" (cmd wifi status), "Wi-Fi is disabled" (dumpsys wifi): TRUE, FALSE, or null for neither. */
    static Boolean wifiWord(String said) {
        if (said == null) return null;
        java.util.regex.Matcher m = java.util.regex.Pattern.compile("(?i)wi-?fi is (enabled|disabled)").matcher(said);
        return m.find() ? m.group(1).equalsIgnoreCase("enabled") : null;
    }

    /** Wi-Fi reads {@code on} within a few seconds. */
    private static boolean wifiReads(boolean on) {
        long until = SystemClock.elapsedRealtime() + 5000;
        while (true) {
            if (Boolean.valueOf(on).equals(wifiOn())) return true;
            if (SystemClock.elapsedRealtime() >= until) return false;
            SystemClock.sleep(250);
        }
    }

    /** {@code nets} ({@link #networks}) lists {@code kind} ("wifi") among the phone's plain networks. */
    static boolean plainHas(String nets, String kind) {
        if (!nets.startsWith("OK ")) return false;
        for (String word : nets.split(" ")) {
            if (word.startsWith("plain=")) return java.util.Arrays.asList(word.substring(6).split(",")).contains(kind);
        }
        return false;
    }

    /**
     * The sharing on the USB interface {@code iface} asked to stop (the old
     * untether call), the port left as it is, its answer waited for half a
     * second at most: the loss goes on to airplane mode and Wi-Fi right after.
     * Not asked on Android 16 and later, which never answer the call and
     * ignore it (the Doogee N55, 2026-11-29: no answer in 4 s, the interface
     * served still), so nothing waits on it there.
     */
    private static void untether(String iface) {
        if (Build.VERSION.SDK_INT >= 36) {
            say("tap: the sharing on " + iface + " not asked to stop: Android 16 and later ignore the call");
            return;
        }
        try {
            say("tap: the sharing on " + iface + " asked to stop (" + serve("untether", iface, 500) + ")");
        } catch (Throwable t) {
            say("tap: the sharing on " + iface + " was not asked to stop: " + t);
        }
    }

    /** "enabled", "disabled", or null where airplane mode did not say. */
    private static String airplaneMode() {
        String now = output("cmd", "connectivity", "airplane-mode");
        if (now == null) return null;
        now = now.trim();
        return now.equals("enabled") || now.equals("disabled") ? now : null;
    }

    /** Airplane mode reads {@code word} ("enabled", "disabled") within a few seconds. */
    private static boolean airplaneReads(String word) {
        long until = SystemClock.elapsedRealtime() + 5000;
        while (true) {
            if (word.equals(airplaneMode())) return true;
            if (SystemClock.elapsedRealtime() >= until) return false;
            SystemClock.sleep(250);
        }
    }

    /**
     * A note line of this tap's own, as the computer writes its own (every.rs,
     * {@code note_line}): {@code head} ("oadx-airplane", "oadx-wifi"), the
     * phone by its serial number, by the tap, and a run name of this tap's
     * own, so the line is no other's. Nothing in it a shell's quotes would
     * take for their own.
     */
    private static String ownNoteLine(String head) {
        String serial = output("getprop", "ro.serialno");
        serial = serial == null ? "" : serial.trim().replaceAll("[^A-Za-z0-9._-]", "");
        String run = "tap-" + Long.toHexString(new java.security.SecureRandom().nextLong());
        return head + " serial=" + (serial.isEmpty() ? "unknown" : serial) + " by=tap run=" + run;
    }

    /**
     * {@code body} run in the phone's shell with the notes' lock held
     * ({@link #NOTE_LOCK}): what it printed, or null where it did not run.
     * Where the lock is not had within 5 s, nothing is done and
     * {@code oadx-no-lock} printed.
     */
    private static String locked(String body) {
        return output("sh", "-c", "{ timeout 5 flock -x 9 || { echo oadx-no-lock; exit 3; }; " + body + "; } 9>>" + NOTE_LOCK);
    }

    /** The shell's {@code has}: the note file {@code $n} has {@code line} as a line whole (every.rs, {@code clear_note_script}). */
    private static String hasLine(String file, String line) {
        return "n=" + file + "; has() { f=; while IFS= read -r l || [ -n \"$l\" ]; do [ \"$l\" = '" + line + "' ] && f=1; done < $n; [ -n \"$f\" ]; }";
    }

    /** The note {@code file} written as {@code line}, whole (a new file put in its place): true once it reads back so. */
    private static boolean writeNote(String file, String line) {
        String said = locked("n=" + file + "; echo '" + line + "' > $n.w && mv -f $n.w $n && cat $n");
        if (said != null) {
            for (String l : said.split("\n")) {
                if (l.trim().equals(line)) return true;
            }
        }
        say("tap: the note " + file + " was not written: " + (said == null ? "the shell did not run" : said.trim().replace('\n', ' ')));
        return false;
    }

    /** The note {@code file} removed where it is still {@code line}: true once no note {@code line} reads there. */
    private static boolean deleteNote(String file, String line) {
        String said = locked(hasLine(file, line) + "; if [ -e $n ] && [ -r $n ] && has; then rm -f $n; fi; "
                + "if [ ! -e $n ]; then echo oadx-note-gone; elif [ ! -r $n ]; then echo oadx-note-unreadable; elif has; then echo oadx-note-kept; else echo oadx-note-gone; fi");
        return said != null && said.contains("oadx-note-gone") && !said.contains("oadx-note-kept") && !said.contains("oadx-note-unreadable");
    }

    /**
     * With the notes' lock held, where the note {@code file} is still
     * {@code line} and the USB port reads as sharing no more: {@code command}
     * run. The shell's word: "ran", "shares", "port-unread", "unreadable",
     * "other" (not that note), "no-lock", or null where nothing answered.
     */
    private static String giveBack(String file, String line, String command) {
        String said = locked(hasLine(file, line) + "; if [ -e $n ] && [ ! -r $n ]; then echo oadx-note-unreadable; "
                + "elif [ -e $n ] && has; then case \"$(getprop sys.usb.state)\" in *rndis*|*ncm*) echo oadx-shares;; '') echo oadx-port-unread;; "
                + "*) " + command + " >/dev/null 2>&1; echo oadx-ran;; esac; else echo oadx-note-other; fi");
        if (said == null) return null;
        if (said.contains("oadx-ran")) return "ran";
        if (said.contains("oadx-shares")) return "shares";
        if (said.contains("oadx-port-unread")) return "port-unread";
        if (said.contains("oadx-note-unreadable")) return "unreadable";
        if (said.contains("oadx-note-other")) return "other";
        if (said.contains("oadx-no-lock")) return "no-lock";
        return null;
    }

    /** Why a radio was left as it is, by {@link #giveBack}'s word. */
    private static String left(String word) {
        if ("shares".equals(word)) return "the USB port shares again";
        if ("port-unread".equals(word)) return "the USB port did not say what it does";
        if ("unreadable".equals(word)) return "the note did not read";
        if ("other".equals(word)) return "the phone's note is not this tap's any more";
        if ("no-lock".equals(word)) return "the notes' lock was not had";
        return "the shell did not answer";
    }

    /** The phone's VPN is on as {@code nets} ({@link #networks}) says, or the phone did not say. */
    static boolean vpnOnOrNotSaid(String nets) {
        return !nets.startsWith("OK ") || nets.contains(" vpn=1");
    }

    /** The USB port set to sharing ({@code sys.usb.state} with rndis or ncm in it): TRUE, FALSE, or null where it did not read. */
    private static Boolean portSharesRead() {
        String state = output("getprop", "sys.usb.state");
        if (state == null || state.trim().isEmpty()) return null;
        return state.contains("rndis") || state.contains("ncm");
    }

    /** What a command printed, or null where it did not run. */
    private static String output(String... command) {
        try {
            Process p = Runtime.getRuntime().exec(command);
            InputStream in = p.getInputStream();
            StringBuilder out = new StringBuilder();
            byte[] buf = new byte[8192];
            int n;
            while ((n = in.read(buf)) > 0) {
                out.append(new String(buf, 0, n, StandardCharsets.UTF_8));
            }
            p.waitFor();
            return out.toString();
        } catch (Throwable t) {
            say("tap: " + command[0] + " did not run: " + t);
            return null;
        }
    }

    /**
     * The phone's networks as the relay and tethering see them:
     * {@code OK vpn=<0|1> validated=<0|1> plain=<transport,...|-> ready=<transport,...|->},
     * or {@code ER <why>}. {@code vpn}: this process's default network is a
     * VPN, as it is for the relay's own connections (NetRelay asks the same
     * way). {@code plain}: the networks with the internet that are no VPN and
     * no test network (Wi-Fi, mobile data, Ethernet): the ones tethering could
     * pick to share the plain way, around the VPN. A network is listed there
     * from the moment Android has it, still connecting too. {@code ready}: the
     * plain ones Android has checked for the internet (validated), so working:
     * on the Redmi 9A (Android 11, 2026-11-27) Wi-Fi was in {@code plain} 2 s
     * after airplane mode went off, and a connection then still had no route.
     */
    static String networks() {
        Context ctx = context;
        if (ctx == null) return "ER the phone gave the tap no Context";
        try {
            ConnectivityManager cm = NetRelay.connectivity(ctx);
            Network active = cm.getActiveNetwork();
            NetworkCapabilities caps = active == null ? null : cm.getNetworkCapabilities(active);
            boolean vpn = caps != null && caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN);
            boolean validated = caps != null && caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED);
            StringBuilder plain = new StringBuilder();
            StringBuilder ready = new StringBuilder();
            @SuppressWarnings("deprecation")
            Network[] all = cm.getAllNetworks();
            for (Network n : all) {
                NetworkCapabilities c = cm.getNetworkCapabilities(n);
                if (c == null || !c.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)) continue;
                if (c.hasTransport(NetworkCapabilities.TRANSPORT_VPN) || c.hasTransport(TRANSPORT_TEST)) continue;
                String kind = c.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) ? "wifi"
                        : c.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) ? "cellular"
                        : c.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) ? "ethernet"
                        : c.hasTransport(NetworkCapabilities.TRANSPORT_BLUETOOTH) ? "bluetooth" : "other";
                if (plain.length() > 0) plain.append(',');
                plain.append(kind);
                if (c.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)) {
                    if (ready.length() > 0) ready.append(',');
                    ready.append(kind);
                }
            }
            return "OK vpn=" + (vpn ? 1 : 0) + " validated=" + (validated ? 1 : 0)
                    + " plain=" + (plain.length() == 0 ? "-" : plain)
                    + " ready=" + (ready.length() == 0 ? "-" : ready);
        } catch (Throwable t) {
            return "ER " + String.valueOf(t).replace('\n', ' ');
        }
    }

    // ── the test network ───────────────────────────────────────────────────

    /** Why the test network did not come up, in one line: said to the log too. */
    private static String words(Throwable t) {
        Throwable cause = t;
        while (cause.getCause() != null) cause = cause.getCause();
        say("tap: could not come up: " + t + (cause != t ? " <- " + cause : ""));
        return String.valueOf(cause.getMessage() == null ? cause : cause.getMessage()).replace('\n', ' ');
    }

    /** Brings the test network up, once: later calls find it there. */
    private static void up() throws Exception {
        synchronized (LOCK) {
            if (tun != null) return;
            Method getService = Refl.cls("android.os.ServiceManager").getMethod("getService", String.class);
            IBinder teth = (IBinder) getService.invoke(null, "tethering");
            if (teth == null) throw new IllegalStateException("this phone has no tethering service");
            int said = preferTestNetworks(teth, true);
            if (said != 0) throw new IllegalStateException("the phone's tethering did not take the switch (" + said + ")");
            tethering = teth;

            // Ask for a test network: with nobody asking, Android takes a network down at once.
            Context ctx = context;
            if (ctx == null) throw new IllegalStateException("the phone gave the tap no Context");
            ConnectivityManager cm = NetRelay.connectivity(ctx);
            // The computer is told to go easy on data where the phone itself would: on mobile data.
            boolean metered = false;
            try {
                metered = cm.isActiveNetworkMetered();
            } catch (Throwable t) {
                say("tap: the phone did not say whether its connection counts data (" + t + ")");
            }
            final Network[] came = {null};
            NetworkRequest request = new NetworkRequest.Builder()
                    .addTransportType(TRANSPORT_TEST)
                    .removeCapability(NetworkCapabilities.NET_CAPABILITY_TRUSTED)
                    .removeCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
                    .build();
            cm.requestNetwork(request, new ConnectivityManager.NetworkCallback() {
                @Override
                public void onAvailable(Network network) {
                    synchronized (came) {
                        came[0] = network;
                        came.notifyAll();
                    }
                }

                @Override
                public void onLost(Network network) {
                    lost("the test network is gone");
                }
            });

            // TestNetworkManager wraps the test network service's binder. The
            // service is asked for through ConnectivityManager's own binder, and
            // then wrapped. The one-argument TestNetworkManager constructor names
            // the interface class to wrap the binder in: on Android 13 and later
            // that class is moved under android.net.connectivity (jarjar), so it
            // is read from the constructor rather than named by hand.
            Object icm = Refl.hasField(cm, "mService") ? Refl.field(cm, "mService") : null;
            if (icm == null) {
                IBinder connectivity = (IBinder) getService.invoke(null, Context.CONNECTIVITY_SERVICE);
                icm = asInterface("android.net.IConnectivityManager", connectivity);
            }
            IBinder testService = (IBinder) icm.getClass().getMethod("startOrGetTestNetworkService").invoke(icm);
            Class<?> tnmClass = Refl.cls("android.net.TestNetworkManager");
            Constructor<?> make = null;
            for (Constructor<?> c : tnmClass.getDeclaredConstructors()) {
                if (c.getParameterCount() == 1) {
                    make = c;
                    break;
                }
            }
            if (make == null) throw new IllegalStateException("TestNetworkManager has no one-argument constructor");
            make.setAccessible(true);
            Object itnm = asInterface(make.getParameterTypes()[0].getName(), testService);
            Object tnm = make.newInstance(itnm);

            Class<?> linkAddress = Refl.cls("android.net.LinkAddress");
            Object address = linkAddress.getConstructor(InetAddress.class, int.class)
                    .newInstance(InetAddress.getByName(TUN_ADDRESS), 32);
            Object addresses = Array.newInstance(linkAddress, 1);
            Array.set(addresses, 0, address);
            Object made = tnmClass.getMethod("createTunInterface", addresses.getClass()).invoke(tnm, addresses);
            String name = (String) made.getClass().getMethod("getInterfaceName").invoke(made);
            ParcelFileDescriptor pfd = (ParcelFileDescriptor) made.getClass().getMethod("getFileDescriptor").invoke(made);

            Binder guard = new Binder();
            LinkProperties lp = new LinkProperties();
            lp.setInterfaceName(name);
            lp.setDnsServers(Collections.singletonList(InetAddress.getByName(NAME_SERVER)));
            tnmClass.getMethod("setupTestNetwork", LinkProperties.class, boolean.class, IBinder.class)
                    .invoke(tnm, lp, metered, guard);
            synchronized (came) {
                long until = SystemClock.elapsedRealtime() + 5000;
                while (came[0] == null) {
                    long left = until - SystemClock.elapsedRealtime();
                    if (left <= 0) break;
                    came.wait(left);
                }
                if (came[0] == null) throw new IllegalStateException("the phone did not bring the test network up");
            }
            alive = guard;
            tunHeld = pfd;
            tunName = name;
            tapNetwork = came[0];
            tun = pfd.getFileDescriptor();
            say("tap: test network " + came[0] + " up on " + name + (metered ? ", metered" : ""));
            final FileDescriptor fd = tun;
            Thread pump = new Thread(() -> fromTun(fd), "tap-tun");
            pump.setDaemon(true);
            pump.start();
        }
    }

    /**
     * A binder as an AIDL interface, by its {@code $Stub.asInterface}. The
     * interface's own name is given; on Android 13 and later some of these
     * interfaces are moved under {@code android.net.connectivity} (jarjar), so
     * that prefix is tried when the plain name is not there.
     */
    private static Object asInterface(String name, IBinder binder) throws Exception {
        Class<?> stub = Refl.clsOrNull(name + "$Stub");
        if (stub == null) {
            stub = Refl.clsOrNull("android.net.connectivity." + name + "$Stub");
        }
        if (stub == null && name.startsWith("android.net.connectivity.")) {
            stub = Refl.clsOrNull(name.substring("android.net.connectivity.".length()) + "$Stub");
        }
        if (stub == null) throw new IllegalStateException("no " + name + "$Stub on this Android");
        return stub.getMethod("asInterface", IBinder.class).invoke(null, binder);
    }

    /** The USB interface the phone shares over: up, with an address of its own. */
    private static String serving() {
        try {
            Enumeration<NetworkInterface> all = NetworkInterface.getNetworkInterfaces();
            while (all != null && all.hasMoreElements()) {
                NetworkInterface n = all.nextElement();
                if (!n.getName().matches("(rndis|usb|ncm)\\d+") || !n.isUp()) continue;
                Enumeration<InetAddress> addresses = n.getInetAddresses();
                while (addresses.hasMoreElements()) {
                    if (addresses.nextElement() instanceof Inet4Address) return n.getName();
                }
            }
        } catch (Throwable t) {
            say("tap: the phone's interfaces could not be read: " + t);
        }
        return null;
    }

    // ── Android's tethering, by its own binder ─────────────────────────────

    private interface Words {
        void write(Parcel data);
    }

    /** One call to tethering that answers with a number: 0 is "no error". -1 here: no answer came within 4 s. */
    private static int ask(IBinder tethering, String name, Words words) throws Exception {
        return ask(tethering, name, words, 4000);
    }

    /** As {@link #ask(IBinder, String, Words)}, the answer waited for {@code waitMs} at most. */
    private static int ask(IBinder tethering, String name, Words words, long waitMs) throws Exception {
        Field f = Refl.cls(TETHERING + "$Stub").getDeclaredField("TRANSACTION_" + name);
        f.setAccessible(true);
        int code = f.getInt(null);
        final int[] said = {Integer.MIN_VALUE};
        Binder listener = new Binder() {
            @Override
            protected boolean onTransact(int c, Parcel data, Parcel reply, int flags) throws RemoteException {
                if (c == IBinder.FIRST_CALL_TRANSACTION) {
                    data.enforceInterface(RESULT);
                    synchronized (said) {
                        said[0] = data.readInt();
                        said.notifyAll();
                    }
                    return true;
                }
                return super.onTransact(c, data, reply, flags);
            }
        };
        Parcel data = Parcel.obtain();
        try {
            data.writeInterfaceToken(TETHERING);
            words.write(data);
            data.writeStrongBinder(listener);
            tethering.transact(code, data, null, IBinder.FLAG_ONEWAY);
        } finally {
            data.recycle();
        }
        synchronized (said) {
            long until = SystemClock.elapsedRealtime() + waitMs;
            while (said[0] == Integer.MIN_VALUE) {
                long left = until - SystemClock.elapsedRealtime();
                if (left <= 0) return -1;
                said.wait(left);
            }
            return said[0];
        }
    }

    private static int preferTestNetworks(IBinder tethering, boolean prefer) throws Exception {
        return ask(tethering, "setPreferTestNetworks", data -> data.writeInt(prefer ? 1 : 0));
    }

    /** tether(iface) or untether(iface): the sharing on one interface, the USB port left as it is. */
    private static int serve(String what, String iface) throws Exception {
        return serve(what, iface, 4000);
    }

    /** As {@link #serve(String, String)}, the answer waited for {@code waitMs} at most. */
    private static int serve(String what, String iface, long waitMs) throws Exception {
        IBinder t;
        synchronized (LOCK) {
            t = tethering;
        }
        int count = -1;
        for (Method m : Refl.cls(TETHERING).getMethods()) {
            if (m.getName().equals(what)) count = m.getParameterTypes().length;
        }
        if (count < 3) return -2;
        final boolean tagged = count >= 4;
        return ask(t, what, data -> {
            data.writeString(iface);
            data.writeString(PhoneContext.SHELL_PACKAGE);
            if (tagged) data.writeString(null);
        }, waitMs);
    }

    // ── lines ──────────────────────────────────────────────────────────────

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

    private static void closeQuietly(LocalSocket s) {
        if (s == null) return;
        try {
            s.close();
        } catch (IOException ignored) {
        }
    }
}
