package com.ccrstech.openandroiddex.launcher;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.res.ColorStateList;
import android.content.res.Configuration;
import android.graphics.Typeface;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.os.Build;
import android.os.Bundle;
import android.os.SystemClock;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.HapticFeedbackConstants;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.PopupMenu;
import android.widget.TextView;

import java.util.List;

/**
 * The terminals of a Linux without a desktop, one at a time, with a tab for
 * each: the window such a Linux is used in. They stay when a desktop is added.
 *
 * <p>It shows what {@link LinuxHeadless} holds and holds nothing itself, so it
 * can be closed at any time and opened again on the same terminals. It lives in
 * the {@code :linux} process with them: see LinuxHeadless for why. Only
 * LinuxOnDroid declares it.
 *
 * <p>Above the phone's keyboard is a row of the keys that one leaves out and a
 * shell cannot do without. With a real keyboard attached there is none.
 */
public class LinuxTerminalActivity extends Activity implements TermView.Owner {

    private static final int BAR = 0xFF10161F;
    private static final int INK = 0xFFC9D3E0;
    private static final int INK_FAINT = 0xFF7A8699;
    private static final int AMBER = 0xFFFFB547;
    private static final int INK_ON_AMBER = 0xFF1C1403;

    private static final String PREF_SIZE = "text_size";
    /** With less height than this above the keyboard, on a phone on its side, all of it is for the text. */
    private static final int LOW_DP = 240;

    private LinuxHeadless headless;
    private TermView view;
    private LinearLayout root;
    private View bar;
    private LinearLayout tabs;
    private HorizontalScrollView tabScroll;
    private View keyboardButton;
    private LinearLayout keys;
    private TextView message;
    /** The terminal shown; null while there is none yet. */
    private LinuxHeadless.Session current;
    private boolean opening;
    /** A terminal is wanted, and the window has no size to open it at yet. */
    private boolean openOnLayout;
    private boolean started;
    private boolean keyboardShown;
    /** The keyboard is on screen, as far as Android tells (from 11 on). */
    private boolean keyboardUp = true;

    /** The way in, for the home screen and the notification. */
    static Intent intent(Context ctx) {
        return new Intent(ctx, LinuxTerminalActivity.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
    }

    /**
     * There is a Linux to open a terminal in: at any time in one that is used
     * that way ({@link Linux#hasTerminals}), in any other when all of it is ready.
     */
    static boolean possible(Context ctx) {
        return Linux.hasHomeScreen(ctx) && !Linux.isRemoving(ctx) && !Linux.isUninstalled(ctx)
                && (Linux.hasTerminals(ctx) || "ready".equals(Linux.readStatus(ctx).phase));
    }

    private SharedPreferences prefs() {
        return getSharedPreferences("linux-terminal", MODE_PRIVATE);
    }

    @Override
    protected void attachBaseContext(Context base) {
        super.attachBaseContext(DexLocale.wrap(base));
    }

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        if (!possible(this)) {
            // From a notification or the recent apps, after Linux was removed
            // or while it is set up anew: the home screen says which.
            goHome();
            return;
        }
        headless = LinuxHeadless.of(this);
        setTitle(R.string.te_label);
        build();
    }

    @Override
    protected void onStart() {
        super.onStart();
        if (headless == null) return;
        started = true;
        headless.setWindow(this::refresh);
        List<LinuxHeadless.Session> open = headless.sessions();
        if (current != null && open.contains(current)) show(current);
        else if (!open.isEmpty()) show(open.get(open.size() - 1));
        else openOne();
        refresh();
    }

    @Override
    protected void onStop() {
        super.onStop();
        if (headless == null) return;
        started = false;
        headless.setWindow(null);
        // Nobody is looking: what is printed goes into the terminal and is not drawn.
        if (current != null) {
            current.onOutput = null;
            current.onBell = null;
        }
    }

    @Override
    public void onWindowFocusChanged(boolean in) {
        super.onWindowFocusChanged(in);
        if (!in || view == null) return;
        view.requestFocus();
        if (!keyboardShown) {
            keyboardShown = true;
            view.post(() -> view.keyboard(true));
        }
    }

    // ── the window ──

    private void build() {
        root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(BAR);
        bar = bar();
        root.addView(bar, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(48)));

        FrameLayout middle = new FrameLayout(this);
        middle.setBackgroundColor(Term.BACKGROUND);
        view = new TermView(this, this);
        view.setTextSize(prefs().getFloat(PREF_SIZE, TermView.SIZE_DEFAULT));
        middle.addView(view, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        message = label("", 15, INK);
        message.setGravity(Gravity.CENTER);
        message.setPadding(dp(28), dp(28), dp(28), dp(28));
        message.setVisibility(View.GONE);
        middle.addView(message, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        root.addView(middle, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));

        keys = new LinearLayout(this);
        keys.setOrientation(LinearLayout.VERTICAL);
        // The arrows are where they are on a keyboard, in every language.
        keys.setLayoutDirection(View.LAYOUT_DIRECTION_LTR);
        root.addView(keys, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        fillKeys();

        if (getWindow() != null) {
            getWindow().setBackgroundDrawable(new ColorDrawable(BAR));
            if (Build.VERSION.SDK_INT >= 30) getWindow().setDecorFitsSystemWindows(false);
            if (Build.VERSION.SDK_INT < 35) plainBars();
        }
        setContentView(root);
        root.setOnApplyWindowInsetsListener((v, insets) -> {
            if (Build.VERSION.SDK_INT >= 30) {
                // The keyboard's room among them: the window does not shrink for
                // it by itself when it is drawn from edge to edge.
                android.graphics.Insets i = insets.getInsets(android.view.WindowInsets.Type.systemBars()
                        | android.view.WindowInsets.Type.displayCutout() | android.view.WindowInsets.Type.ime());
                v.setPadding(i.left, i.top, i.right, i.bottom);
                keyboardUp = insets.isVisible(android.view.WindowInsets.Type.ime());
                v.post(this::fitBars);
            } else {
                v.setPadding(insets.getSystemWindowInsetLeft(), insets.getSystemWindowInsetTop(),
                        insets.getSystemWindowInsetRight(), insets.getSystemWindowInsetBottom());
            }
            return insets;
        });
        root.addOnLayoutChangeListener((v, l, t, r, b, ol, ot, or, ob) -> {
            if (b - t != ob - ot) v.post(this::fitBars);
        });
        view.addOnLayoutChangeListener((v, l, t, r, b, ol, ot, or, ob) -> {
            if (openOnLayout) v.post(this::openOne);
        });
        DexFonts.applyTo(this, root);
        DexCursors.decorate(root);
    }

    /**
     * The tabs, and Android's line with the clock, unless the keyboard leaves
     * too little height for them ({@link #LOW_DP}): they are back when it is
     * closed. What they take themselves is not looked at, or they would come
     * and go by turns.
     */
    private void fitBars() {
        if (isDestroyed() || root.getHeight() == 0) return;
        boolean low = keyboardUp && root.getHeight() - root.getPaddingBottom() < dp(LOW_DP);
        if (low == (bar.getVisibility() == View.GONE)) return;
        bar.setVisibility(low ? View.GONE : View.VISIBLE);
        if (Build.VERSION.SDK_INT < 30 || getWindow() == null) return;
        android.view.WindowInsetsController c = getWindow().getInsetsController();
        if (c == null) return;
        if (low) c.hide(android.view.WindowInsets.Type.statusBars());
        else c.show(android.view.WindowInsets.Type.statusBars());
    }

    /** Before Android 15 the two system bars have colours of their own. */
    @SuppressWarnings("deprecation")
    private void plainBars() {
        getWindow().setStatusBarColor(BAR);
        getWindow().setNavigationBarColor(BAR);
    }

    private View bar() {
        LinearLayout bar = new LinearLayout(this);
        bar.setGravity(Gravity.CENTER_VERTICAL);
        bar.addView(icon(R.drawable.hm_ic_back, getString(R.string.ln_label), v -> goHome()));
        tabScroll = new HorizontalScrollView(this);
        tabScroll.setHorizontalScrollBarEnabled(false);
        tabs = new LinearLayout(this);
        tabs.setGravity(Gravity.CENTER_VERTICAL);
        tabScroll.addView(tabs, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.MATCH_PARENT));
        bar.addView(tabScroll, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.MATCH_PARENT, 1f));
        bar.addView(icon(R.drawable.hm_ic_plus, getString(R.string.te_new), v -> openOne()));
        keyboardButton = icon(R.drawable.hm_ic_keyboard, getString(R.string.vw_keyboard), v -> toggleKeyboard());
        bar.addView(keyboardButton);
        bar.addView(icon(R.drawable.hm_ic_more, getString(R.string.hm_more), this::showMenu));
        return bar;
    }

    private View icon(int res, String name, View.OnClickListener tap) {
        ImageView v = new ImageView(this);
        Drawable d = getDrawable(res).mutate();
        d.setTint(INK);
        v.setImageDrawable(d);
        v.setScaleType(ImageView.ScaleType.CENTER);
        v.setBackground(pressable(0, 22));
        v.setContentDescription(name);
        v.setOnClickListener(tap);
        v.setLayoutParams(new LinearLayout.LayoutParams(dp(46), dp(46)));
        return v;
    }

    /** The tabs again, for the terminals there are now. */
    private void refresh() {
        if (isFinishing() || headless == null) return;
        List<LinuxHeadless.Session> open = headless.sessions();
        if (current != null && !open.contains(current)) {
            // Its shell ended, or it was closed: the one beside it, or the way out.
            LinuxHeadless.Session next = null;
            for (LinuxHeadless.Session s : open) if (next == null || s.number < current.number) next = s;
            current.onOutput = null;
            current.onBell = null;
            current = null;
            if (next != null) show(next);
        }
        if (open.isEmpty() && !opening && !openOnLayout && message.getVisibility() != View.VISIBLE) {
            finish();
            return;
        }
        tabs.removeAllViews();
        for (LinuxHeadless.Session s : open) tabs.addView(tab(s));
        DexFonts.applyTo(this, tabs);
    }

    private View tab(LinuxHeadless.Session s) {
        boolean on = s == current;
        LinearLayout t = new LinearLayout(this);
        t.setGravity(Gravity.CENTER_VERTICAL);
        t.setBackground(pressable(on ? 0x1FFFFFFF : 0, 12));
        t.setMinimumWidth(dp(44));
        TextView n = label(String.valueOf(s.number), 15, on ? 0xFFF5F7FB : INK_FAINT);
        n.setTypeface(Typeface.DEFAULT_BOLD);
        n.setGravity(Gravity.CENTER);
        n.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        LinearLayout.LayoutParams nLp = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        nLp.setMarginStart(dp(on ? 14 : 0));
        t.addView(n, nLp);
        t.setContentDescription(getString(R.string.te_tab, s.number));
        t.setSelected(on);
        if (on) {
            TextView x = label("×", 18, INK);
            x.setGravity(Gravity.CENTER);
            x.setBackground(pressable(0, 12));
            x.setContentDescription(getString(R.string.te_close, s.number));
            x.setOnClickListener(v -> headless.close(s));
            t.addView(x, new LinearLayout.LayoutParams(dp(38), dp(38)));
        } else {
            t.setOnClickListener(v -> {
                show(s);
                refresh();
            });
        }
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, dp(38));
        lp.setMarginEnd(dp(4));
        t.setLayoutParams(lp);
        return t;
    }

    // ── terminals ──

    private void openOne() {
        openOnLayout = false;
        if (headless == null || opening || isFinishing()) return;
        int[] room = view.room();
        if (room == null) {
            openOnLayout = true;
            return;
        }
        opening = true;
        message.setVisibility(View.GONE);
        headless.open(room[0], room[1], (s, why) -> {
            opening = false;
            if (isFinishing() || isDestroyed()) return; // it is kept, and shown next time
            if (s != null) {
                show(s);
            } else {
                String words = getString(R.string.te_failed, String.valueOf(why));
                if (current != null) {
                    android.widget.Toast.makeText(this, words, android.widget.Toast.LENGTH_LONG).show();
                } else {
                    message.setText(words);
                    message.setVisibility(View.VISIBLE);
                }
            }
            refresh();
        });
    }

    private void show(LinuxHeadless.Session s) {
        if (current != null && current != s) {
            current.onOutput = null;
            current.onBell = null;
        }
        current = s;
        message.setVisibility(View.GONE);
        view.show(s.term);
        if (started) {
            s.onOutput = view::printed;
            s.onBell = () -> view.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP);
        }
        view.invalidate();
        view.requestFocus();
    }

    @Override
    public void send(byte[] data) {
        LinuxHeadless.Session s = current;
        if (s == null) return;
        if (s.over()) {
            // Nothing is there to read it. Enter is the way out it was offered.
            for (byte b : data) {
                if (b == '\r') {
                    headless.close(s);
                    return;
                }
            }
            return;
        }
        s.send(data);
    }

    @Override
    public void resized(int rows, int cols) {
        if (current != null) current.resize(rows, cols);
    }

    @Override
    public void sized(float sp) {
        prefs().edit().putFloat(PREF_SIZE, sp).apply();
    }

    // ── the keys a phone's keyboard leaves out ──

    /** Pressed once it goes with the next key; pressed twice quickly it stays. */
    private final class Mod {
        static final int OFF = 0;
        static final int ONCE = 1;
        static final int KEPT = 2;

        final int bit;
        int state;
        long pressedAt;
        TextView key;

        Mod(int bit) {
            this.bit = bit;
        }

        void press() {
            long now = SystemClock.uptimeMillis();
            if (state == ONCE && now - pressedAt < 400) state = KEPT;
            else state = state == OFF ? ONCE : OFF;
            pressedAt = now;
            paint();
        }

        void used() {
            if (state != ONCE) return;
            state = OFF;
            paint();
        }

        void paint() {
            if (key == null) return;
            key.setBackground(pressable(state == KEPT ? AMBER : state == ONCE ? 0x40FFB547 : 0, 10));
            key.setTextColor(state == KEPT ? INK_ON_AMBER : state == ONCE ? AMBER : INK);
            key.setSelected(state != OFF);
        }
    }

    private final Mod ctrl = new Mod(TermView.CTRL);
    private final Mod alt = new Mod(TermView.ALT);

    @Override
    public int held() {
        int bits = (ctrl.state != Mod.OFF ? ctrl.bit : 0) | (alt.state != Mod.OFF ? alt.bit : 0);
        ctrl.used();
        alt.used();
        return bits;
    }

    private void fillKeys() {
        keys.removeAllViews();
        Configuration c = getResources().getConfiguration();
        boolean real = c.keyboard == Configuration.KEYBOARD_QWERTY
                && c.hardKeyboardHidden != Configuration.HARDKEYBOARDHIDDEN_YES;
        keys.setVisibility(real ? View.GONE : View.VISIBLE);
        if (keyboardButton != null) keyboardButton.setVisibility(real ? View.GONE : View.VISIBLE);
        if (real) return;
        // Wide enough, both rows are one: a phone on its side has no height to spare.
        boolean wide = c.screenWidthDp >= 600;
        LinearLayout a = keyRow();
        a.addView(key("Esc", R.string.vw_key_esc, () -> view.press(Term.ESCAPE), false));
        a.addView(typed("/"));
        a.addView(typed("-"));
        a.addView(typed("|"));
        a.addView(key("Home", R.string.vw_key_home, () -> view.press(Term.HOME), false));
        a.addView(key("↑", R.string.vw_key_up, () -> view.press(Term.UP), true));
        a.addView(key("End", R.string.vw_key_end, () -> view.press(Term.END), false));
        a.addView(key("PgUp", R.string.vw_key_pg_up, () -> view.press(Term.PAGE_UP), true));
        LinearLayout b = wide ? a : keyRow();
        b.addView(key("Tab", R.string.vw_key_tab, () -> view.press(Term.TAB), false));
        b.addView(ctrl.key = key("Ctrl", R.string.vw_key_ctrl, ctrl::press, false));
        b.addView(alt.key = key("Alt", R.string.vw_key_alt, alt::press, false));
        b.addView(typed("~"));
        b.addView(key("←", R.string.vw_key_left, () -> view.press(Term.LEFT), true));
        b.addView(key("↓", R.string.vw_key_down, () -> view.press(Term.DOWN), true));
        b.addView(key("→", R.string.vw_key_right, () -> view.press(Term.RIGHT), true));
        b.addView(key("PgDn", R.string.vw_key_pg_dn, () -> view.press(Term.PAGE_DOWN), true));
        ctrl.paint();
        alt.paint();
        DexFonts.applyTo(this, keys);
    }

    private LinearLayout keyRow() {
        LinearLayout row = new LinearLayout(this);
        row.setPadding(dp(4), dp(2), dp(4), dp(2));
        keys.addView(row, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(42)));
        return row;
    }

    private TextView typed(String s) {
        TextView k = key(s, 0, () -> view.text(s), false);
        k.setContentDescription(s);
        return k;
    }

    private TextView key(String words, int nameRes, Runnable press, boolean repeats) {
        TextView k = label(words, words.length() > 1 ? 13 : 16, INK);
        k.setGravity(Gravity.CENTER);
        k.setSingleLine(true);
        k.setBackground(pressable(0, 10));
        k.setFocusable(false); // the terminal keeps the focus, and the keyboard stays up
        if (nameRes != 0) k.setContentDescription(getString(nameRes));
        k.setOnClickListener(v -> press.run()); // a screen reader's way; fingers have the one below
        k.setOnTouchListener(new View.OnTouchListener() {
            private final Runnable again = new Runnable() {
                @Override
                public void run() {
                    press.run();
                    k.postDelayed(this, 50);
                }
            };

            @Override
            public boolean onTouch(View v, MotionEvent e) {
                switch (e.getActionMasked()) {
                    case MotionEvent.ACTION_DOWN:
                        // On the way down, as a key does.
                        k.drawableHotspotChanged(e.getX(), e.getY());
                        k.setPressed(true);
                        k.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP);
                        press.run();
                        if (repeats) k.postDelayed(again, 400);
                        return true;
                    case MotionEvent.ACTION_UP:
                    case MotionEvent.ACTION_CANCEL:
                        k.setPressed(false);
                        k.removeCallbacks(again);
                        return true;
                    default:
                        return true;
                }
            }
        });
        k.setLayoutParams(new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.MATCH_PARENT, 1f));
        return k;
    }

    private void toggleKeyboard() {
        boolean up = true;
        if (Build.VERSION.SDK_INT >= 30) {
            android.view.WindowInsets i = root.getRootWindowInsets();
            up = i == null || !i.isVisible(android.view.WindowInsets.Type.ime());
        } else {
            android.view.inputmethod.InputMethodManager imm =
                    getSystemService(android.view.inputmethod.InputMethodManager.class);
            if (imm != null) {
                // Older phones do not say whether it is up; this one call swaps it.
                view.requestFocus();
                imm.toggleSoftInputFromWindow(view.getWindowToken(), 0, 0);
                return;
            }
        }
        view.keyboard(up);
    }

    // ── the menu ──

    private void showMenu(View anchor) {
        PopupMenu menu = new PopupMenu(this, anchor);
        menu.getMenu().add(0, 1, 0, getString(android.R.string.paste)).setEnabled(view.canPaste());
        menu.getMenu().add(0, 2, 1, getString(R.string.te_larger));
        menu.getMenu().add(0, 3, 2, getString(R.string.te_smaller));
        menu.getMenu().add(0, 4, 3, getString(R.string.te_reset));
        menu.getMenu().add(1, 5, 4, getString(R.string.ln_close_shutdown));
        if (Build.VERSION.SDK_INT >= 28) menu.getMenu().setGroupDividerEnabled(true);
        menu.setOnMenuItemClickListener(item -> {
            switch (item.getItemId()) {
                case 1:
                    view.paste();
                    return true;
                case 2:
                case 3:
                    view.setTextSize(view.textSize() + (item.getItemId() == 2 ? 1 : -1));
                    sized(view.textSize());
                    return true;
                case 4:
                    if (current != null) current.term.reset();
                    view.invalidate();
                    return true;
                case 5:
                    confirmShutDown();
                    return true;
                default:
                    return false;
            }
        });
        menu.show();
    }

    private void confirmShutDown() {
        new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle(R.string.ln_close_title)
                .setMessage(R.string.te_stop_body)
                .setNegativeButton(R.string.ln_close_cancel, null)
                .setPositiveButton(R.string.ln_close_shutdown, (d, w) -> {
                    DexLog.step("linux", "terminal: shut down");
                    LinuxService.shutDown(this);
                })
                .show();
    }

    /** To LinuxOnDroid's home screen. What runs here goes on. */
    private void goHome() {
        startActivity(new Intent(this, LinuxHomeActivity.class).addFlags(
                Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP));
        finish();
    }

    @Override
    public void onConfigurationChanged(Configuration c) {
        super.onConfigurationChanged(c);
        if (view == null) return;
        fillKeys();
        view.densityChanged();
    }

    // ── small helpers ──

    private TextView label(String words, float sp, int color) {
        TextView t = new TextView(this);
        t.setText(words);
        t.setTextSize(TypedValue.COMPLEX_UNIT_SP, sp);
        t.setTextColor(color);
        return t;
    }

    private Drawable pressable(int color, int radius) {
        GradientDrawable face = new GradientDrawable();
        face.setColor(color);
        face.setCornerRadius(dp(radius));
        GradientDrawable mask = new GradientDrawable();
        mask.setColor(0xFFFFFFFF);
        mask.setCornerRadius(dp(radius));
        return new RippleDrawable(ColorStateList.valueOf(0x33FFFFFF), face, mask);
    }

    private int dp(float v) {
        return Math.round(v * getResources().getDisplayMetrics().density);
    }
}
