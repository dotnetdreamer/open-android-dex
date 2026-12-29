package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.time.DateTimeException;
import java.time.Instant;
import java.time.ZoneId;
import java.time.ZoneOffset;
import java.time.temporal.ChronoUnit;
import java.time.zone.ZoneOffsetTransition;
import java.time.zone.ZoneRules;

/**
 * A time zone, spelled out: the phone's Linux has no data about time zones, so
 * it is told from when on the clock is how many minutes ahead of UTC.
 */
final class Zone {

    private static final int DAYS_BACK = 10 * 366, DAYS_AHEAD = 2 * 366;

    private Zone() {
    }

    /** {@code o} with the wire's {@code tz} and {@code offsets}. */
    static JSONObject put(JSONObject o, String zone) throws JSONException {
        return o.put("tz", zone).put("offsets", offsets(zone, Instant.now()));
    }

    /** [[ms, minutes], …]: from that moment on so many minutes ahead of UTC; the first one from the beginning of time. */
    static JSONArray offsets(String zone, Instant now) {
        ZoneRules rules;
        try {
            rules = ZoneId.of(zone).getRules();
        } catch (DateTimeException e) {
            rules = ZoneOffset.UTC.getRules();
        }
        Instant at = now.minus(DAYS_BACK, ChronoUnit.DAYS), end = now.plus(DAYS_AHEAD, ChronoUnit.DAYS);
        JSONArray out = new JSONArray().put(pair(0, rules.getOffset(at)));
        for (ZoneOffsetTransition t = rules.nextTransition(at); t != null && t.getInstant().isBefore(end); t = rules.nextTransition(t.getInstant())) {
            out.put(pair(t.getInstant().toEpochMilli(), t.getOffsetAfter()));
        }
        return out;
    }

    private static JSONArray pair(long ms, ZoneOffset ahead) {
        return new JSONArray().put(ms).put(ahead.getTotalSeconds() / 60);
    }
}
