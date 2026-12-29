package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import android.net.wifi.WifiInfo;
import android.os.IBinder;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.concurrent.TimeUnit;

/**
 * Android's Wireless debugging and the computers that are paired with it, the
 * way its own settings reach them (IAdbManager, Android 11 and newer). What is
 * done with it, and when, is {@link Pairing}'s.
 */
class AdbWifi {

    private static final String SETTING = "adb_wifi_enabled";
    /** What Wi-Fi says instead of an access point's address to somebody who may not know it. */
    private static final String HIDDEN = "02:00:00:00:00:00";

    /** Where it listens; 0 or less: it is off, or not up yet. */
    int port() throws Exception {
        return (Integer) Refl.call(adb(), "getAdbWirelessPort", new Class<?>[]{});
    }

    /** The switch, which is not the same: it takes a while until the port comes or goes. */
    boolean on() {
        return settings("get").equals("1");
    }

    /** The Wi-Fi the phone is on, null: none. */
    WifiInfo wifi() throws Exception {
        WifiInfo i = (WifiInfo) Refl.call(service("wifi", "android.net.wifi.IWifiManager"), "getConnectionInfo",
                new Class<?>[]{String.class, String.class}, ShellContext.SHELL, null);
        return i == null || i.getBSSID() == null || i.getBSSID().isEmpty() || i.getBSSID().equals(HIDDEN) ? null : i;
    }

    /**
     * Switches it on for this Wi-Fi, trusted for good: by its access point's
     * address, from Android 17 on by its name as well. Android would put one
     * that it trusts already on its list once more, each time, and the app does
     * this every few days: for such a one the switch alone is enough.
     */
    void switchOn(WifiInfo wifi) throws Exception {
        if (Boolean.TRUE.equals(trusts(wifi))) {
            settings("put", "1");
            return;
        }
        Object adb = adb();
        Method allow = allow(adb);
        if (takesName(allow)) {
            Refl.invoke(allow, adb, true, wifi.getBSSID(), name(wifi));
            // That Android leaves its setting to whoever switches it on; without it, switching off would be no change.
            settings("put", "1");
        } else {
            Refl.invoke(allow, adb, true, wifi.getBSSID());
        }
    }

    /**
     * Whether Android would switch it on for this Wi-Fi without asking the
     * person; null: there is no telling. Android answers no such question, but
     * it prints the list it would look into. Only read: nothing is switched.
     */
    Boolean trusts(WifiInfo wifi) throws Exception {
        return trusts(run("dumpsys", "adb"), wifi.getBSSID(), takesName(allow(adb())) ? name(wifi) : null);
    }

    /**
     * {@code printed}: the list as it lies on Android's disk, binary mostly,
     * between other things. An access point stands there by its address, and
     * where Android takes the {@code name} of its network too, that alone will
     * do: any other access point of the same network is trusted with it.
     */
    static Boolean trusts(String printed, String address, String name) {
        // It says this whether anything is on the list or not: without it, it is a complaint, or nothing at all.
        if (!printed.contains("connected_to_adb")) return null;
        return printed.toLowerCase(Locale.ROOT).contains(address.toLowerCase(Locale.ROOT)) || name != null && printed.contains(name);
    }

    private static Method allow(Object adb) throws NoSuchMethodException {
        for (Method m : adb.getClass().getMethods()) {
            if (m.getName().equals("allowWirelessDebugging")) return m;
        }
        throw new NoSuchMethodException("allowWirelessDebugging");
    }

    /** Android 17 and later. */
    private static boolean takesName(Method allow) {
        return allow.getParameterTypes().length > 2;
    }

    /** As Android's list has it: with its quotes, and a provider's network (Passpoint) by the provider's name. */
    private static String name(WifiInfo wifi) {
        String provider = wifi.getPasspointProviderFriendlyName();
        return provider != null && !provider.isEmpty() ? provider : wifi.getSSID();
    }

    /** Whether it reads off after that. */
    boolean switchOff() {
        settings("put", "0");
        return settings("get").equals("0");
    }

    /** The door for one new computer, under a name and a password. */
    void open(String name, String password) throws Exception {
        Refl.call(adb(), "enablePairingByQrCode", new Class<?>[]{String.class, String.class}, name, password);
    }

    void shut() {
        try {
            Refl.call(adb(), "disablePairing", new Class<?>[]{});
        } catch (Exception e) {
            // It was not open, or Android has none.
        }
    }

    /** What the paired computer with this key is called, null: there is none. */
    String nameOf(String fingerprint) throws Exception {
        return nameOf(Refl.call(adb(), "getPairedDevices", new Class<?>[]{}), fingerprint);
    }

    /** A map up to Android 12, an array of pairs from 13 on. */
    static String nameOf(Object paired, String fingerprint) throws Exception {
        if (paired instanceof Map) {
            for (Object d : ((Map<?, ?>) paired).values()) {
                if (fingerprint.equals(Refl.call(d, "getGuid", new Class<?>[]{}))) return (String) Refl.call(d, "getDeviceName", new Class<?>[]{});
            }
        } else {
            for (Object p : (Object[]) paired) {
                Object d = Refl.get(p, "device");
                if (fingerprint.equals(Refl.get(d, "guid"))) return (String) Refl.get(d, "name");
            }
        }
        return null;
    }

    void takeOff(String fingerprint) throws Exception {
        Refl.call(adb(), "unpairDevice", new Class<?>[]{String.class}, fingerprint);
    }

    /** Android's own side of it, IAdbManager. */
    Object adb() throws Exception {
        return service("adb", "android.debug.IAdbManager");
    }

    private static Object service(String name, String type) throws Exception {
        IBinder b = (IBinder) Refl.callStatic(Refl.cls("android.os.ServiceManager"), "getService", new Class<?>[]{String.class}, name);
        return Refl.callStatic(Refl.cls(type + "$Stub"), "asInterface", new Class<?>[]{IBinder.class}, b);
    }

    private String settings(String what, String... value) {
        List<String> cmd = new ArrayList<>(Arrays.asList("settings", what, "global", SETTING));
        cmd.addAll(Arrays.asList(value));
        return run(cmd.toArray(new String[0]));
    }

    /** One of Android's own commands: what it says, "" when nothing came of it. */
    String run(String... cmd) {
        try {
            Process p = new ProcessBuilder(cmd).redirectErrorStream(true).start();
            StringBuilder said = new StringBuilder();
            try (BufferedReader in = new BufferedReader(new InputStreamReader(p.getInputStream(), StandardCharsets.UTF_8))) {
                for (String line; (line = in.readLine()) != null; ) said.append(line);
            }
            p.waitFor(5, TimeUnit.SECONDS);
            return said.toString().trim();
        } catch (IOException e) {
            LinkShell.log(cmd[0] + " said nothing: " + e.getClass().getSimpleName());
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
        return "";
    }
}
