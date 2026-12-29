package com.ccrstech.openandroiddex.launcher.phonelink;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.net.Uri;
import android.os.Binder;
import android.os.Bundle;
import android.util.Base64;

import com.ccrstech.openandroiddex.launcher.PhoneLinkHost;

import org.json.JSONException;
import org.json.JSONObject;

import java.nio.charset.StandardCharsets;

/**
 * The computer's way to switch the texts in Linux on and off, over adb:
 *
 * <pre>content call --uri content://com.ccrstech.openandroiddex.launcher.phonelink --method status</pre>
 *
 * <p>For adb's shell only (and root): the manifest asks for DUMP, which no app a
 * person installs gets, and the caller's user is looked at here as well. As in
 * RemoteProvider an argument and an answer are JSON in base64url, because what
 * {@code content} prints is otherwise not to be taken apart again.
 *
 * <ul>
 * <li>{@code status}: {@link LinkSetup#status}
 * <li>{@code on}, {@code off}: the switch, with the same answer
 * <li>{@code open} {"what":"messages"}: the window, on a desktop that is started if need be
 * </ul>
 */
public final class PhoneLinkProvider extends ContentProvider {

    private static final int SHELL_UID = 2000;
    private static final int MAX_ARG = 8192;

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public Bundle call(String method, String arg, Bundle extras) {
        int uid = Binder.getCallingUid();
        if (uid != SHELL_UID && uid != 0) throw new SecurityException("for adb's shell only");
        // From here on this is the app's own work, not the shell's.
        long token = Binder.clearCallingIdentity();
        JSONObject out;
        try {
            out = answer(getContext(), method, arg);
        } catch (JSONException | RuntimeException e) {
            PhoneLinkHost.warn("the computer's " + method, e);
            out = no("failed", String.valueOf(e.getMessage()));
        } finally {
            Binder.restoreCallingIdentity(token);
        }
        Bundle result = new Bundle();
        result.putString("result", Base64.encodeToString(out.toString().getBytes(StandardCharsets.UTF_8),
                Base64.URL_SAFE | Base64.NO_PADDING | Base64.NO_WRAP));
        return result;
    }

    private static JSONObject answer(Context ctx, String method, String arg) throws JSONException {
        LinkSetup setup = new LinkSetup(ctx);
        switch (String.valueOf(method)) {
            case "status":
                // Asked while something is still to be done: a reason to look whether it can be done now.
                if (setup.unfinished()) PhoneLink.goOnLater(ctx);
                break;
            case "on":
                setup.on(parse(arg).optBoolean("mobile"));
                // Linux's window may be open already.
                PhoneLink.tellScreen(ctx);
                break;
            case "off":
                setup.off();
                break;
            case "open": {
                String what = parse(arg).optString("what", "messages");
                if (!"messages".equals(what)) return no("unsupported", "there is no " + what);
                String not = setup.open();
                return not == null ? new JSONObject().put("ok", true) : no(not, "Messages cannot be opened now");
            }
            default:
                return no("unsupported", "no method " + method);
        }
        // The computer that asks can start today's helper in the place of an older one.
        if (LinkFiles.of(ctx).on() && LinkPhone.sendOldOneAway(ctx)) LinkSetup.helperHasGone();
        JSONObject now = setup.status();
        if (now.optBoolean("helper")) {
            // The moment to make the phone able to start it alone; or, switched off, to put everything back.
            if (now.optBoolean("on")) LinkPhone.pairSoon(ctx, true);
            else if (now.optBoolean("left")) PhoneLink.later(() -> setup.putBack(false));
        }
        return now;
    }

    private static JSONObject no(String error, String why) {
        try {
            return new JSONObject().put("ok", false).put("error", error).put("why", why);
        } catch (JSONException never) {
            return new JSONObject();
        }
    }

    private static JSONObject parse(String arg) throws JSONException {
        if (arg == null || arg.isEmpty()) return new JSONObject();
        if (arg.length() > MAX_ARG) throw new JSONException("argument too large");
        byte[] raw = Base64.decode(arg, Base64.URL_SAFE | Base64.NO_PADDING | Base64.NO_WRAP);
        return new JSONObject(new String(raw, StandardCharsets.UTF_8));
    }

    // ── a provider of nothing else ──

    @Override
    public Cursor query(Uri uri, String[] projection, String selection, String[] selectionArgs, String sortOrder) {
        return null;
    }

    @Override
    public String getType(Uri uri) {
        return null;
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        return null;
    }

    @Override
    public int delete(Uri uri, String selection, String[] selectionArgs) {
        return 0;
    }

    @Override
    public int update(Uri uri, ContentValues values, String selection, String[] selectionArgs) {
        return 0;
    }
}
