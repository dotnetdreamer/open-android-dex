package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;

import android.net.wifi.WifiInfo;
import android.util.Xml;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.xmlpull.v1.XmlSerializer;

import java.io.ByteArrayOutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/**
 * Which Wi-Fi Android would switch Wireless debugging on for without asking,
 * read from the list it prints, and what is done with that. The list is written
 * by Android's own classes, as it lies on a phone's disk. Android's two ways to
 * trust a Wi-Fi are both here: up to 16, and from 17 on.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 35)
public class AdbWifiTest {

    private static final String HERE = "02:00:5e:00:53:01", THERE = "02:00:5e:00:53:02";

    /** What Android was told, one line each. */
    private final List<String> told = new ArrayList<>();
    private String printed;

    /** Its side of it up to Android 16: a trusted access point. */
    public final class Sixteen {
        public void allowWirelessDebugging(boolean always, String address) {
            told.add("trust " + always + " " + address);
        }
    }

    /** And from 17 on: the network's name counts too. */
    public final class Seventeen {
        public void allowWirelessDebugging(boolean always, String address, String name) {
            told.add("trust " + always + " " + address + " " + name);
        }
    }

    private AdbWifi on(Object android) {
        return new AdbWifi() {
            @Override
            Object adb() {
                return android;
            }

            @Override
            String run(String... cmd) {
                if (Arrays.asList(cmd).equals(List.of("dumpsys", "adb"))) return printed;
                told.add(String.join(" ", cmd));
                return "";
            }
        };
    }

    private static WifiInfo wifi(String address, String name) {
        return new WifiInfo.Builder().setBssid(address).setSsid(name.getBytes(StandardCharsets.UTF_8)).build();
    }

    /** What "dumpsys adb" says, without its line ends, as it is read; {@code list}: address, name, address, name… Android 16 writes no name. */
    private static String prints(String... list) throws Exception {
        ByteArrayOutputStream disk = new ByteArrayOutputStream();
        // The one Android uses itself wants a phone's memory; what it is made from writes the same.
        Class<?> itsOwn = Refl.callStatic(Xml.class, "newBinarySerializer", new Class<?>[]{}).getClass();
        XmlSerializer xml = (XmlSerializer) Refl.make(itsOwn.getSuperclass(), new Class<?>[]{});
        xml.setOutput(disk, "UTF-8");
        xml.startDocument(null, true);
        xml.startTag(null, "keyStore");
        xml.startTag(null, "adbKey").attribute(null, "key", "QAAAAK somebody@pc").endTag(null, "adbKey");
        for (int i = 0; i < list.length; i += 2) {
            xml.startTag(null, "wifiAP").attribute(null, "bssid", list[i]);
            if (list[i + 1] != null) xml.attribute(null, "ssid", list[i + 1]);
            xml.endTag(null, "wifiAP");
        }
        xml.endTag(null, "keyStore");
        xml.endDocument();
        return between("keystore=" + disk.toString(StandardCharsets.UTF_8));
    }

    private static String between(String keys) {
        return ("ADB MANAGER STATE (dumpsys adb):\n{\n  debugging_manager={\n    connected_to_adb=true\n    user_keys=QAAAAK somebody@pc\n    "
                + keys + "\n  }\n}\n").replaceAll("[\r\n]", "");
    }

    /** What is on Android's list needs the switch alone: trusted once more, it would stand there twice. */
    @Test
    public void anAccessPointItTrusts() throws Exception {
        printed = prints(THERE, null, HERE, null);
        AdbWifi adb = on(new Sixteen());
        assertEquals(true, adb.trusts(wifi(HERE.toUpperCase(), "home")));
        assertEquals("only looked up", List.of(), told);
        adb.switchOn(wifi(HERE, "home"));
        assertEquals(List.of("settings put global adb_wifi_enabled 1"), told);
    }

    /** Up to Android 16 another box of the same home is another one. */
    @Test
    public void anotherOne() throws Exception {
        printed = prints(THERE, null);
        AdbWifi adb = on(new Sixteen());
        assertEquals(false, adb.trusts(wifi(HERE, "home")));
        adb.switchOn(wifi(HERE, "home"));
        assertEquals(List.of("trust true " + HERE), told);
    }

    /** Android 11 writes its list as plain text. */
    @Test
    public void asPlainText() throws Exception {
        printed = between("keystore=<?xml version='1.0' encoding='utf-8' standalone='yes' ?><keyStore version=\"1\">"
                + "<adbKey key=\"QAAAAK somebody@pc\" lastConnection=\"1\" /><wifiAP bssid=\"" + THERE + "\" /></keyStore>");
        assertEquals(true, on(new Sixteen()).trusts(wifi(THERE, "home")));
        assertEquals(false, on(new Sixteen()).trusts(wifi(HERE, "home")));
    }

    @Test
    public void nothingIsTrustedYet() throws Exception {
        printed = between("");
        assertEquals(false, on(new Sixteen()).trusts(wifi(HERE, "home")));
        assertEquals(false, on(new Seventeen()).trusts(wifi(HERE, "home")));
    }

    /** From Android 17 on every box of a home whose name it knows. */
    @Test
    public void theNameWillDo() throws Exception {
        // The second is ten long with its quotes, and the number of that in the list is a line's end.
        for (String name : new String[]{"home", "our home", "a", "Café Zürich", "بيت"}) {
            printed = prints(THERE, "\"" + name + "\"");
            told.clear();
            AdbWifi adb = on(new Seventeen());
            assertEquals(name, true, adb.trusts(wifi(HERE, name)));
            adb.switchOn(wifi(HERE, name));
            assertEquals(List.of("settings put global adb_wifi_enabled 1"), told);
            assertEquals("16 does not look at it", false, on(new Sixteen()).trusts(wifi(HERE, name)));
        }
    }

    @Test
    public void aNameThatOnlyLooksLikeIt() throws Exception {
        printed = prints(THERE, "\"home 2\"", THERE, "\"my home\"");
        AdbWifi adb = on(new Seventeen());
        assertEquals(false, adb.trusts(wifi(HERE, "home")));
        adb.switchOn(wifi(HERE, "home"));
        assertEquals(List.of("trust true " + HERE + " \"home\"", "settings put global adb_wifi_enabled 1"), told);
        assertEquals("by its address, whatever it is called now", true, adb.trusts(wifi(THERE, "another")));
    }

    /** An emoji does not survive the printing: such a home is known by its access points alone. */
    @Test
    public void aNameWithAnEmoji() throws Exception {
        printed = prints(THERE, "\"home \uD83C\uDFE0\"");
        AdbWifi adb = on(new Seventeen());
        assertEquals(false, adb.trusts(wifi(HERE, "home \uD83C\uDFE0")));
        assertEquals(true, adb.trusts(wifi(THERE, "home \uD83C\uDFE0")));
    }

    /** A provider's network is on the list by the provider's name. */
    @Test
    public void aProvidersNetwork() throws Exception {
        WifiInfo wifi = wifi(HERE, "airport-5G");
        Refl.call(wifi, "setProviderFriendlyName", new Class<?>[]{String.class}, "Some Provider");
        printed = prints(THERE, "Some Provider");
        assertEquals(true, on(new Seventeen()).trusts(wifi));
        printed = prints(THERE, "\"airport-5G\"");
        assertEquals(false, on(new Seventeen()).trusts(wifi));
        // One without a name is none: nothing would be on every list.
        Refl.call(wifi, "setProviderFriendlyName", new Class<?>[]{String.class}, "");
        assertEquals(true, on(new Seventeen()).trusts(wifi));
        printed = prints(THERE, "\"another\"");
        assertEquals(false, on(new Seventeen()).trusts(wifi));
    }

    @Test
    public void whenItSaysNothing() throws Exception {
        for (String said : new String[]{"", "Can't find service: adb", "Permission Denial: can't dump AdbService from pid=1, uid=2000"}) {
            printed = said;
            assertNull(said, on(new Sixteen()).trusts(wifi(HERE, "home")));
        }
    }
}
