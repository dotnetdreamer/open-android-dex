package com.ccrstech.openandroiddex.launcher.phonelink;

import com.ccrstech.openandroiddex.launcher.PhoneLinkHost;

import org.json.JSONException;
import org.json.JSONObject;

import java.util.Iterator;

/**
 * What is known of the Wi-Fis on which the phone was to start its helper: where
 * that goes through, and where Android puts a question to a person instead.
 *
 * <p>Up to Android 16 a yes to that question counts for one access point, and a
 * home has several under one name: one for each band of the router, and more where
 * a second box stands upstairs. No app is told which of them the phone hangs on.
 * So two things are kept. For an access point, told from the others by its channel,
 * whether Android asks there. And for the network, whether a start has ever worked
 * in it: where one has, it is tried again for as long as the texts are on, because
 * the phone lies there for weeks and nobody looks at it. The question comes onto
 * the screen once a day at most for that. Where none ever has, once is enough.
 *
 * <p>Two boxes may use one channel, and a yes may be for once only. So while a
 * helper is there it is asked what Android's own list says ({@link #trusted}).
 */
final class LinkWifis {

    /** Android has nothing to ask at this access point: this app was paired there, or a start went straight through. */
    static final String GOOD = "good";
    /**
     * It ran there, and Android may ask the next time all the same. A person has
     * said yes, perhaps for once only; or the last start found the way closed, and
     * that may have been the Wi-Fi, which went in that very second.
     */
    static final String DOUBT = "doubt";
    /** Android has asked there, and would ask again. */
    static final String ASKED = "asked";
    /** Android has not asked there yet, and would: this access point is not on its list. */
    static final String NO = "no";

    private static final long DAY_MS = 24 * 60 * 60_000L;
    /** So many questions in a row that nobody has answered: from then on there is one a week, while the phone does not move. */
    private static final int DAILY = 7;
    /** More than a person comes by in months; the one that was heard of longest ago goes first. */
    private static final int MOST = 40;

    private final LinkFiles files;

    LinkWifis(LinkFiles files) {
        this.files = files;
    }

    private JSONObject network(PhoneLinkHost.Wifi wifi) {
        return wifi == null ? null : files.json(LinkFiles.WIFIS).optJSONObject(wifi.network);
    }

    /** The word for this access point; "" while nothing is known of it. */
    String word(PhoneLinkHost.Wifi wifi) {
        JSONObject net = network(wifi), points = net == null ? null : net.optJSONObject("points");
        return points == null ? "" : points.optString(String.valueOf(wifi.channel));
    }

    /** A start has worked in this network, or this app was paired with the phone there. In any other the phone only comes by. */
    boolean worked(PhoneLinkHost.Wifi wifi) {
        JSONObject net = network(wifi);
        return net != null && net.optBoolean("worked");
    }

    /** When Android's question came up in this network last (the wall clock, ms); 0 for never. */
    long askedAt(PhoneLinkHost.Wifi wifi) {
        JSONObject net = network(wifi);
        return net == null ? 0 : net.optLong("asked");
    }

    /** All that a start would do there now is to put Android's question onto the screen, and it is not time for that again. */
    boolean asks(PhoneLinkHost.Wifi wifi) {
        JSONObject net = network(wifi);
        String word = word(wifi);
        if (net == null || net.optLong("asked") == 0 || GOOD.equals(word) || DOUBT.equals(word)) return false;
        if (!net.optBoolean("worked")) return true;
        long since = System.currentTimeMillis() - net.optLong("asked");
        // A clock that was set back makes no one wait for the old time.
        return since >= 0 && since < (net.optInt("times") < DAILY ? DAY_MS : 7 * DAY_MS);
    }

    /** This app was paired with the phone there. {@code trusted}: and Android trusts the access point now. */
    void paired(PhoneLinkHost.Wifi wifi, boolean trusted) {
        note(wifi, trusted ? GOOD : no(wifi), true, 0);
    }

    /** What Android's own list says of this access point, whatever was thought of it before. */
    void trusted(PhoneLinkHost.Wifi wifi, boolean yes) {
        String word = yes ? GOOD : no(wifi);
        if (!word.equals(word(wifi))) note(wifi, word, false, 0);
    }

    private String no(PhoneLinkHost.Wifi wifi) {
        return ASKED.equals(word(wifi)) ? ASKED : NO;
    }

    /** The phone has come back to this network, perhaps at another access point: one question a day is fair again. */
    void came(PhoneLinkHost.Wifi wifi) {
        JSONObject all = files.json(LinkFiles.WIFIS);
        JSONObject net = wifi == null ? null : all.optJSONObject(wifi.network);
        if (net == null) return;
        try {
            net.put("times", Math.min(net.optInt("times"), DAILY - 1)).put("heard", System.currentTimeMillis());
        } catch (JSONException never) {
            // two numbers
        }
        files.write(LinkFiles.WIFIS, all.toString());
    }

    /** Wireless debugging ran there. {@code bySwitch}: this app had switched it on a moment before, so nobody was asked. */
    void ran(PhoneLinkHost.Wifi wifi, boolean bySwitch) {
        note(wifi, bySwitch || GOOD.equals(word(wifi)) ? GOOD : DOUBT, true, 0);
    }

    /**
     * Wireless debugging was switched on there and did not come up, as when Android
     * asks a person first. False where Android had nothing to ask so far: then it is
     * worth another try before anybody is told of a question.
     */
    boolean closed(PhoneLinkHost.Wifi wifi) {
        boolean question = !GOOD.equals(word(wifi));
        note(wifi, question ? ASKED : DOUBT, false, question ? System.currentTimeMillis() : 0);
        return question;
    }

    /** {@code worked}: a start has gone through there. {@code asked}: when the question came up, or 0. */
    private void note(PhoneLinkHost.Wifi wifi, String word, boolean worked, long asked) {
        if (wifi == null) return;
        JSONObject all = files.json(LinkFiles.WIFIS);
        try {
            JSONObject net = all.optJSONObject(wifi.network);
            if (net == null) all.put(wifi.network, net = new JSONObject());
            JSONObject points = net.optJSONObject("points");
            if (points == null) net.put("points", points = new JSONObject());
            points.put(String.valueOf(wifi.channel), word);
            net.put("heard", System.currentTimeMillis());
            if (worked) net.put("worked", true).put("times", 0);
            if (asked != 0) net.put("asked", asked).put("times", net.optInt("times") + 1);
            while (all.length() > MOST) all.remove(oldest(all));
        } catch (JSONException never) {
            // our own words
        }
        files.write(LinkFiles.WIFIS, all.toString());
    }

    private static String oldest(JSONObject all) throws JSONException {
        String oldest = null;
        for (Iterator<String> i = all.keys(); i.hasNext(); ) {
            String k = i.next();
            if (oldest == null || all.getJSONObject(k).optLong("heard") < all.getJSONObject(oldest).optLong("heard")) oldest = k;
        }
        return oldest;
    }
}
