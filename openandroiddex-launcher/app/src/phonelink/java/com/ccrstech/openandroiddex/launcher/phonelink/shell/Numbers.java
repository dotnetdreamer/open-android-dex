package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import android.telephony.PhoneNumberUtils;

/**
 * Phone numbers as people and networks write them: "+31 6 1234", "0031 6-1234"
 * and "06 1234" are one.
 */
final class Numbers {

    /** So many digits from the right say who it is: country and trunk prefixes are in front of them. Iceland has no more. */
    private static final int TAIL = 7;
    /** The longest number there is has 15 digits; the rest is for the ways to write it. */
    private static final int LONGEST = 40;
    /** In "+44 (0)7911 123456" the 0 is for those who dial from within the country: behind the country's number it is no part of it. */
    private static final String WITHIN = "(0)";

    private Numbers() {
    }

    /**
     * What is dialled for a number as somebody wrote it. One with its country
     * is asked of Android's table of all countries: "+44 (0)7911…" and
     * "+44 07911…" are +447911…, and with the 0 in it a text would go to
     * nobody or to somebody else, but in Italy the 0 belongs there. So is
     * every other one with "(0)" in it: from the United States "011 44 (0)20…"
     * is what one dials. One without its country stays as it is: which country
     * it is one of depends on the SIM it goes out with, and the network knows
     * that.
     */
    static String dialled(String number, String region) {
        String typed = stripped(number);
        boolean country = typed.startsWith("+") || typed.startsWith("00");
        if (!country && !number.contains(WITHIN)) return typed;
        String known = PhoneNumberUtils.formatNumberToE164(typed, region);
        return known != null ? known : country ? stripped(number.replace(WITHIN, "")) : typed;
    }

    /** Without spaces, dashes and brackets, and without what comes after a pause. */
    private static String stripped(String number) {
        return PhoneNumberUtils.extractNetworkPortion(PhoneNumberUtils.stripSeparators(number));
    }

    /** The digits, with a leading plus kept; "00" in front is a plus. */
    static String digits(String number) {
        StringBuilder b = new StringBuilder();
        for (int i = 0; number != null && i < number.length(); i++) {
            char ch = number.charAt(i);
            int d = Character.digit(ch, 10);
            if (number.startsWith(WITHIN, i) && (b.indexOf("+") == 0 || b.indexOf("00") == 0)) i += WITHIN.length() - 1;
            else if (d >= 0) b.append((char) ('0' + d));
            else if (ch == '+' && b.length() == 0) b.append('+');
            else if (ch == ',' || ch == ';') break;
        }
        if (b.length() > 6 && b.charAt(0) == '0' && b.charAt(1) == '0') b.replace(0, 2, "+");
        return b.toString();
    }

    /** What two writings of one number have in common, to look it up by. */
    static String tail(String number) {
        String d = digits(number);
        if (d.startsWith("+")) d = d.substring(1);
        return d.length() <= TAIL ? d : d.substring(d.length() - TAIL);
    }

    /** A sender somebody can answer: a number, not a word ("DHL") and not an address. */
    static boolean isNumber(String address) {
        if (address == null || address.length() > LONGEST) return false;
        int digits = 0;
        for (int i = 0; i < address.length(); i++) {
            char ch = address.charAt(i);
            if (Character.digit(ch, 10) >= 0) digits++;
            else if (Character.isLetter(ch) || ch == '@') return false;
        }
        return digits >= 2;
    }

    /** Whether a typed piece is in a number: "0612" is in "+31 6 12 34", too. */
    static boolean holds(String number, String typed) {
        String d = digits(number), t = digits(typed);
        for (int i = 0; i < typed.length(); i++) if (Character.isLetter(typed.charAt(i))) return false;
        if (t.length() < 2) return false;
        if (d.contains(t)) return true;
        String national = t.replaceFirst("^0+", "");
        return d.startsWith("+") && national.length() < t.length() && national.length() >= 2 && d.contains(national);
    }

    /** Whether two writings can be one number. */
    static boolean same(String a, String b) {
        if (a == null || b == null) return false;
        if (a.equals(b)) return true;
        if (!isNumber(a) || !isNumber(b)) return a.equalsIgnoreCase(b);
        String x = digits(a), y = digits(b);
        if (x.equals(y)) return true;
        // Short ones (a service's 1234) are only themselves.
        if (x.length() < 7 || y.length() < 7) return false;
        if (x.startsWith("+") && y.startsWith("+")) return false;
        String s = x.startsWith("+") ? x.substring(1) : x, t = y.startsWith("+") ? y.substring(1) : y;
        // One with its country, one without: the national one's leading 0 is no part of the number.
        String shorter = s.length() <= t.length() ? s : t, longer = s.length() <= t.length() ? t : s;
        while (shorter.startsWith("0")) shorter = shorter.substring(1);
        return shorter.length() >= 6 && longer.endsWith(shorter);
    }
}
