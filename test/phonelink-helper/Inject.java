package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import android.telephony.SmsManager;

import java.io.ByteArrayOutputStream;
import java.net.URLDecoder;
import java.util.Calendar;

/**
 * For test/phonelink-helper-test.mjs only: puts a text into the phone as if
 * the network had brought it (SmsManager.injectSmsPdu, which the shell may).
 * It costs nothing and goes nowhere. The sender is one nobody has.
 *
 *   app_process / ...shell.Inject <sub> <sender> <words>    both URL-encoded, and more such pairs
 */
public final class Inject {

    public static void main(String[] a) throws Exception {
        android.os.Looper.prepareMainLooper();
        ShellContext.get();
        int sub = Integer.parseInt(a[0]);
        for (int i = 1; i + 1 < a.length; i += 2) {
            byte[] pdu = deliver(URLDecoder.decode(a[i], "UTF-8"), URLDecoder.decode(a[i + 1], "UTF-8"), Calendar.getInstance());
            SmsManager.getSmsManagerForSubscriptionId(sub).injectSmsPdu(pdu, "3gpp", null);
            // Two at once would be the same moment to the network's clock, and to a texting app one text.
            Thread.sleep(i + 3 < a.length ? 300 : 0);
        }
        System.out.println("injected " + (a.length - 1) / 2);
        System.out.flush();
        System.exit(0);
    }

    /** An SMS-DELIVER of one part (3GPP TS 23.040), its words as UCS-2. */
    static byte[] deliver(String from, String words, Calendar at) throws Exception {
        ByteArrayOutputStream b = new ByteArrayOutputStream();
        b.write(0);                                     // no service centre named
        b.write(0x04);                                  // a delivered text, the last one waiting
        String d = from.replaceAll("[^0-9]", "");
        if (d.length() >= 5) {
            b.write(d.length());
            b.write(0x91);
            for (int i = 0; i < d.length(); i += 2) {
                int lo = d.charAt(i) - '0', hi = i + 1 < d.length() ? d.charAt(i + 1) - '0' : 0xf;
                b.write(hi << 4 | lo);
            }
        } else {
            byte[] seven = seven(from);                 // a name instead of a number
            b.write((from.length() * 7 + 3) / 4);
            b.write(0xd0);
            b.write(seven);
        }
        b.write(0);
        b.write(0x19);                                  // UCS-2, class 1: Android drops an injected one without a class
        int[] when = {at.get(Calendar.YEAR) % 100, at.get(Calendar.MONTH) + 1, at.get(Calendar.DAY_OF_MONTH),
                at.get(Calendar.HOUR_OF_DAY), at.get(Calendar.MINUTE), at.get(Calendar.SECOND)};
        for (int w : when) b.write((w % 10) << 4 | w / 10);
        int zone = (at.get(Calendar.ZONE_OFFSET) + at.get(Calendar.DST_OFFSET)) / 900000, z = Math.abs(zone);
        b.write((z % 10) << 4 | z / 10 | (zone < 0 ? 0x08 : 0));
        byte[] ud = words.getBytes("UTF-16BE");
        b.write(ud.length);
        b.write(ud);
        return b.toByteArray();
    }

    /** Letters of the GSM alphabet that are ASCII's own, packed. */
    private static byte[] seven(String s) {
        byte[] out = new byte[(s.length() * 7 + 7) / 8];
        for (int i = 0; i < s.length(); i++) {
            int bit = i * 7, v = s.charAt(i) & 0x7f;
            out[bit / 8] |= (byte) (v << bit % 8);
            if (bit % 8 > 1) out[bit / 8 + 1] |= (byte) (v >> 8 - bit % 8);
        }
        return out;
    }
}
