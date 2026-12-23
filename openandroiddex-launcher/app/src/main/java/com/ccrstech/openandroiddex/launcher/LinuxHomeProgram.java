package com.ccrstech.openandroiddex.launcher;

import android.app.Dialog;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;
import android.graphics.Typeface;
import android.graphics.drawable.ColorDrawable;
import android.net.Uri;
import android.os.Build;
import android.os.PowerManager;
import android.provider.Settings;
import android.text.Editable;
import android.text.InputType;
import android.text.TextUtils;
import android.text.TextWatcher;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.CheckBox;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.net.BindException;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * The home screen's card for the one program a Linux without a desktop keeps
 * running ({@link LinuxHeadless}): a web server, most of the time. What it is
 * doing, where other devices reach it, what it printed, and its commands,
 * written in a sheet here so that nobody has to know an editor to have a
 * server on their phone.
 *
 * <p>It shows and asks. The program itself is the {@code :linux} process's,
 * and everything pressed here goes there through {@link LinuxService}.
 */
final class LinuxHomeProgram {

    private static final int MONO = 0xFFDDE4EE;
    /** What is read at a time, each second, of the places a port is named in. */
    private static final int PEEK = 8 << 10;
    /** What the log's sheet shows. */
    private static final int LOG = 64 << 10;

    private final LinuxHomeActivity a;
    /** The line that counts up, while the card is on the page. */
    private TextView line;
    private Dialog sheet;

    LinuxHomeProgram(LinuxHomeActivity a) {
        this.a = a;
    }

    /** Everything the card shows. */
    static final class State {
        /** The commands; empty when there are none yet. */
        String text = "";
        LinuxHeadless.Now now = new LinuxHeadless.Now();
        /** The ports it answers on, of the ones it names. */
        final List<Integer> ports = new ArrayList<>();
        /** This phone on its Wi-Fi, hotspot or cable; null on none of them. */
        String address;
        /** It listens for this phone alone (127.0.0.1). */
        boolean onlyHere;
        /** It was turned away from its port: one below 1024, of which Android gives an app few or none. */
        boolean refused;
        /** Android leaves this app alone in the background. */
        boolean exempt;
        /** The processor cores the program may use, and all the phone has; 0 for no telling. */
        int cores;
        int allCores;

        /** What the card is built from. The rest moves in place ({@link #live}). */
        String shape() {
            return text + "|" + now.program + "|" + ports + "|" + address + "|" + onlyHere + refused + exempt
                    + "|" + (slow() ? cores : 0);
        }

        /** Started again by a phone that gives an app without a window its small cores only ({@link LinuxCores}). */
        boolean slow() {
            return LinuxCores.few(cores, allCores);
        }
    }

    /** What was read last, for {@link #findPorts}. */
    private volatile State before;

    /** Off the main thread, but for the screen's very first look. A few small files, and a socket per port named. */
    State read() {
        State s = new State();
        s.text = LinuxHeadless.programText(a);
        s.now = LinuxHeadless.now(a);
        PowerManager pm = a.getSystemService(PowerManager.class);
        s.exempt = pm == null || pm.isIgnoringBatteryOptimizations(a.getPackageName());
        if (s.text.isEmpty() || s.now.program == LinuxKeeper.OFF || s.now.program == LinuxKeeper.DONE) return s;
        if (s.now.program != LinuxKeeper.RUNNING) {
            s.refused = REFUSED.matcher(thisRun(LinuxHeadless.logTail(a, PEEK))).find();
            return s;
        }
        if (s.now.pid > 0) {
            s.cores = LinuxCores.of(String.valueOf(s.now.pid));
            s.allCores = LinuxCores.all();
        }
        findPorts(s);
        before = s;
        return s;
    }

    /**
     * Where the program answers. A server names its port in its command, or in
     * the first it prints, or else in the file it runs or its settings. What it
     * printed lately is asked last: that is for one that was busy with something
     * else first, and later on it is lines about requests, with numbers of every
     * kind.
     */
    private void findPorts(State s) {
        List<LinuxBrowser.Address> where = LinuxBrowser.addresses();
        s.address = where.isEmpty() ? null : where.get(0).ip;
        State was = before;
        // Found once is enough for as long as this run answers there.
        String known = was != null && was.now.pid == s.now.pid ? was.ports + "\n" : "";
        List<Integer> here = new ArrayList<>();
        if (open(s, here, known + s.text + "\n" + LinuxHeadless.logHead(a, s.now.log, PEEK))
                || open(s, here, source(s.text))
                || open(s, here, thisRun(LinuxHeadless.logTail(a, PEEK)))) return;
        // The one worth showing is one that other devices reach. These are not,
        // or the phone is on no network that has any.
        s.ports.addAll(here.subList(0, Math.min(3, here.size())));
        s.onlyHere = s.address != null && !here.isEmpty();
    }

    /** Of the ports named here, those open to other devices, three at most; and aside, those for this phone alone. */
    private static boolean open(State s, List<Integer> here, String text) {
        for (int port : portsIn(text)) {
            if (s.address != null && taken(s.address, port)) {
                if (s.ports.size() < 3) s.ports.add(port);
            } else if (!here.contains(port) && taken("127.0.0.1", port)) {
                here.add(port);
            }
        }
        return !s.ports.isEmpty();
    }

    private static final Pattern CD = Pattern.compile("(?:^|[\\s;&|])cd\\s+([^\\s;&|]+)");

    /** Where a server's settings are, in its folder in /etc: its sites first, as nginx has them on Alpine and on Debian. */
    private static final String[] SETTINGS = {"/http.d", "/conf.d", "/sites-enabled", ""};

    /**
     * What the last command goes by: the file it runs or is given (`node
     * server.js`), looked for where that command finds it, or else the settings
     * in /etc of a server that is started by its name alone (`nginx`). Of each
     * file the beginning.
     */
    private String source(String text) {
        File guest = new File(Linux.root(a), "rootfs");
        String at = "/root";
        for (Matcher m = CD.matcher(text); m.find(); ) at = path(at, m.group(1));
        String[] words = lastCommand(text).split("\\s+");
        for (String word : words) {
            String s = word.startsWith("-") ? "" : beginning(guest, path(at, word));
            if (!s.isEmpty()) return s;
        }
        String name = words[0].substring(words[0].lastIndexOf('/') + 1);
        if (name.isEmpty()) return "";
        StringBuilder all = new StringBuilder();
        for (String dir : SETTINGS) {
            String in = "/etc/" + (name.equals("httpd") ? "apache2" : name) + dir;
            String[] files = new File(guest, in).list();
            if (files == null) continue;
            Arrays.sort(files);
            for (String f : files) {
                if (all.length() < PEEK * 8) all.append(beginning(guest, in + "/" + f)).append('\n');
            }
        }
        return all.toString();
    }

    /** The beginning of this file of the guest's; "" when it is no file, or a program, whose numbers mean nothing. */
    private static String beginning(File guest, String path) {
        File f = new File(guest, path);
        byte[] b = new byte[PEEK * 4];
        int n = 0;
        try {
            if (Files.isSymbolicLink(f.toPath())) {
                // From the guest's root, where a link in there begins, unless it is one of proot's own.
                String to = Files.readSymbolicLink(f.toPath()).toString().replace('\\', '/');
                if (to.startsWith("/") && new File(guest, to).isFile()) f = new File(guest, to);
            }
            if (!f.isFile()) return "";
            try (FileInputStream in = new FileInputStream(f)) {
                for (int r; n < b.length && (r = in.read(b, n, b.length - n)) > 0; ) n += r;
            }
        } catch (IOException | RuntimeException e) {
            return "";
        }
        String s = new String(b, 0, n, StandardCharsets.UTF_8);
        return s.indexOf('\0') < 0 ? s : "";
    }

    /** A path as a command names it, from the guest's root. */
    private static String path(String at, String word) {
        word = word.replaceAll("[\"']", "");
        if (word.equals("~") || word.startsWith("~/")) return "/root" + word.substring(1);
        return word.startsWith("/") ? word : at + "/" + word;
    }

    /** A server turned away from its port: node, nginx, python, busybox and Go each say it in their own order. */
    private static final Pattern REFUSED = Pattern.compile(
            "(bind|listen).{0,300}(EACCES|permission denied)|(EACCES|permission denied).{0,300}(bind|listen)",
            Pattern.CASE_INSENSITIVE | Pattern.DOTALL);

    /** What the run going on now printed: each begins under a line with its time ({@link LinuxHeadless#START_MARK}). */
    static String thisRun(String log) {
        int at = -1;
        Matcher m = LinuxHeadless.START_MARK.matcher(log);
        while (m.find()) at = m.end();
        return at < 0 ? log : log.substring(at);
    }

    private static final Pattern NUMBER = Pattern.compile("(?<![\\d.])(?:80|443|\\d{4,5})(?![\\d.]*\\d)");

    /**
     * The numbers in this text that could be a port, in the order they come,
     * thirty at most: some programs have a lot to say first. Which of them is
     * one is not guessed at: {@link #taken} says. Below 1024 there are the web's
     * own two, which newer phones give to an app (doc/linux-without-a-desktop.md).
     */
    static List<Integer> portsIn(String text) {
        LinkedHashSet<Integer> out = new LinkedHashSet<>();
        Matcher m = NUMBER.matcher(text);
        while (out.size() < 30 && m.find()) {
            int n = Integer.parseInt(m.group());
            if (n >= 1024 && n <= 65535 || n == 80 || n == 443) out.add(n);
        }
        return new ArrayList<>(out);
    }

    /**
     * Something listens on this port at this address of the phone. Asked by
     * trying to have the port, since Android no longer shows an app who
     * listens where (/proc/net/tcp). It is bound and not listened on, so a
     * server starting this very moment gets its port all the same, and no
     * connection is made for the server to write into its log.
     */
    static boolean taken(String address, int port) {
        try (Socket s = new Socket()) {
            s.setReuseAddress(true);
            s.bind(new InetSocketAddress(InetAddress.getByName(address), port));
            return false;
        } catch (BindException e) {
            String why = String.valueOf(e.getMessage());
            return why.contains("EADDRINUSE") || why.contains("already in use");
        } catch (IOException | RuntimeException e) {
            return false;
        }
    }

    // ── the card ──

    /** The card, new, whenever its {@link State#shape} is another one. */
    View card(State s) {
        LinearLayout card = new LinearLayout(a);
        card.setOrientation(LinearLayout.VERTICAL);
        card.setPadding(a.dp(16), a.dp(16), a.dp(16), a.dp(16));
        card.setBackground(a.fill(LinuxHomeActivity.CARD, a.dp(24), LinuxHomeActivity.CARD_EDGE));
        line = null;
        boolean none = s.text.isEmpty();

        LinearLayout top = new LinearLayout(a);
        top.setGravity(Gravity.CENTER_VERTICAL);
        top.addView(a.iconChip(R.drawable.hm_ic_server, tint(s), 42, 13));
        LinearLayout words = new LinearLayout(a);
        words.setOrientation(LinearLayout.VERTICAL);
        if (none) {
            words.addView(a.text(a.getString(R.string.pg_none), 15.5f, LinuxHomeActivity.TITLE, 600));
            words.addView(under(a.text(a.getString(R.string.pg_none_sub), 13, LinuxHomeActivity.BODY, 400)));
        } else {
            TextView name = mono(lastCommand(s.text), 14);
            name.setSingleLine(true);
            name.setEllipsize(TextUtils.TruncateAt.END);
            // A command reads left to right in every language, and stands beside the icon in all of them.
            name.setTextAlignment(View.TEXT_ALIGNMENT_VIEW_START);
            words.addView(name);
            line = a.text(stateWords(s), 13, stateColor(s), 500);
            words.addView(under(line));
        }
        LinearLayout.LayoutParams wordsLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        wordsLp.setMarginStart(a.dp(14));
        top.addView(words, wordsLp);
        card.addView(top);

        for (int port : s.ports) card.addView(addressRow(s, port), gap(12));
        if (!s.ports.isEmpty() && s.address == null) card.addView(note(R.string.pg_no_network), gap(8));
        else if (s.onlyHere) card.addView(note(R.string.pg_only_here), gap(8));
        if (s.refused) card.addView(note(R.string.pg_refused), gap(10));
        // Asked for once there is something to lose by it.
        if (!none && !s.exempt && s.now.program != LinuxKeeper.OFF) card.addView(batteryRow(), gap(10));
        if (s.slow()) card.addView(slowRow(s), gap(10));

        LinearLayout buttons = new LinearLayout(a);
        if (none) {
            buttons.addView(a.smallButton(a.getString(R.string.pg_set_up), LinuxHomeActivity.AMBER,
                    LinuxHomeActivity.INK_ON_AMBER, this::edit), wide());
        } else {
            boolean up = s.now.program == LinuxKeeper.RUNNING || s.now.program == LinuxKeeper.WAITING;
            buttons.addView(third(up ? a.smallButton(a.getString(R.string.wb_stop), 0x14FFFFFF, LinuxHomeActivity.TITLE,
                            () -> press(false))
                    : a.smallButton(a.getString(R.string.wb_start), LinuxHomeActivity.AMBER,
                            LinuxHomeActivity.INK_ON_AMBER, () -> press(true))), wide());
            buttons.addView(third(a.smallButton(a.getString(R.string.pg_edit), 0x14FFFFFF, LinuxHomeActivity.TITLE,
                    this::edit)), beside());
            buttons.addView(third(a.smallButton(a.getString(R.string.pg_log), 0x14FFFFFF, LinuxHomeActivity.TITLE,
                    this::log)), beside());
        }
        card.addView(buttons, gap(16));
        return card;
    }

    /**
     * One of the three under a program. A third of the card is narrow for a
     * long word ("Bearbeiten"), and for every word where Android's text is set
     * large, so there it gets smaller and stays on its one line.
     */
    private TextView third(TextView b) {
        b.setMinWidth(0);
        b.setPadding(a.dp(8), 0, a.dp(8), 0);
        b.setMaxLines(1);
        int size = Math.round(b.getTextSize());
        b.setAutoSizeTextTypeUniformWithConfiguration(size / 2, size, 1, TypedValue.COMPLEX_UNIT_PX);
        return b;
    }

    /** The values that move, set where they stand. */
    void live(State s) {
        if (line != null) line.setText(stateWords(s));
    }

    private void press(boolean start) {
        DexLog.step("linux", "home: " + (start ? "start" : "stop") + " the program");
        if (start) LinuxService.programStart(a);
        else LinuxService.programStop(a);
        a.pollSoon();
    }

    private static int tint(State s) {
        if (s.text.isEmpty()) return LinuxHomeActivity.BLUE;
        return s.now.program == LinuxKeeper.OFF ? LinuxHomeActivity.GREY : stateColor(s);
    }

    private static int stateColor(State s) {
        switch (s.now.program) {
            case LinuxKeeper.RUNNING: return LinuxHomeActivity.GREEN;
            case LinuxKeeper.WAITING: return LinuxHomeActivity.AMBER;
            default: return LinuxHomeActivity.BODY;
        }
    }

    private String stateWords(State s) {
        long now = System.currentTimeMillis();
        switch (s.now.program) {
            case LinuxKeeper.RUNNING:
                return a.getString(R.string.pg_running, clock((now - s.now.at) / 1000));
            case LinuxKeeper.WAITING:
                return a.getString(R.string.pg_waiting, s.now.exit, Math.max(0, (s.now.at - now + 999) / 1000));
            case LinuxKeeper.DONE:
                return a.getString(R.string.pg_done);
            default:
                return a.getString(R.string.pg_off);
        }
    }

    /** 1:02:03, or 4:02:03:04 from a day on. */
    static String clock(long secs) {
        secs = Math.max(0, secs);
        String s = String.format(Locale.US, "%d:%02d:%02d", secs / 3600 % 24, secs / 60 % 60, secs % 60);
        return secs < 86400 ? s : secs / 86400 + ":" + (s.length() < 8 ? "0" : "") + s;
    }

    /** Where a command runs and with what: `cd /root/app && ` and the like before it. */
    private static final Pattern SETTING = Pattern.compile("^(?:(?:cd|export)\\s[^;&|]*(?:&&|;)\\s*)+");
    /** The end of a block, or a last line that only waits for the ones above it. */
    private static final Pattern NO_COMMAND = Pattern.compile("#.*|fi|done|esac|[)}]|EOF|wait( .*)?|");

    /**
     * What to call it: its last line that does something, since that is the one
     * that stays, as the sheet says. Without the words around the command, for
     * which a phone's card has no room.
     */
    static String lastCommand(String text) {
        // Of a program in another language than the shell's no line is a command.
        if (text.startsWith("#!") && !text.split("\n", 2)[0].trim().endsWith("sh")) return "start.sh";
        String spare = "start.sh";
        // One command over several lines is one.
        String[] lines = text.replaceAll("[ \t]*\\\\\n[ \t]*", " ").split("\n");
        for (int i = lines.length - 1; i >= 0; i--) {
            String l = SETTING.matcher(lines[i].trim()).replaceFirst("");
            if (NO_COMMAND.matcher(l).matches()) continue;
            if (!l.startsWith("cd ") && !l.startsWith("export ")) return l.replaceFirst("^exec\\s+", "");
            spare = l;
        }
        return spare;
    }

    /** One address: pressed it opens in the phone's browser, and beside it is Copy. */
    private View addressRow(State s, int port) {
        String at = (s.address == null || s.onlyHere ? "127.0.0.1" : s.address) + ":" + port;
        LinearLayout row = new LinearLayout(a);
        row.setGravity(Gravity.CENTER_VERTICAL);
        row.setMinimumHeight(a.dp(48));
        row.setPaddingRelative(a.dp(14), 0, a.dp(2), 0);
        row.setBackground(a.pressable(0x0FFFFFFF, a.dp(14), 0x14FFFFFF));
        TextView t = mono(at, 14.5f);
        t.setSingleLine(true);
        t.setTextAlignment(View.TEXT_ALIGNMENT_VIEW_START);
        row.addView(t, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        ImageView copy = new ImageView(a);
        copy.setImageDrawable(a.tinted(R.drawable.hm_ic_copy, LinuxHomeActivity.BODY));
        copy.setScaleType(ImageView.ScaleType.CENTER);
        copy.setBackground(a.pressable(0, a.dp(12), 0));
        LinuxHomeActivity.asButton(copy, a.getString(R.string.rm_copy));
        copy.setOnClickListener(v -> copy(at));
        row.addView(copy, new LinearLayout.LayoutParams(a.dp(44), a.dp(44)));
        LinuxHomeActivity.asButton(row, a.getString(R.string.pg_open, at));
        row.setOnClickListener(v -> {
            try {
                a.startActivity(new Intent(Intent.ACTION_VIEW,
                        Uri.parse((port == 443 ? "https://" : "http://") + at))
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            } catch (Exception e) {
                copy(at); // no browser on this phone: the address is for another one
            }
        });
        return row;
    }

    private void copy(String words) {
        ClipboardManager cm = a.getSystemService(ClipboardManager.class);
        if (cm == null) return;
        cm.setPrimaryClip(ClipData.newPlainText("Linux", words));
        // From Android 13 on, the phone says so itself.
        if (Build.VERSION.SDK_INT < 33) Toast.makeText(a, R.string.rm_copied, Toast.LENGTH_SHORT).show();
    }

    /**
     * Android's own question. A phone left alone puts every app to sleep that
     * it was not told to leave running, and a server with it; Samsung's sweep
     * ends the app altogether after some days.
     */
    private View batteryRow() {
        return amberRow(a.getString(R.string.pg_battery), R.string.rm_battery_allow, () -> {
            try {
                a.startActivity(new Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS,
                        Uri.parse("package:" + a.getPackageName())));
            } catch (Exception e) {
                try {
                    a.startActivity(new Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS));
                } catch (Exception ignored) {
                    // a phone without either: nothing to ask it
                }
            }
        });
    }

    /**
     * The program came back by itself after Android ended Linux, or after the
     * phone restarted, with none of the app's windows on screen, and a program
     * stays on the cores it was started on. Started from here it has them all.
     * Not done unasked: whoever uses the server would be cut off.
     */
    private View slowRow(State s) {
        return amberRow(a.getString(R.string.pg_cores, s.cores, s.allCores), R.string.pg_restart, () -> {
            DexLog.step("linux", "home: restart the program, for more than " + s.cores + " cores");
            LinuxService.programRestart(a);
            a.pollSoon();
        });
    }

    /** Something to know about, and the button that settles it. */
    private View amberRow(String words, int button, Runnable pressed) {
        LinearLayout row = new LinearLayout(a);
        row.setGravity(Gravity.CENTER_VERTICAL);
        TextView t = a.text(words, 12.5f, LinuxHomeActivity.AMBER, 400);
        t.setLineSpacing(0, 1.12f);
        row.addView(t, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        TextView go = a.smallButton(a.getString(button), 0x14FFB547, LinuxHomeActivity.AMBER, pressed);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.setMarginStart(a.dp(12));
        row.addView(go, lp);
        return row;
    }

    // ── its commands ──

    /** The sheet they are written in. Saved with nothing in it, there is no program any more. */
    void edit() {
        if (a.isFinishing() || sheet != null && sheet.isShowing()) return;
        String before = LinuxHeadless.programText(a);
        Dialog d = dialog();
        LinearLayout panel = panel();

        LinearLayout in = new LinearLayout(a);
        in.setOrientation(LinearLayout.VERTICAL);
        in.setPaddingRelative(a.dp(24), a.dp(22), a.dp(24), a.dp(4));
        TextView head = a.text(a.getString(R.string.pg_none), 19, LinuxHomeActivity.TITLE, 700);
        if (Build.VERSION.SDK_INT >= 28) head.setAccessibilityHeading(true);
        in.addView(head);
        TextView body = a.text(a.getString(R.string.pg_edit_body), 14, LinuxHomeActivity.BODY, 400);
        body.setLineSpacing(0, 1.18f);
        in.addView(body, gap(8));

        EditText box = new EditText(a);
        box.setText(before);
        box.setHint("cd /root/site\nnode server.js");
        box.setContentDescription(a.getString(R.string.pg_commands));
        box.setTextColor(MONO);
        box.setHintTextColor(0xFF5D697B);
        box.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14);
        // A keyboard that corrects words or puts in curly quotes breaks a command.
        box.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_MULTI_LINE
                | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS | InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD);
        box.setTypeface(Typeface.MONOSPACE);
        box.setTextDirection(View.TEXT_DIRECTION_LTR);
        box.setTextAlignment(View.TEXT_ALIGNMENT_VIEW_START);
        box.setLayoutDirection(View.LAYOUT_DIRECTION_LTR);
        box.setGravity(Gravity.TOP | Gravity.LEFT);
        box.setMinLines(4);
        box.setMaxLines(12);
        box.setPadding(a.dp(14), a.dp(12), a.dp(14), a.dp(12));
        box.setBackground(a.fill(0xFF0B0F16, a.dp(14), 0x24FFFFFF));
        in.addView(box, gap(14));

        // Ticked the first time: a server is there to be there. After that it
        // is whatever was chosen, here or in Settings.
        boolean first = before.isEmpty();
        CheckBox boot = tick(in, R.string.hm_set_boot, R.string.pg_boot_sub, first || LinuxBoot.enabled(a));
        CheckBox awake = tick(in, R.string.pg_awake, R.string.pg_awake_sub, LinuxHeadless.keepAwake(a));

        ScrollView scroll = scroll();
        scroll.setVerticalScrollBarEnabled(false);
        scroll.addView(in);
        panel.addView(scroll, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));

        TextView save = a.smallButton(a.getString(R.string.pg_save), LinuxHomeActivity.AMBER,
                LinuxHomeActivity.INK_ON_AMBER, () -> {
                    if (save(box.getText().toString(), boot.isChecked(), awake.isChecked())) d.dismiss();
                });
        Runnable name = () -> {
            String words = a.getString(box.getText().toString().trim().isEmpty()
                    ? R.string.hm_apps_save : R.string.pg_save);
            save.setText(words);
            save.setContentDescription(words);
        };
        box.addTextChangedListener(new TextWatcher() {
            @Override
            public void beforeTextChanged(CharSequence s, int start, int count, int after) {
            }

            @Override
            public void onTextChanged(CharSequence s, int start, int was, int count) {
            }

            @Override
            public void afterTextChanged(Editable s) {
                name.run();
            }
        });
        name.run();
        panel.addView(row(a.smallButton(a.getString(R.string.ln_close_cancel), 0, LinuxHomeActivity.TITLE,
                d::dismiss), save));
        // What was typed is not lost to a tap beside the sheet.
        show(d, panel, ViewGroup.LayoutParams.WRAP_CONTENT, false);
        if (first) box.requestFocus();
    }

    private boolean save(String text, boolean boot, boolean awake) {
        if (!LinuxHeadless.saveProgram(a, text)) {
            Toast.makeText(a, R.string.pg_not_saved, Toast.LENGTH_LONG).show();
            return false;
        }
        boolean none = text.trim().isEmpty();
        if (!none && boot != LinuxBoot.enabled(a)) LinuxBoot.setEnabled(a, boot);
        LinuxHeadless.setKeepAwake(a, awake);
        DexLog.step("linux", "home: the program was " + (none ? "taken away" : "saved"));
        if (none) LinuxService.programStop(a);
        else LinuxService.programRestart(a);
        a.pollSoon();
        return true;
    }

    /** One switch of the sheet: the whole row is the target, and reads as a checkbox. */
    private CheckBox tick(LinearLayout into, int nameRes, int subRes, boolean on) {
        LinearLayout row = new LinearLayout(a);
        row.setGravity(Gravity.CENTER_VERTICAL);
        row.setMinimumHeight(a.dp(56));
        row.setPaddingRelative(0, a.dp(8), a.dp(8), a.dp(8));
        row.setBackground(a.pressable(0, a.dp(14), 0));
        CheckBox box = new CheckBox(a);
        box.setChecked(on);
        box.setClickable(false);
        box.setFocusable(false);
        box.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        box.setButtonTintList(new android.content.res.ColorStateList(
                new int[][]{{android.R.attr.state_checked}, {}}, new int[]{LinuxHomeActivity.AMBER, 0x80FFFFFF}));
        row.addView(box);
        LinearLayout words = new LinearLayout(a);
        words.setOrientation(LinearLayout.VERTICAL);
        words.addView(a.text(a.getString(nameRes), 14.5f, LinuxHomeActivity.TITLE, 500));
        words.addView(under(a.text(a.getString(subRes), 12.5f, LinuxHomeActivity.BODY, 400)));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        lp.setMarginStart(a.dp(6));
        row.addView(words, lp);
        row.setContentDescription(a.getString(nameRes) + ", " + a.getString(subRes));
        row.setAccessibilityDelegate(new View.AccessibilityDelegate() {
            @Override
            public void onInitializeAccessibilityNodeInfo(View host, AccessibilityNodeInfo info) {
                super.onInitializeAccessibilityNodeInfo(host, info);
                info.setClassName(CheckBox.class.getName());
                info.setCheckable(true);
                info.setChecked(box.isChecked());
            }
        });
        row.setOnClickListener(v -> box.setChecked(!box.isChecked()));
        into.addView(row, gap(6));
        return box;
    }

    // ── what it printed ──

    private void log() {
        if (a.isFinishing() || sheet != null && sheet.isShowing()) return;
        Dialog d = dialog();
        LinearLayout panel = panel();
        TextView head = a.text(a.getString(R.string.pg_log), 19, LinuxHomeActivity.TITLE, 700);
        head.setPaddingRelative(a.dp(24), a.dp(20), a.dp(24), a.dp(10));
        panel.addView(head);
        TextView out = mono("", 12);
        out.setTextIsSelectable(true);
        out.setPadding(a.dp(14), a.dp(10), a.dp(14), a.dp(10));
        ScrollView scroll = scroll();
        scroll.setFillViewport(true);
        scroll.setBackground(a.fill(0xFF0B0F16, 0, 0));
        scroll.addView(out);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f);
        panel.addView(scroll, lp);
        panel.addView(row(a.smallButton(a.getString(R.string.rm_copy), 0, LinuxHomeActivity.TITLE,
                        () -> copy(out.getText().toString())),
                a.smallButton(a.getString(R.string.sc_close), 0x14FFFFFF, LinuxHomeActivity.TITLE, d::dismiss)));
        // Room for some lines from the start, so that the sheet does not grow with them.
        show(d, panel, a.getResources().getDisplayMetrics().heightPixels * 3 / 4, true);

        Runnable look = new Runnable() {
            private long size = -1;
            private long at = -1;

            @Override
            public void run() {
                if (!d.isShowing() || a.isDestroyed()) return;
                File f = LinuxHeadless.programLog(a);
                if (f.length() != size || f.lastModified() != at) {
                    size = f.length();
                    at = f.lastModified();
                    // At its end it follows what comes. Scrolled up, someone is reading.
                    boolean end = out.length() == 0
                            || scroll.getScrollY() + scroll.getHeight() >= out.getHeight() - a.dp(24);
                    String s = LinuxHeadless.logTail(a, LOG);
                    out.setText(s.isEmpty() ? a.getString(R.string.pg_log_empty) : s);
                    if (end) scroll.post(() -> scroll.scrollTo(0, out.getHeight()));
                }
                out.postDelayed(this, 1000);
            }
        };
        look.run();
    }

    // ── the sheets ──

    void closeSheet() {
        if (sheet != null) sheet.dismiss();
        sheet = null;
    }

    void resized() {
        if (sheet != null && sheet.isShowing()) a.sizeDialog(sheet, 560);
    }

    private Dialog dialog() {
        Dialog d = new Dialog(a);
        d.requestWindowFeature(Window.FEATURE_NO_TITLE);
        return d;
    }

    /**
     * What scrolls in a sheet. Opened after something was typed with a real
     * keyboard, a sheet's focus begins there, and Android draws what has it in
     * a lighter colour: all of the sheet but its buttons.
     */
    private ScrollView scroll() {
        ScrollView s = new ScrollView(a);
        s.setDefaultFocusHighlightEnabled(false);
        return s;
    }

    private LinearLayout panel() {
        LinearLayout panel = new LinearLayout(a);
        panel.setOrientation(LinearLayout.VERTICAL);
        panel.setBackground(a.fill(0xFF161D2A, a.dp(26), LinuxHomeActivity.CARD_EDGE));
        return panel;
    }

    /**
     * Show a sheet in the middle of the room that is left, the keyboard's taken
     * off: what is in the middle of the sheet gives way to it, not the buttons.
     * The window is as large as the screen for that. One as large as its sheet
     * was moved away from the keyboard by Android, and no longer is where apps
     * draw from edge to edge (Android 15).
     *
     * @param height the sheet's: pixels, or as much as it needs
     * @param beside whether a tap beside the sheet closes it
     */
    private void show(Dialog d, LinearLayout panel, int height, boolean beside) {
        FrameLayout room = new FrameLayout(a);
        int screen = a.getResources().getDisplayMetrics().widthPixels;
        panel.setClickable(true); // or a tap on it would be one beside it
        room.addView(panel, new FrameLayout.LayoutParams(Math.min(screen - a.dp(32), a.dp(560)), height,
                Gravity.CENTER));
        room.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        if (beside) room.setOnClickListener(v -> d.cancel());
        // What can be pressed is also what a real keyboard's keys go to, and the
        // whole sheet would light up at the first of them (see scroll()).
        panel.setFocusable(false);
        room.setFocusable(false);
        if (Build.VERSION.SDK_INT >= 30) {
            room.setOnApplyWindowInsetsListener((v, insets) -> {
                android.graphics.Insets i = insets.getInsets(WindowInsets.Type.systemBars()
                        | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
                v.setPadding(i.left, i.top, i.right, i.bottom);
                return insets;
            });
        }
        DexFonts.applyTo(a, panel);
        DexCursors.decorate(panel);
        d.setContentView(room);
        Window w = d.getWindow();
        if (w != null) {
            w.setBackgroundDrawable(new ColorDrawable(0));
            w.setLayout(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT);
            // Before Android 11 this is what takes the keyboard's room off the window.
            w.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE);
            if (Build.VERSION.SDK_INT >= 30) w.setDecorFitsSystemWindows(false);
        }
        d.setOnDismissListener(x -> {
            if (sheet == d) sheet = null;
        });
        sheet = d;
        d.show();
    }

    private View row(View first, View second) {
        LinearLayout row = new LinearLayout(a);
        row.setGravity(Gravity.END | Gravity.CENTER_VERTICAL);
        row.setPaddingRelative(a.dp(20), a.dp(10), a.dp(20), a.dp(18));
        row.addView(first);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.setMarginStart(a.dp(8));
        row.addView(second, lp);
        return row;
    }

    // ── small helpers ──

    /** Commands, addresses and output: the same way round in every language. */
    private TextView mono(String words, float sp) {
        TextView t = new TextView(a);
        t.setText(words);
        t.setTextSize(TypedValue.COMPLEX_UNIT_SP, sp);
        t.setTextColor(MONO);
        t.setTypeface(Typeface.MONOSPACE);
        t.setTextDirection(View.TEXT_DIRECTION_LTR);
        t.setGravity(Gravity.START);
        return t;
    }

    private TextView note(int res) {
        TextView t = a.text(a.getString(res), 12.5f, LinuxHomeActivity.BODY, 400);
        t.setLineSpacing(0, 1.12f);
        return t;
    }

    private TextView under(TextView t) {
        t.setLineSpacing(0, 1.12f);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.topMargin = a.dp(2);
        t.setLayoutParams(lp);
        return t;
    }

    private LinearLayout.LayoutParams gap(int above) {
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.topMargin = a.dp(above);
        return lp;
    }

    private static LinearLayout.LayoutParams wide() {
        return new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
    }

    private LinearLayout.LayoutParams beside() {
        LinearLayout.LayoutParams lp = wide();
        lp.setMarginStart(a.dp(8));
        return lp;
    }
}
