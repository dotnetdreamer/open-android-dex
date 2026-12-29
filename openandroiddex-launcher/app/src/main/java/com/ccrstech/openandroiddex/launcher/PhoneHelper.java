package com.ccrstech.openandroiddex.launcher;

import android.net.LocalServerSocket;
import android.net.LocalSocket;
import android.net.LocalSocketAddress;
import android.os.Build;
import android.os.IBinder;
import android.os.SystemClock;
import android.view.InputDevice;
import android.view.InputEvent;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.MotionEvent;

import java.io.BufferedReader;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.lang.reflect.Method;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.SecureRandom;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.concurrent.TimeUnit;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

import javax.crypto.Mac;
import javax.crypto.spec.SecretKeySpec;

/**
 * Remote desktop's helper on the phone: what an app may not do, done as the
 * shell (adb's user) for the app, the way scrcpy's server does it
 * (doc/phone-remote.md, "The phone's helper").
 *
 * <ul>
 *   <li><b>Screen off.</b> The phone's own panel dark while the phone runs on
 *       for a computer (SurfaceControl's power mode, as scrcpy's screen off).
 *       No app may power the panel down and leave the phone awake.</li>
 *   <li><b>Input Android protects.</b> The computer's taps, drags, wheel and
 *       keys as real input events (InputManager's injectInputEvent). The
 *       app's own way, its accessibility service, may not press what Android
 *       keeps for a person at the phone or a declared accessibility tool:
 *       permission dialogs, the installer, sensitive Settings switches.</li>
 *   <li><b>Easy access.</b> This app's own PROJECT_MEDIA app-op, which lets
 *       its screen sharing start with no question on the phone and go on
 *       while the phone is locked: the shell may set it, no app may set it
 *       for itself ({@link Ops}). Only this app's, only that op, only on or
 *       off: Settings' Easy access switch asks ({@link PhoneEasyAccess}).</li>
 * </ul>
 *
 * <p><b>How it runs.</b> Never inside the app: started from adb's shell with
 * the app's own APK as its class path,
 * <pre>
 *   CLASSPATH=&lt;the app's base.apk&gt; app_process / com.ccrstech.openandroiddex.launcher.PhoneHelper &lt;package&gt; &lt;port&gt; &lt;key&gt;
 * </pre>
 * by a computer on the cable once after each restart of the phone
 * ({@link PhoneHelperLink#startCommand}, which knows the port and the key), or
 * by the app itself through the phone's own Wireless debugging
 * ({@link PhoneHelperStart}) as {@code PhoneHelper <package> --register}: no
 * port or key on that command line, since that link may not even be adbd's;
 * the helper makes both and hands them to the app's {@link PhoneHelperDoor}
 * with Android's {@code content call}, which tells the door the caller is the
 * shell. It lives until the phone restarts, adbd stops (init takes adbd's
 * processes with it), or it is asked to go
 * ({@code PhoneHelper --quit <package>} from the shell). It uses nothing of the
 * app's but this file (and the door's constant names): no Context exists in
 * such a process.
 *
 * <p><b>Who it listens to.</b> Android's SELinux keeps the shell and an app
 * from each other's local sockets in both directions (connectto, untrusted_app
 * to shell and shell to untrusted_app, both denied on a Redmi Note 7; adb's own
 * forwards come from adbd, another domain). So the helper listens on a TCP
 * port of the loopback address, which every app may reach, and the app and the
 * helper each prove they hold the app's key (HMAC-SHA256 over the other's
 * random challenge) before a line goes. The key is the app's, kept in its
 * private files and given to the helper on its command line (the shell's and
 * root's to read, no app's: Android hides other users' processes). The app's
 * uid is also its Linux guest's, which could read the key: as with the stream
 * itself, a computer that can open the phone, the app and its Linux are
 * trusted alike; nothing else on the phone is.
 *
 * <p><b>The wire</b>, a line each way, after the handshake:
 * <pre>
 *                      ← helper 1 &lt;challenge&gt;
 *   → app &lt;proof&gt; &lt;challenge&gt;
 *                      ← ok &lt;proof&gt; on|off &lt;sdk&gt;   (or the end: a wrong proof)
 *   → off              ← off | error &lt;why&gt;      the panel dark, the phone still awake
 *   → on               ← on | error &lt;why&gt;       the person at the computer asked: lit
 *   → restore          ← on | error &lt;why&gt;       a session over: the panel as it was found
 *                                                (protocol 2; an older helper is told to go)
 *   → forget           ← on                     the computer is about to put the phone to sleep
 *                                                (its lock key): the panel is Android's
 *                      ← asleep                 (unasked) the phone fell asleep while dark: a person
 *                                                pressed its power button, and it was woken again
 *   → touch d|m|u x y                           a finger, in the screen's pixels (no answer)
 *   → scroll x y h v                            the wheel at x, y: AXIS_HSCROLL, AXIS_VSCROLL
 *   → key d|u &lt;keycode&gt; &lt;meta&gt;                a key, as KeyEvent has it
 *   → project on|off   ← project on|off | error &lt;why&gt;
 *                                                Easy access: this app's PROJECT_MEDIA allowed, or
 *                                                back to Android's own default (protocol 3)
 *   → link 1           ← link ok | link no &lt;why&gt;  the phone's texts for its own Linux: from "ok" on this
 *                                                connection is theirs ({@link #LINK})
 *   → unlink           ← unlink ok              they are switched off: nothing of them stays here
 *   → pair &lt;name&gt; &lt;password&gt;   ← pair ok &lt;port&gt; switched|was-on | pair no &lt;why&gt;  the app pairs
 *                                                with this phone's Wireless debugging, with no code to
 *                                                type; switched: it went on for that
 *   → unpair           ← unpair ok              done with that
 *   → wireless-off     ← wireless-off ok | wireless-off no &lt;why&gt;  Wireless debugging off, which the
 *                                                app had switched on and may not switch off any more
 *   → wifi-trusted     ← wifi-trusted yes|no|unknown  whether Android would switch Wireless debugging
 *                                                on for this Wi-Fi without asking the person
 *   → unpair-key &lt;fingerprint&gt;   ← unpair-key ok | unpair-key no &lt;why&gt;  the app's own key taken off the
 *                                                phone's list of paired computers, and no other
 *   → has-key &lt;fingerprint&gt;   ← has-key yes | has-key no | has-key ? &lt;why&gt;  whether it is there still
 *   → quit             ← bye                    an app with a newer helper: this one goes
 * </pre>
 * link, unlink and the six about pairing and Wireless debugging are there only
 * in the launcher that the desktop app installs: LinuxOnDroid, and the launcher
 * from Google Play, have no such classes and answer them "error unknown".
 * The handshake's three lines never change, whatever the version, so any
 * app can tell any helper to go.
 *
 * <p><b>Never left dark.</b> POWER_MODE_OFF is not sleep: Android still
 * believes the screen is on, so a panel left dark would look like a broken
 * phone. The panel is lit again when the app's connection ends for any reason
 * (the app's session over, the app killed or updated: the kernel closes the
 * socket either way), on {@code on}, and on {@code --quit}. A press of the
 * phone's power button while it is dark puts the phone to sleep, and the
 * helper wakes it at once ({@link #lookAwake}), so the press brings the screen
 * back as a person expects. A sleep the computer asks for itself is said first
 * ({@code forget}) and left alone. A finger down when the connection that put
 * it down ends is lifted; another connection's end (Settings' one question,
 * {@link PhoneHelperLink#askOnce}) leaves a computer's finger where it is.
 *
 * <p><b>Someone else's dark screen.</b> Another tool may have the panel dark
 * already when a computer asks for it (an Open Android DeX desktop's or
 * scrcpy's screen off: the same power mode). The helper asks SurfaceFlinger
 * first ({@link Power#lit}); a panel found dark is left dark when the session
 * ends ({@code restore}, the connection's end, {@code --quit}), so ending a
 * session never undoes that tool's screen off. Only the person's own
 * {@code on} lights it. A panel a helper of this app left dark (it died
 * before lighting it again) is told apart by a mark on the phone
 * ({@link Power#markedDark}): that one is lit again as before.
 */
public final class PhoneHelper {

    /**
     * The wire's version: what the helper's first line says. A change that
     * breaks it bumps it. 2 (2026-11-23): {@code restore}, and a panel found
     * dark left so. A version-1 helper an update left running would light that
     * panel, so the app tells it to go ({@link PhoneHelperLink}) and the new
     * one starts. 3 (2026-11-24): {@code project}, Easy access; a version-2
     * helper would answer it "error unknown", so it is told to go the same way.
     */
    static final int PROTOCOL = 3;
    /**
     * The phone's texts for its own Linux, by name: these classes are in the
     * launcher that the desktop app installs, and in no other app that this
     * file goes into.
     */
    private static final String LINK = "com.ccrstech.openandroiddex.launcher.phonelink.shell.LinkShell";
    /** The lines that are theirs. */
    private static final Pattern LINK_LINE = Pattern.compile("link 1|unlink|pair .*|unpair|wireless-off|wifi-trusted|(unpair-key|has-key) .*");
    /** The helper's own socket, for the shell only: one helper at a time, and its goodbye. */
    static final String LOCK_SUFFIX = ".helper-own";

    /** android.view.SurfaceControl power modes. */
    private static final int POWER_MODE_OFF = 0;
    private static final int POWER_MODE_NORMAL = 2;
    private static final int SHELL_UID = 2000;
    private static final int ROOT_UID = 0;
    /** How often a dark panel's phone is asked whether it is still awake. */
    private static final long AWAKE_LOOK_MS = 300;
    /** A connection that has not proved itself by then is dropped. */
    private static final int HANDSHAKE_MS = 3000;
    /** A helper that has not answered the shell by then is not going to. */
    private static final int OWN_MS = 5000;

    private final String pkg;
    private final Power power;
    private final Input input;
    /** This app's own app-op, as the shell sets it; null where none may be set (most tests). */
    private final Ops ops;
    private final Object lock = new Object();
    /** The connection that made the panel dark, or null: only its end lights the panel again. */
    private Conn owner;
    /**
     * The panel was dark already when {@link #owner} asked (someone else's
     * screen off): an end of the session leaves it dark. Under lock.
     */
    private boolean foundDark;
    private volatile boolean quitting;
    /** The finger, while one is down: when it went down. Input's own. */
    private long touchDownAt = -1;
    private float touchX, touchY;
    /** The connection that put the finger down: only its end lifts the finger. Input's own. */
    private Conn fingerOf;
    /** What was put in, for {@code --state}: presses, scrolls and key events. */
    private volatile int touches, scrolls, keys;

    /** The panel's power, and whether Android has the phone awake: SurfaceControl's here, a stand-in in tests. */
    interface Power {
        void set(boolean on) throws Exception;

        boolean awake();

        /** Wakes the phone as its power button would (Android lights the panel itself then). */
        void wake();

        /** Whether a built-in panel is lit now (SurfaceFlinger's power mode); null when that cannot be told. */
        Boolean lit();

        /** A helper of this app made the panel dark and none lit it since (it died first): this boot's mark. */
        boolean markedDark();

        /** That mark set (a helper made the panel dark) or cleared (lit again, or Android's again). */
        void markDark(boolean dark);
    }

    /** Where input events go: InputManager's injectInputEvent here, a list in tests. */
    interface Input {
        boolean inject(InputEvent e);
    }

    /** This app's own screen-sharing app-op (PROJECT_MEDIA): Android's {@code cmd appops} here, a stand-in in tests. */
    interface Ops {
        /**
         * {@code pkg}'s PROJECT_MEDIA allowed ({@code on}) or back to
         * Android's own default, read back after: null once Android says so,
         * else why not.
         */
        String project(String pkg, boolean on);
    }

    /** A helper that sets no app-op: the tests that are about the panel and input. */
    PhoneHelper(String pkg, Power power, Input input) {
        this(pkg, power, input, null);
    }

    PhoneHelper(String pkg, Power power, Input input, Ops ops) {
        this.pkg = pkg;
        this.power = power;
        this.input = input;
        this.ops = ops;
    }

    public static void main(String[] args) {
        if (args.length > 0 && ("--quit".equals(args[0]) || "--state".equals(args[0]))) {
            String pkg = args.length > 1 ? args[1] : "com.ccrstech.linuxondroid";
            System.out.println("helper: " + say(pkg + LOCK_SUFFIX, args[0].substring(2)));
            return;
        }
        boolean register = args.length == 2 && "--register".equals(args[1]);
        if (args.length < 3 && !register) {
            System.out.println("helper: usage: PhoneHelper <package> <port> <key> | PhoneHelper <package> --register");
            return;
        }
        String pkg = args[0];
        LocalServerSocket own = own(pkg);
        if (own == null) return;
        ServerSocket server;
        byte[] key;
        if (register) {
            // Started by the app itself, through the phone's own Wireless
            // debugging (PhoneHelperStart): nobody gave a port or a key, and the
            // adb link that started this carried none (it may not even have been
            // adbd's). The helper makes both and hands them to the app through
            // Android (PhoneHelperDoor), which tells the app who is calling.
            SecureRandom r = new SecureRandom();
            server = null;
            for (int i = 0; i < 40 && server == null; i++) {
                try {
                    server = new ServerSocket(42000 + r.nextInt(7000), 4, InetAddress.getLoopbackAddress());
                } catch (IOException taken) {
                    // another port
                }
            }
            if (server == null) {
                System.out.println("helper: no free port");
                return;
            }
            byte[] kb = new byte[32];
            r.nextBytes(kb);
            String k = hex(kb);
            String refused = tellApp(pkg, server.getLocalPort() + " " + k);
            if (refused != null) {
                System.out.println("helper: the app did not take the key (" + refused + ")");
                return;
            }
            key = k.getBytes(StandardCharsets.UTF_8);
        } else {
            int port = Integer.parseInt(args[1]);
            key = args[2].getBytes(StandardCharsets.UTF_8);
            try {
                server = new ServerSocket(port, 4, InetAddress.getLoopbackAddress());
            } catch (IOException e) {
                System.out.println("helper: port " + port + " is taken (" + e.getMessage() + ")");
                return;
            }
        }
        int port = server.getLocalPort();
        PhoneHelper h = new PhoneHelper(pkg, new Panel(pkg), new Injector(), new ShellOps());
        System.out.println("helper: ready for " + pkg + " on Android " + Build.VERSION.SDK_INT + ", port " + port);
        System.out.flush();
        Thread shell = new Thread(() -> h.serveOwn(own), "helper-own");
        shell.setDaemon(true);
        shell.start();
        Thread watch = new Thread(h::watchAwake, "helper-awake");
        watch.setDaemon(true);
        watch.start();
        h.serveApp(server, key);
    }

    /**
     * The name only one helper of {@code pkg} can have; null when another has
     * it and stays. In the app that has {@link #LINK} the other one goes: once
     * the app's data was cleared, or the app was installed anew, the app no
     * longer has the key to that one, which would keep out every new one until
     * the phone restarts.
     */
    private static LocalServerSocket own(String pkg) {
        String name = pkg + LOCK_SUFFIX, taken = null;
        for (int i = 0; i < 20; i++) {
            try {
                return new LocalServerSocket(name);
            } catch (IOException e) {
                taken = e.getMessage();
            }
            if (i == 0 && !(hasLink() && "bye".equals(say(name, "quit")))) break;
            sleep(100);
        }
        System.out.println("helper: already running (" + taken + ")");
        return null;
    }

    // ── the app ──

    private void serveApp(ServerSocket server, byte[] key) {
        while (!quitting) {
            Socket s;
            try {
                s = server.accept();
            } catch (IOException e) {
                break;
            }
            Thread t = new Thread(() -> {
                Conn c = handshake(s, key);
                if (c != null) run(c);
            }, "helper-app");
            t.setDaemon(true);
            t.start();
        }
        lightBeforeGoing();
        System.exit(0);
    }

    /** The app's proof of the key, and the helper's back; null (and the socket closed) for anything else. Package-private for the tests. */
    Conn handshake(Socket s, byte[] key) {
        try {
            s.setSoTimeout(HANDSHAKE_MS);
            s.setTcpNoDelay(true);
            Conn c = new Conn(s.getInputStream(), s.getOutputStream(), s);
            String mine = challenge();
            c.say("helper " + PROTOCOL + " " + mine);
            BufferedReader in = c.reader();
            String line = in.readLine();
            String[] w = line == null ? new String[0] : line.split(" ");
            if (w.length != 3 || !"app".equals(w[0]) || !same(w[1], proof(key, "app", mine))) {
                System.out.println("helper: a connection without the app's key");
                s.close();
                return null;
            }
            c.say("ok " + proof(key, "helper", w[2]) + " " + (isDark() ? "off" : "on") + " " + Build.VERSION.SDK_INT);
            s.setSoTimeout(0);
            return c;
        } catch (Exception e) {
            try {
                s.close();
            } catch (IOException ignored) {
            }
            return null;
        }
    }

    /** One connection: its lines until it ends, then the panel lit again if it made it dark. */
    private void run(Conn c) {
        try {
            String line;
            BufferedReader in = c.reader();
            while ((line = in.readLine()) != null) {
                String reply = handle(c, line.trim());
                if (reply != null) c.say(reply);
                if ("link ok".equals(reply)) {
                    linked("serve", new Class<?>[]{InputStream.class, OutputStream.class}, c.in, c.out);
                    break;
                }
                if (quitting) {
                    System.out.println("helper: quit by the app");
                    System.out.flush();
                    System.exit(0);
                }
            }
        } catch (IOException ignored) {
            // the app went: the same as a goodbye
        } finally {
            ended(c);
            c.close();
        }
    }

    /** One line from {@code c}: the answer to send, or null for none. Package-private for the tests. */
    String handle(Conn c, String line) {
        if (line.startsWith("touch ") || line.startsWith("scroll ") || line.startsWith("key ")) {
            try {
                inputLine(c, line);
            } catch (RuntimeException e) {
                // A malformed line is dropped: input has no answers.
            }
            return null;
        }
        if (line.startsWith("project ")) return project(line.substring("project ".length()));
        if (LINK_LINE.matcher(line).matches()) {
            Object said = linked("verb", new Class<?>[]{String.class, String.class}, pkg, line);
            return said != null ? (String) said : unknown(line);
        }
        switch (line) {
            case "off":
                synchronized (lock) {
                    if (!power.awake()) return "error asleep";
                    if (owner == null) {
                        // Dark already, and not by a helper of this app: another tool's screen off
                        // (a DeX desktop's, scrcpy's). Kept dark while asked, and left so after.
                        foundDark = Boolean.FALSE.equals(power.lit()) && !power.markedDark();
                    }
                    if (!foundDark) {
                        try {
                            power.set(false);
                        } catch (Throwable t) {
                            return "error " + oneLine(t);
                        }
                        power.markDark(true);
                    }
                    owner = c;
                    // The watch sleeps while nothing is dark.
                    lock.notifyAll();
                }
                return "off";
            case "on":
                // The person at the computer asked for the screen: lit, whoever made it dark first.
                synchronized (lock) {
                    if (owner != null) {
                        try {
                            if (power.awake()) power.set(true);
                        } catch (Throwable t) {
                            return "error " + oneLine(t);
                        }
                        power.markDark(false);
                        owner = null;
                        foundDark = false;
                    }
                }
                return "on";
            case "restore":
                // A session over (its window closed, its computer gone): the panel as it was
                // found, lit again only if this helper made it dark.
                if (!lightIfOurs()) return "error the panel could not be lit again";
                return "on";
            case "forget":
                synchronized (lock) {
                    owner = null;
                    foundDark = false;
                    power.markDark(false);
                }
                return "on";
            case "quit":
                // An app with a newer helper than this one: this one goes (its panel lit), and the
                // computer is shown the command for the new one. The handshake never changes, so
                // any later app can say this to any earlier helper.
                quitting = true;
                lightBeforeGoing();
                liftFinger();
                return "bye";
            default:
                return unknown(line);
        }
    }

    /** By its first word: what stands behind it may be a password, and answers are written down. */
    private static String unknown(String line) {
        return "error unknown " + line.split(" ", 2)[0];
    }

    /** Whether this app is the one with {@link #LINK}. */
    private static boolean hasLink() {
        try {
            Class.forName(LINK);
            return true;
        } catch (ClassNotFoundException | LinkageError e) {
            return false;
        }
    }

    /** One of {@link #LINK}' own methods; null where this app has no such class. */
    private static Object linked(String method, Class<?>[] types, Object... args) {
        try {
            return Class.forName(LINK).getMethod(method, types).invoke(null, args);
        } catch (ReflectiveOperationException | LinkageError e) {
            return null;
        }
    }

    /**
     * Easy access: this app's own PROJECT_MEDIA allowed ("on") or back to
     * Android's default ("off"). Nothing else is ever set: no other op, no
     * other app, no other mode, whatever the line says.
     */
    private String project(String word) {
        boolean on;
        if ("on".equals(word)) {
            on = true;
        } else if ("off".equals(word)) {
            on = false;
        } else {
            return "error unknown project " + word;
        }
        if (ops == null) return "error no app-ops here";
        String why;
        try {
            why = ops.project(pkg, on);
        } catch (Throwable t) {
            why = oneLine(t);
        }
        if (why != null) return "error " + why.replace('\r', ' ').replace('\n', ' ').trim();
        System.out.println("helper: easy access " + word + " for " + pkg);
        System.out.flush();
        return "project " + word;
    }

    /**
     * {@code c} ended: the panel lit again if {@code c} made it dark, and a
     * finger {@code c} left down lifted. Should lighting fail, the panel stays
     * on record as {@code c}'s, and {@link #relightLeft} tries again.
     */
    void ended(Conn c) {
        c.gone = true;
        liftFingerOf(c);
        synchronized (lock) {
            // Under the lock throughout: a new connection darkening the panel meanwhile keeps it dark.
            if (owner == c) lightIfOurs();
        }
    }

    boolean isDark() {
        synchronized (lock) {
            return owner != null;
        }
    }

    /**
     * Lights the panel again if it is dark because of us and Android still has
     * the phone awake. The record of who darkened it goes only once that worked
     * (or Android has the phone asleep, and the panel is Android's): after a
     * failure the panel is still ours to light, a new connection is told it is
     * dark, and {@link #relightLeft} tries again. A panel that was dark already
     * when asked ({@link #foundDark}) is not ours: left dark, only the record
     * goes.
     *
     * @return true when no panel of ours is left dark
     */
    private boolean lightIfOurs() {
        synchronized (lock) {
            if (owner == null) return true;
            if (!foundDark) {
                try {
                    if (power.awake()) power.set(true);
                } catch (Throwable t) {
                    System.out.println("helper: could not light the panel again (" + t + "), trying again");
                    return false;
                }
                power.markDark(false);
            }
            owner = null;
            foundDark = false;
            return true;
        }
    }

    /**
     * A panel left dark by a connection that has ended, because lighting it
     * failed then: tried again, at each look of the watch (every
     * {@link #AWAKE_LOOK_MS}). Package-private for the tests.
     */
    void relightLeft() {
        synchronized (lock) {
            if (owner != null && owner.gone) lightIfOurs();
        }
    }

    /** This helper goes, so nothing tries again after it: lighting the panel is tried a few times first. */
    private void lightBeforeGoing() {
        for (int i = 0; i < 5 && !lightIfOurs(); i++) sleep(200);
    }

    /**
     * While the panel is dark: Android putting the phone to sleep makes the
     * panel Android's again, and the connection that made it dark is told.
     * That sleep is a person's press of the power button (the computer's own
     * lock key says {@code forget} first): the person wanted the screen ON,
     * which it looked as if it was not, so the phone is woken again at once
     * and that one press brings the screen back. Without this the first press
     * would only put to sleep a phone that looked asleep already.
     */
    private void watchAwake() {
        while (!quitting) {
            synchronized (lock) {
                try {
                    // Nothing of anybody's is dark: nothing to look after, for days maybe.
                    while (owner == null) lock.wait();
                } catch (InterruptedException e) {
                    return;
                }
            }
            sleep(AWAKE_LOOK_MS);
            lookAwake();
            relightLeft();
        }
    }

    /** Package-private for the tests. */
    void lookAwake() {
        Conn told;
        synchronized (lock) {
            if (owner == null) return;
            boolean awake;
            try {
                awake = power.awake();
            } catch (Throwable t) {
                return;
            }
            if (awake) return;
            told = owner;
            owner = null;
            foundDark = false;
            // Asleep: the panel is Android's, which lights it when the phone wakes.
            power.markDark(false);
        }
        try {
            power.wake();
        } catch (Throwable t) {
            System.out.println("helper: could not wake the phone (" + t + ")");
        }
        told.say("asleep");
    }

    // ── input ──

    private synchronized void inputLine(Conn c, String line) {
        String[] w = line.split(" ");
        long now = SystemClock.uptimeMillis();
        switch (w[0]) {
            case "touch": {
                char a = w[1].charAt(0);
                float x = Float.parseFloat(w[2]), y = Float.parseFloat(w[3]);
                int action;
                if (a == 'd') {
                    // A finger still down (its up lost) is lifted before the next goes down.
                    liftFinger();
                    touchDownAt = now;
                    fingerOf = c;
                    touches++;
                    action = MotionEvent.ACTION_DOWN;
                } else if (touchDownAt < 0) {
                    return;
                } else {
                    action = a == 'u' ? MotionEvent.ACTION_UP : MotionEvent.ACTION_MOVE;
                }
                touchX = x;
                touchY = y;
                input.inject(touch(touchDownAt, now, action, x, y));
                if (action == MotionEvent.ACTION_UP) {
                    touchDownAt = -1;
                    fingerOf = null;
                }
                return;
            }
            case "scroll": {
                float x = Float.parseFloat(w[1]), y = Float.parseFloat(w[2]);
                float h = Float.parseFloat(w[3]), v = Float.parseFloat(w[4]);
                MotionEvent.PointerProperties[] pp = {new MotionEvent.PointerProperties()};
                pp[0].id = 0;
                pp[0].toolType = MotionEvent.TOOL_TYPE_MOUSE;
                MotionEvent.PointerCoords[] pc = {new MotionEvent.PointerCoords()};
                pc[0].x = x;
                pc[0].y = y;
                pc[0].setAxisValue(MotionEvent.AXIS_HSCROLL, h);
                pc[0].setAxisValue(MotionEvent.AXIS_VSCROLL, v);
                input.inject(MotionEvent.obtain(now, now, MotionEvent.ACTION_SCROLL, 1, pp, pc, 0, 0,
                        1f, 1f, 0, 0, InputDevice.SOURCE_MOUSE, 0));
                scrolls++;
                return;
            }
            case "key": {
                int action = "d".equals(w[1]) ? KeyEvent.ACTION_DOWN : KeyEvent.ACTION_UP;
                int code = Integer.parseInt(w[2]);
                int meta = w.length > 3 ? Integer.parseInt(w[3]) : 0;
                input.inject(new KeyEvent(now, now, action, code, 0, meta, KeyCharacterMap.VIRTUAL_KEYBOARD,
                        0, 0, InputDevice.SOURCE_KEYBOARD));
                keys++;
                return;
            }
            default:
        }
    }

    /** A finger down with no up: lifted where it was (the app went mid-touch). */
    private synchronized void liftFinger() {
        if (touchDownAt < 0) return;
        input.inject(touch(touchDownAt, SystemClock.uptimeMillis(), MotionEvent.ACTION_UP, touchX, touchY));
        touchDownAt = -1;
        fingerOf = null;
    }

    /** The finger lifted if {@code c} put it down: a connection that pressed nothing lifts nothing when it ends. */
    private synchronized void liftFingerOf(Conn c) {
        if (fingerOf == c) liftFinger();
    }

    private static MotionEvent touch(long downAt, long now, int action, float x, float y) {
        MotionEvent.PointerProperties[] pp = {new MotionEvent.PointerProperties()};
        pp[0].id = 0;
        pp[0].toolType = MotionEvent.TOOL_TYPE_FINGER;
        MotionEvent.PointerCoords[] pc = {new MotionEvent.PointerCoords()};
        pc[0].x = x;
        pc[0].y = y;
        pc[0].pressure = action == MotionEvent.ACTION_UP ? 0f : 1f;
        pc[0].size = 1f;
        return MotionEvent.obtain(downAt, now, action, 1, pp, pc, 0, 0, 1f, 1f, 0, 0,
                InputDevice.SOURCE_TOUCHSCREEN, 0);
    }

    // ── the key ──

    /** A fresh random challenge, as hex. */
    static String challenge() {
        byte[] b = new byte[16];
        new SecureRandom().nextBytes(b);
        return hex(b);
    }

    /** HMAC-SHA256 of who says it and the other side's challenge, under the key, as hex. Package-private for the link and the tests. */
    static String proof(byte[] key, String who, String challenge) {
        try {
            Mac mac = Mac.getInstance("HmacSHA256");
            mac.init(new SecretKeySpec(key, "HmacSHA256"));
            return hex(mac.doFinal((who + " " + challenge).getBytes(StandardCharsets.UTF_8)));
        } catch (Exception e) {
            throw new IllegalStateException(e);
        }
    }

    /** The same proof, compared in constant time. */
    static boolean same(String a, String b) {
        return a != null && b != null && MessageDigest.isEqual(
                a.getBytes(StandardCharsets.UTF_8), b.getBytes(StandardCharsets.UTF_8));
    }

    private static String hex(byte[] b) {
        StringBuilder s = new StringBuilder(b.length * 2);
        for (byte x : b) s.append(String.format("%02x", x & 0xff));
        return s.toString();
    }

    /**
     * The port and the key told to the app's door ({@link PhoneHelperDoor})
     * with Android's own {@code content call}, run as this helper's user:
     * Android gives the door the caller's uid, and the door takes a key from
     * the shell or root only. Null once the door took them; else what went
     * wrong.
     */
    static String tellApp(String pkg, String portAndKey) {
        try {
            Process p = new ProcessBuilder("content", "call", "--uri", "content://" + pkg + PhoneHelperDoor.SUFFIX,
                    "--method", PhoneHelperDoor.METHOD, "--arg", portAndKey).redirectErrorStream(true).start();
            StringBuilder said = new StringBuilder();
            Thread read = new Thread(() -> {
                try (BufferedReader in = new BufferedReader(new InputStreamReader(p.getInputStream(), StandardCharsets.UTF_8))) {
                    String line;
                    while ((line = in.readLine()) != null && said.length() < 4000) said.append(line).append('\n');
                } catch (IOException ignored) {
                    // ended
                }
            }, "helper-tell");
            read.setDaemon(true);
            read.start();
            if (!p.waitFor(20, java.util.concurrent.TimeUnit.SECONDS)) {
                p.destroy();
                return "no answer from the app";
            }
            read.join(2000);
            String out = said.toString().trim();
            return out.contains(PhoneHelperDoor.METHOD + "=" + PhoneHelperDoor.OK) ? null : out;
        } catch (Exception e) {
            return e.toString();
        }
    }

    // ── the helper's own socket: its goodbye and its state, from the shell ──

    private void serveOwn(LocalServerSocket own) {
        while (!quitting) {
            try (LocalSocket s = own.accept()) {
                int uid = s.getPeerCredentials().getUid();
                if (uid != SHELL_UID && uid != ROOT_UID) continue;
                BufferedReader in = new BufferedReader(new InputStreamReader(s.getInputStream(), StandardCharsets.UTF_8));
                String line = in.readLine();
                OutputStream out = s.getOutputStream();
                if ("quit".equals(line)) {
                    quitting = true;
                    lightIfOurs();
                    liftFinger();
                    out.write("bye\n".getBytes(StandardCharsets.UTF_8));
                    out.flush();
                    System.out.println("helper: quit");
                    System.out.flush();
                    System.exit(0);
                }
                boolean found;
                synchronized (lock) {
                    found = foundDark;
                }
                out.write(("panel " + (isDark() ? "off" : "on") + " touches " + touches + " scrolls " + scrolls
                        + " keys " + keys + " path " + Panel.path + " found " + (found ? "dark" : "lit")
                        + "\n").getBytes(StandardCharsets.UTF_8));
            } catch (IOException e) {
                sleep(200);
            }
        }
    }

    /** One line to the helper's own socket and its answer: the shell's own client. */
    private static String say(String name, String line) {
        try (LocalSocket s = new LocalSocket()) {
            s.connect(new LocalSocketAddress(name, LocalSocketAddress.Namespace.ABSTRACT));
            s.setSoTimeout(OWN_MS);
            // Any app can take a name, and none can be the shell.
            int uid = s.getPeerCredentials().getUid();
            if (uid != SHELL_UID && uid != ROOT_UID) return "no helper running (an app has its name)";
            s.getOutputStream().write((line + "\n").getBytes(StandardCharsets.UTF_8));
            return new BufferedReader(new InputStreamReader(s.getInputStream(), StandardCharsets.UTF_8)).readLine();
        } catch (IOException e) {
            return "no helper running (" + e.getMessage() + ")";
        }
    }

    // ── the panel and input themselves, as the shell ──

    /** SurfaceControl's power mode on every built-in panel, and PowerManager's awake. */
    static final class Panel implements Power {
        private final String pkg;
        private Class<?> displayControl;
        private boolean displayControlResolved;
        private Object powerManager;
        /** Where the panel's tokens came from, for {@code --state}: SurfaceControl, DisplayControl, or a single display's call. */
        static volatile String path = "not-yet";

        Panel(String pkg) {
            this.pkg = pkg;
        }

        /**
         * SurfaceFlinger's own power mode for the built-in panels, the one
         * SurfaceControl sets (Android's PowerManager and DisplayManager still
         * say "on" while another tool keeps the panel dark). About 15 ms on
         * Android 17, 40 ms on Android 10 (whose dumpsys has no --displays
         * and prints everything); unknown after 1.5 s, well inside the app's
         * 3 s wait for an answer.
         */
        @Override
        public Boolean lit() {
            String dump = run(1500, "dumpsys", "SurfaceFlinger", "--displays");
            return dump == null ? null : litIn(dump);
        }

        /** The mark: a file of the shell's own, holding this boot's id, so a restart of the phone forgets it. */
        private File mark() {
            return new File("/data/local/tmp/" + pkg + ".panel-dark");
        }

        @Override
        public boolean markedDark() {
            File f = mark();
            if (!f.isFile()) return false;
            try (BufferedReader in = new BufferedReader(new InputStreamReader(new FileInputStream(f), StandardCharsets.UTF_8))) {
                return bootId().equals(String.valueOf(in.readLine()).trim());
            } catch (IOException e) {
                return false;
            }
        }

        @Override
        public void markDark(boolean dark) {
            File f = mark();
            if (!dark) {
                if (f.exists() && !f.delete()) System.out.println("helper: the dark panel's mark stays (" + f + ")");
                return;
            }
            try (OutputStream out = new FileOutputStream(f)) {
                out.write((bootId() + "\n").getBytes(StandardCharsets.UTF_8));
            } catch (IOException e) {
                System.out.println("helper: no mark for the dark panel (" + e + ")");
            }
        }

        private static String bootId() {
            try (BufferedReader in = new BufferedReader(new InputStreamReader(
                    new FileInputStream("/proc/sys/kernel/random/boot_id"), StandardCharsets.UTF_8))) {
                return String.valueOf(in.readLine()).trim();
            } catch (IOException e) {
                return "";
            }
        }

        @Override
        public synchronized void set(boolean on) throws Exception {
            Class<?> sc = Class.forName("android.view.SurfaceControl");
            int mode = on ? POWER_MODE_NORMAL : POWER_MODE_OFF;
            IBinder[] tokens = tokens(sc);
            if (tokens.length == 0) throw new IllegalStateException("no panel found");
            Method m = sc.getMethod("setDisplayPowerMode", IBinder.class, int.class);
            for (IBinder t : tokens) m.invoke(null, t, mode);
        }

        @Override
        public void wake() {
            // KEYCODE_WAKEUP, as adb's own `input keyevent` sends it: the same on every Android version.
            try {
                Process p = Runtime.getRuntime().exec(new String[]{"input", "keyevent", "224"});
                p.waitFor();
            } catch (Exception e) {
                throw new IllegalStateException(e);
            }
        }

        @Override
        public synchronized boolean awake() {
            try {
                if (powerManager == null) {
                    IBinder b = (IBinder) Class.forName("android.os.ServiceManager")
                            .getMethod("getService", String.class).invoke(null, "power");
                    powerManager = Class.forName("android.os.IPowerManager$Stub")
                            .getMethod("asInterface", IBinder.class).invoke(null, b);
                }
                return (Boolean) powerManager.getClass().getMethod("isInteractive").invoke(powerManager);
            } catch (Throwable t) {
                // Unknown: taken as awake, so a dark panel is still lit again at the end.
                return true;
            }
        }

        /**
         * The built-in panels' tokens. Android 14 moved the two lookups out of
         * SurfaceControl into DisplayControl, in services.jar; which build has
         * which is a per-build fact, so SurfaceControl is asked first. The same
         * order as openandroiddex-wmd's Screen and scrcpy's Device.
         */
        private IBinder[] tokens(Class<?> sc) throws Exception {
            IBinder[] found = tokensFrom(sc);
            if (found.length > 0) {
                path = "SurfaceControl:" + found.length;
                return found;
            }
            Class<?> dc = displayControl();
            if (dc != null) {
                found = tokensFrom(dc);
                if (found.length > 0) {
                    path = "DisplayControl:" + found.length;
                    return found;
                }
            }
            // Android 10 to 13: the one built-in display.
            try {
                IBinder t = (IBinder) sc.getMethod("getInternalDisplayToken").invoke(null);
                if (t != null) {
                    path = "getInternalDisplayToken";
                    return new IBinder[]{t};
                }
            } catch (NoSuchMethodException ignored) {
            }
            // Android 8 and 9.
            try {
                IBinder t = (IBinder) sc.getMethod("getBuiltInDisplay", int.class).invoke(null, 0);
                if (t != null) {
                    path = "getBuiltInDisplay";
                    return new IBinder[]{t};
                }
            } catch (NoSuchMethodException ignored) {
            }
            path = "none";
            return new IBinder[0];
        }

        private static IBinder[] tokensFrom(Class<?> owner) {
            try {
                Method ids = owner.getMethod("getPhysicalDisplayIds");
                Method token = owner.getMethod("getPhysicalDisplayToken", long.class);
                long[] all = (long[]) ids.invoke(null);
                if (all == null) return new IBinder[0];
                List<IBinder> out = new ArrayList<>();
                for (long id : all) {
                    IBinder t = (IBinder) token.invoke(null, id);
                    if (t != null) out.add(t);
                }
                return out.toArray(new IBinder[0]);
            } catch (Throwable t) {
                return new IBinder[0];
            }
        }

        /**
         * {@code com.android.server.display.DisplayControl}, loaded from
         * services.jar, its JNI in libandroid_servers bound to that loader by
         * hand (loadLibrary0 is given the class, not a ClassLoader).
         *
         * <p>Lint's BlockedPrivateApi is about an app's own process, which
         * Android holds to the app's target SDK. This runs only in the
         * helper, an app_process the shell starts (never in the app), which
         * no target SDK governs: the way scrcpy's server reaches the same
         * class.
         */
        @android.annotation.SuppressLint("BlockedPrivateApi")
        private Class<?> displayControl() {
            if (displayControlResolved) return displayControl;
            displayControlResolved = true;
            try {
                Method create = Class.forName("com.android.internal.os.ClassLoaderFactory").getMethod(
                        "createClassLoader", String.class, String.class, String.class,
                        ClassLoader.class, int.class, boolean.class, String.class);
                ClassLoader loader = (ClassLoader) create.invoke(null, "/system/framework/services.jar",
                        null, null, ClassLoader.getSystemClassLoader(), 0, true, null);
                Class<?> found = loader.loadClass("com.android.server.display.DisplayControl");
                Method load = Runtime.class.getDeclaredMethod("loadLibrary0", Class.class, String.class);
                load.setAccessible(true);
                load.invoke(Runtime.getRuntime(), found, "android_servers");
                displayControl = found;
            } catch (Throwable t) {
                System.out.println("helper: no DisplayControl (" + t + ")");
            }
            return displayControl;
        }
    }

    /** InputManager's injectInputEvent, as the shell may call it: InputManagerGlobal from Android 14. */
    static final class Injector implements Input {
        private Object manager;
        private Method inject;

        @Override
        public synchronized boolean inject(InputEvent e) {
            try {
                if (inject == null) {
                    try {
                        manager = Class.forName("android.hardware.input.InputManagerGlobal")
                                .getMethod("getInstance").invoke(null);
                    } catch (ClassNotFoundException old) {
                        manager = Class.forName("android.hardware.input.InputManager")
                                .getMethod("getInstance").invoke(null);
                    }
                    inject = manager.getClass().getMethod("injectInputEvent", InputEvent.class, int.class);
                }
                // INJECT_INPUT_EVENT_MODE_ASYNC: a finger's moves never wait on the app they reach.
                return (Boolean) inject.invoke(manager, e, 0);
            } catch (Throwable t) {
                System.out.println("helper: input refused (" + t + ")");
                return false;
            }
        }
    }

    // ── Easy access: this app's PROJECT_MEDIA, as the shell sets it ──

    /**
     * Android's {@code cmd appops}, as adb's own shell runs it, for one op
     * only. "Off" is {@code ignore}, PROJECT_MEDIA's own default, never the
     * word {@code default}: Android keeps "default" as a mode of its own
     * (MODE_DEFAULT) for an op whose default is something else, and a mode
     * for the whole app's uid wins over the app's own. Seen on a Galaxy S25
     * Ultra (Android 17), 2026-11-24: {@code set --uid ... default} left
     * "Uid mode: PROJECT_MEDIA: default" behind, which overrode the app's
     * "allow"; {@code ignore} took the uid's line away again. So a uid mode,
     * which only a person at a computer would have set, is cleared first, and
     * Android's answer is read back after every change.
     */
    static final class ShellOps implements Ops {
        private static final String OP = "PROJECT_MEDIA";
        /**
         * All of one change, at most: up to seven of Android's commands
         * (about 0.1 s each on the S25). Well inside the app's own wait
         * (PhoneEasyAccess), so a helper that runs always answers before the
         * app gives up, and never changes the op after the app said it did not.
         */
        static final long BUDGET_MS = 12_000;
        /** One command, at most. */
        private static final long COMMAND_MS = 5_000;

        /** A shell command's output, or null if it did not end within {@code ms}: {@link PhoneHelper#run} here, a stand-in in tests. */
        interface Shell {
            String run(long ms, String... cmd);
        }

        private final Shell shell;
        private final long budgetMs;
        /** When this change must be over (System.nanoTime): set at its start. */
        private long until;

        ShellOps() {
            this(PhoneHelper::run, BUDGET_MS);
        }

        ShellOps(Shell shell, long budgetMs) {
            this.shell = shell;
            this.budgetMs = budgetMs;
        }

        @Override
        public synchronized String project(String pkg, boolean on) {
            until = System.nanoTime() + budgetMs * 1_000_000L;
            String why = clearUid(pkg);
            if (why != null) return why;
            String said = cmd("set", pkg, OP, on ? "allow" : "ignore");
            if (said == null) return noAnswer();
            if (!said.trim().isEmpty()) return said.trim();
            String now = cmd("get", pkg, OP);
            if (now == null) return noAnswer();
            Boolean allowed = allowedIn(now);
            if (allowed == null) return "Android's answer could not be read: " + now.trim();
            return allowed == on ? null : "Android still says " + now.trim();
        }

        /**
         * No mode for the whole uid: "ignore" first (removes the line where
         * that is the op's default, as on Android 17), then "default" (where
         * that one is). Nothing is written when there is no such line.
         */
        private String clearUid(String pkg) {
            String[] words = {"ignore", "default"};
            for (int i = 0; ; i++) {
                String now = cmd("get", pkg, OP);
                if (now == null) return noAnswer();
                if (now.contains("Error")) return now.trim();
                if (uidModeIn(now) == null) return null;
                if (i == words.length) return "a mode for the whole app stays: " + now.trim();
                String said = cmd("set", "--uid", pkg, OP, words[i]);
                if (said == null) return noAnswer();
                if (!said.trim().isEmpty()) return said.trim();
            }
        }

        /**
         * {@code cmd appops <words>}, given what is left of the change's time
         * (and a command's own at most); null when it did not answer in that,
         * or no time is left to ask at all.
         */
        private String cmd(String... words) {
            long left = (until - System.nanoTime()) / 1_000_000L;
            if (left <= 0) return null;
            String[] all = new String[words.length + 2];
            all[0] = "cmd";
            all[1] = "appops";
            System.arraycopy(words, 0, all, 2, words.length);
            return shell.run(Math.min(COMMAND_MS, left), all);
        }

        private String noAnswer() {
            return System.nanoTime() >= until ? "Android's app-ops did not answer in time" : "cmd appops did not answer";
        }
    }

    /**
     * The uid's own mode for PROJECT_MEDIA in {@code cmd appops get}'s answer
     * ("Uid mode: PROJECT_MEDIA: default"), or null with none. Package-private
     * for the tests.
     */
    static String uidModeIn(String answer) {
        for (String line : answer.replace("\r", "").split("\n")) {
            String l = line.trim();
            if (l.startsWith("Uid mode: PROJECT_MEDIA:")) {
                return l.substring("Uid mode: PROJECT_MEDIA:".length()).trim().split("[;\\s]")[0];
            }
        }
        return null;
    }

    /**
     * Whether Android lets PROJECT_MEDIA through for the app, from
     * {@code cmd appops get}'s answer, read the way Android decides: a uid
     * mode wins (Android keeps one only when it is not the op's default),
     * then the app's own ("PROJECT_MEDIA: allow; time=..."), and with
     * neither the op's default, which is not "allow" ("No operations.").
     * Null when the answer is an error. Package-private for the tests.
     */
    static Boolean allowedIn(String answer) {
        if (answer.contains("Error")) return null;
        String uid = uidModeIn(answer);
        if (uid != null) return "allow".equals(uid);
        for (String line : answer.replace("\r", "").split("\n")) {
            String l = line.trim();
            if (l.startsWith("PROJECT_MEDIA:")) {
                return "allow".equals(l.substring("PROJECT_MEDIA:".length()).trim().split("[;\\s]")[0]);
            }
        }
        return false;
    }

    // ── SurfaceFlinger's word on the panel ──

    /** Android 13 and newer: a display's own block, its lines indented under it. */
    private static final Pattern DISPLAY_BLOCK = Pattern.compile("(?m)^Display \\d+[^\\n]*\\n((?:[ \\t]+[^\\n]*(?:\\n|$))*)");
    /** Android 10 to 12: a display's line, and its power mode on the next. */
    private static final Pattern DISPLAY_DEVICE = Pattern.compile("(?m)^\\+ DisplayDevice\\{([^}]*)\\}[^\\n]*\\n[ \\t]*powerMode=(\\w+)");
    private static final Pattern POWER_MODE = Pattern.compile("powerMode=(\\w+)");

    /**
     * From SurfaceFlinger's dump: whether a built-in panel is lit; null when
     * the dump names none. Android 13 and newer ({@code --displays}) give each
     * display a block, "Display &lt;id&gt;", with "connectionType=Internal"
     * and "powerMode=ON" (OFF, DOZE, ...) among its lines. Android 10 to 12
     * know no {@code --displays} and print everything; there a display is
     * "+ DisplayDevice{0, primary, ...}" (Android 11 and 12 add "internal"),
     * and the next line starts "powerMode=2" (Android 10) or "powerMode=On
     * (2)". Package-private for the tests, which hold real phones' dumps.
     */
    static Boolean litIn(String dump) {
        String d = dump.replace("\r", "");
        boolean any = false;
        Matcher block = DISPLAY_BLOCK.matcher(d);
        while (block.find()) {
            String body = block.group(1);
            if (!body.contains("connectionType=Internal")) continue;
            Matcher m = POWER_MODE.matcher(body);
            Boolean on = m.find() ? modeLit(m.group(1)) : null;
            if (on == null) continue;
            if (on) return true;
            any = true;
        }
        Matcher dev = DISPLAY_DEVICE.matcher(d);
        while (dev.find()) {
            // The words before the display's quoted name: "0, primary, " or "0, internal, primary, ".
            String kind = dev.group(1).split("\"")[0].toLowerCase(Locale.ROOT);
            if (!kind.contains("primary") && !kind.contains("internal")) continue;
            Boolean on = modeLit(dev.group(2));
            if (on == null) continue;
            if (on) return true;
            any = true;
        }
        return any ? Boolean.FALSE : null;
    }

    /** A power mode, as a word (ON, Off, DOZE_SUSPEND) or HWC's number: lit or not; null when unknown. */
    private static Boolean modeLit(String mode) {
        switch (mode.toUpperCase(Locale.ROOT)) {
            case "ON":
            case "NORMAL":
            case "ON_SUSPEND":
            case "ONSUSPEND":
            case "2":
            case "4":
                return true;
            case "OFF":
            case "DOZE":
            case "DOZE_SUSPEND":
            case "DOZESUSPEND":
            case "0":
            case "1":
            case "3":
                return false;
            default:
                return null;
        }
    }

    /** A shell command's output (both streams, at most 4 MB), or null if it did not end within {@code ms}. */
    private static String run(long ms, String... cmd) {
        try {
            Process p = new ProcessBuilder(cmd).redirectErrorStream(true).start();
            StringBuilder said = new StringBuilder();
            Thread read = new Thread(() -> {
                char[] buf = new char[8192];
                try (InputStreamReader in = new InputStreamReader(p.getInputStream(), StandardCharsets.UTF_8)) {
                    int n;
                    while ((n = in.read(buf)) > 0) {
                        synchronized (said) {
                            if (said.length() < 4 << 20) said.append(buf, 0, n);
                        }
                    }
                } catch (IOException ignored) {
                    // ended
                }
            }, "helper-run");
            read.setDaemon(true);
            read.start();
            if (!p.waitFor(ms, TimeUnit.MILLISECONDS)) {
                p.destroy();
                return null;
            }
            read.join(Math.max(200, ms / 4));
            synchronized (said) {
                return said.toString();
            }
        } catch (Exception e) {
            return null;
        }
    }

    // ── small things ──

    /** One connection to the app. Package-private for the tests, which make them without a socket. */
    static class Conn {
        private final InputStream in;
        private final OutputStream out;
        private final java.io.Closeable socket;
        private BufferedReader reader;
        /** Ended (the app went): a panel still dark on its account is the watch's to light ({@link #relightLeft}). */
        volatile boolean gone;

        Conn(InputStream in, OutputStream out, java.io.Closeable socket) {
            this.in = in;
            this.out = out;
            this.socket = socket;
        }

        synchronized BufferedReader reader() {
            if (reader == null) reader = new BufferedReader(new InputStreamReader(in, StandardCharsets.UTF_8));
            return reader;
        }

        void say(String line) {
            try {
                synchronized (this) {
                    out.write((line + "\n").getBytes(StandardCharsets.UTF_8));
                    out.flush();
                }
            } catch (IOException ignored) {
                // its reader sees the end
            }
        }

        void close() {
            try {
                if (socket != null) socket.close();
            } catch (IOException ignored) {
            }
        }
    }

    private static String oneLine(Throwable t) {
        Throwable c = t.getCause() != null ? t.getCause() : t;
        return String.valueOf(c).replace('\n', ' ');
    }

    private static void sleep(long ms) {
        try {
            Thread.sleep(ms);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
    }
}
