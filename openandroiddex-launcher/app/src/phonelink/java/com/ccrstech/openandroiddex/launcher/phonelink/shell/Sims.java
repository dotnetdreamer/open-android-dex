package com.ccrstech.openandroiddex.launcher.phonelink.shell;

import android.content.Context;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.telephony.SubscriptionInfo;
import android.telephony.SubscriptionManager;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

/** The SIMs in the phone, their names, numbers and which one texts go from. */
final class Sims {

    private final SubscriptionManager manager;
    private SubscriptionManager.OnSubscriptionsChangedListener listener;
    /** The country of the SIM texts go from: asked with every number that is shown. */
    private volatile String region;

    Sims(Context ctx) throws Exception {
        manager = (SubscriptionManager) Refl.make(SubscriptionManager.class, new Class<?>[]{Context.class}, ctx);
    }

    private List<SubscriptionInfo> list() {
        List<SubscriptionInfo> l = null;
        try {
            l = manager.getActiveSubscriptionInfoList();
        } catch (RuntimeException e) {
            // no telephony, or not ours to know: none
        }
        return l == null ? new ArrayList<>() : l;
    }

    /**
     * The SIM to send from: the one asked for, or the usual one when none was.
     * One that is not in the phone any more is refused, never swapped for
     * another: that would show somebody the person's other number.
     */
    int toSendFrom(int asked) throws Refused {
        List<SubscriptionInfo> l = list();
        if (asked >= 0) {
            for (SubscriptionInfo s : l) if (s.getSubscriptionId() == asked) return asked;
            throw new Refused("nosim", "that SIM is not in the phone");
        }
        int usual = usual(l);
        if (usual < 0) throw new Refused("nosim", "no SIM");
        return usual;
    }

    /** The SIM texts go from when nobody chose: Android's own choice, else the first; -1 none. */
    private static int usual(List<SubscriptionInfo> l) {
        int sub = SubscriptionManager.getDefaultSmsSubscriptionId();
        for (SubscriptionInfo s : l) if (s.getSubscriptionId() == sub) return sub;
        return l.isEmpty() ? -1 : l.get(0).getSubscriptionId();
    }

    /** "NL"; the country of the phone's language where there is no SIM. */
    String region() {
        String r = region;
        return r != null ? r : (region = region(list()));
    }

    private static String region(List<SubscriptionInfo> l) {
        int sub = usual(l);
        for (SubscriptionInfo s : l) {
            String of = s.getCountryIso();
            if (s.getSubscriptionId() == sub && of != null && of.length() == 2) return of.toUpperCase(Locale.ROOT);
        }
        return Locale.getDefault().getCountry();
    }

    private String number(SubscriptionInfo s) {
        String n = null;
        try {
            n = Build.VERSION.SDK_INT >= 33 ? manager.getPhoneNumber(s.getSubscriptionId()) : s.getNumber();
        } catch (RuntimeException e) {
            // the SIM does not say
        }
        return n == null || n.trim().isEmpty() ? null : n;
    }

    /** {@code o} with the wire's {@code sims} and {@code defaultSub}. */
    JSONObject json(JSONObject o) throws JSONException {
        List<SubscriptionInfo> l = list();
        JSONArray a = new JSONArray();
        for (SubscriptionInfo s : l) {
            a.put(new JSONObject().put("sub", s.getSubscriptionId()).put("slot", s.getSimSlotIndex())
                    .put("name", text(s.getDisplayName())).put("carrier", text(s.getCarrierName())).put("number", Msg.or(number(s)))
                    .put("color", String.format(Locale.ROOT, "#%06x", s.getIconTint() & 0xffffff)).put("ready", true));
        }
        region = region(l);
        return o.put("sims", a).put("defaultSub", usual(l));
    }

    private static String text(CharSequence s) {
        return s == null ? "" : s.toString();
    }

    /** {@code changed} on the main looper each time one comes, goes, or is called something else. */
    void watch(Runnable changed) {
        // The listener takes the looper it is made on, in the releases that do not ask for an executor.
        new Handler(Looper.getMainLooper()).post(() -> {
            try {
                listener = new SubscriptionManager.OnSubscriptionsChangedListener() {
                    @Override
                    public void onSubscriptionsChanged() {
                        changed.run();
                    }
                };
                manager.addOnSubscriptionsChangedListener(listener);
            } catch (RuntimeException e) {
                // They are told with the next look at the texts, then.
                LinkShell.log("no notice of SIMs: " + e.getClass().getSimpleName());
            }
        });
    }

    void rest() {
        new Handler(Looper.getMainLooper()).post(() -> {
            if (listener != null) manager.removeOnSubscriptionsChangedListener(listener);
            listener = null;
        });
    }
}
