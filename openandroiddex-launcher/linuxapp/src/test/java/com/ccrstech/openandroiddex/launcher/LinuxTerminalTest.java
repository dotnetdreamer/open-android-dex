package com.ccrstech.openandroiddex.launcher;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Insets;
import android.os.SystemClock;
import android.provider.Settings;
import android.text.InputType;
import android.view.InputDevice;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.WindowInsets;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.widget.OverScroller;
import android.widget.TextView;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;
import org.robolectric.annotation.Implements;
import org.robolectric.annotation.LooperMode;
import org.robolectric.util.ReflectionHelpers;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.concurrent.BlockingQueue;

/**
 * The terminal's window (doc/linux-without-a-desktop.md): what a keyboard on
 * the screen, the row of keys above it, a real keyboard, a finger and a mouse
 * send to the program, what is selected and copied, and the tabs. Pictures of
 * it when asked for ({@code -PbrowserShots=<folder>}).
 *
 * <p>Off a phone: {@link PtyShadow} writes down what would be started. A
 * terminal that a test types into is made without its threads, so what was
 * typed stays to be looked at and what it "printed" is fed to it.
 */
@RunWith(RobolectricTestRunner.class)
@LooperMode(LooperMode.Mode.PAUSED)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = 34, qualifiers = "w412dp-h892dp-xxhdpi",
        shadows = {BrowserDisplayShadow.class, PtyShadow.class, PtyShadow.Master.class,
                LinuxTerminalTest.Scroller.class},
        instrumentedPackages = {"com.ccrstech.openandroiddex.launcher"})
public class LinuxTerminalTest {

    private static final String ESC = "\033";

    /** Android's own scroller, in place of Robolectric's, which has no fling. */
    @Implements(OverScroller.class)
    public static class Scroller {
    }

    private Context app;
    private LinuxHeadless headless;
    private ActivityController<LinuxTerminalActivity> window;

    @Before
    public void phone() throws Exception {
        BrowserTestKit.phone();
        app = RuntimeEnvironment.getApplication();
        PtyShadow.reset();
        ReflectionHelpers.setStaticField(LinuxHeadless.class, "one", null);
        Settings.Global.putString(app.getContentResolver(), ChildProcessLimit.FLAG, "false");
        app.getSharedPreferences("linux-terminal", Context.MODE_PRIVATE).edit().clear().commit();
        File root = Linux.root(app);
        assertTrue(Linux.select(app, LinuxDistro.ALPINE, true, List.of()));
        put(new File(root, "rootfs/etc/passwd"), "root:x:0:0:root:/root:/bin/sh\n");
        put(new File(root, "rootfs/bin/sh"), "");
        put(new File(root, "apps.done"), "none\n");
        put(new File(root, ".stamp-base"), "");
        put(new File(root, ".no-desktop"), "");
        put(new File(root, ".stamp-rootfs"), "");
        put(new File(root, ".stamp-version"), Linux.PAYLOAD_VERSION + "\n");
        put(new File(root, "state.env"), "VERSION=" + Linux.PAYLOAD_VERSION + "\nFEATURES="
                + Linux.FEATURE_LEVEL + "\nPHASE=ready\nPCT=100\nMSG=ready\n");
        headless = LinuxHeadless.of(app);
        BrowserTestKit.drainServices();
    }

    @After
    public void quiet() {
        if (window != null) window.pause().stop().destroy();
        PtyShadow.reset();
        ReflectionHelpers.setStaticField(LinuxHeadless.class, "one", null);
    }

    private static void put(File f, String text) throws Exception {
        File dir = f.getParentFile();
        if (dir != null) dir.mkdirs();
        Files.write(f.toPath(), text.getBytes(StandardCharsets.UTF_8));
    }

    // ── a terminal nobody is at the other end of ──

    private static int pids = 1 << 25;

    /** One more tab, which was opened at this size. */
    private LinuxHeadless.Session tab(int rows, int cols) {
        LinuxPty.Child c = new LinuxPty.Child(pids++, -1);
        LinuxHeadless.Session s = ReflectionHelpers.callConstructor(LinuxHeadless.Session.class,
                ReflectionHelpers.ClassParameter.from(LinuxHeadless.class, headless),
                ReflectionHelpers.ClassParameter.from(LinuxPty.Child.class, c),
                ReflectionHelpers.ClassParameter.from(int.class, rows),
                ReflectionHelpers.ClassParameter.from(int.class, cols));
        List<LinuxHeadless.Session> all = ReflectionHelpers.getField(headless, "sessions");
        int n = 0;
        for (LinuxHeadless.Session o : all) n = Math.max(n, o.number);
        s.number = n + 1;
        all.add(s);
        Map<Integer, LinuxHeadless.Session> proots = ReflectionHelpers.getField(headless, "proots");
        proots.put(s.pid, s);
        return s;
    }

    private static void prints(LinuxHeadless.Session s, String text) {
        byte[] b = text.getBytes(StandardCharsets.UTF_8);
        s.term.feed(b, 0, b.length);
        Runnable r = s.onOutput;
        if (r != null) r.run();
    }

    /** What the program got since the last time this was asked, with the bytes a letter has no picture of spelled. */
    private static String typed(LinuxHeadless.Session s) {
        BlockingQueue<byte[]> q = ReflectionHelpers.getField(s, "typed");
        ByteArrayOutputStream all = new ByteArrayOutputStream();
        for (byte[] b; (b = q.poll()) != null; ) all.write(b, 0, b.length);
        StringBuilder out = new StringBuilder();
        for (char c : new String(all.toByteArray(), StandardCharsets.UTF_8).toCharArray()) {
            if (c == 0x1b) out.append("<ESC>");
            else if (c == '\r') out.append("<CR>");
            else if (c == '\t') out.append("<TAB>");
            else if (c == 0x7f) out.append("<DEL>");
            else if (c < ' ') out.append('^').append((char) (c + 64));
            else out.append(c);
        }
        return out.toString();
    }

    private LinuxTerminalActivity open() throws Exception {
        window = Robolectric.buildActivity(LinuxTerminalActivity.class,
                new Intent(app, LinuxTerminalActivity.class)).setup();
        window.windowFocusChanged(true);
        BrowserTestKit.settle(400);
        return window.get();
    }

    private static TermView view(LinuxTerminalActivity a) {
        return ReflectionHelpers.getField(a, "view");
    }

    private static View decor(LinuxTerminalActivity a) {
        return a.getWindow().getDecorView();
    }

    private String s(int res, Object... args) {
        return app.getString(res, args);
    }

    /** Down and up again on one of the keys above the keyboard. */
    private void key(LinuxTerminalActivity a, int nameRes) {
        key(a, s(nameRes));
    }

    private void key(LinuxTerminalActivity a, String name) {
        View k = BrowserTestKit.byDescription(decor(a), name);
        assertNotNull("no key " + name, k);
        touch(k, MotionEvent.ACTION_DOWN, 4, 4);
        touch(k, MotionEvent.ACTION_UP, 4, 4);
    }

    private long downAt;

    private void touch(View v, int action, float x, float y) {
        long now = SystemClock.uptimeMillis();
        if (action == MotionEvent.ACTION_DOWN) downAt = now;
        MotionEvent e = MotionEvent.obtain(downAt, now, action, x, y, 0);
        e.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        v.dispatchTouchEvent(e);
        e.recycle();
    }

    private void mouse(View v, int action, float x, float y, int buttons, int meta) {
        long now = SystemClock.uptimeMillis();
        if (action == MotionEvent.ACTION_DOWN) downAt = now;
        MotionEvent.PointerProperties p = new MotionEvent.PointerProperties();
        p.id = 0;
        p.toolType = MotionEvent.TOOL_TYPE_MOUSE;
        MotionEvent.PointerCoords c = new MotionEvent.PointerCoords();
        c.x = x;
        c.y = y;
        MotionEvent e = MotionEvent.obtain(downAt, now, action, 1, new MotionEvent.PointerProperties[]{p},
                new MotionEvent.PointerCoords[]{c}, meta, buttons, 1, 1, 0, 0, InputDevice.SOURCE_MOUSE, 0);
        v.dispatchTouchEvent(e);
        e.recycle();
    }

    private void press(TermView v, int code, int meta) {
        long now = SystemClock.uptimeMillis();
        v.dispatchKeyEvent(new KeyEvent(now, now, KeyEvent.ACTION_DOWN, code, 0, meta,
                KeyCharacterMap.VIRTUAL_KEYBOARD, 0));
        v.dispatchKeyEvent(new KeyEvent(now, now, KeyEvent.ACTION_UP, code, 0, meta,
                KeyCharacterMap.VIRTUAL_KEYBOARD, 0));
    }

    /** The middle of a cell, on the screen as it is. */
    private static float[] cell(TermView v, int row, int col) {
        int w = ReflectionHelpers.getField(v, "cellW");
        int h = ReflectionHelpers.getField(v, "cellH");
        int pad = ReflectionHelpers.getField(v, "pad");
        return new float[]{pad + (col + 0.5f) * w, pad / 2f + (row + 0.5f) * h};
    }

    private static String firstRowShown(TermView v, LinuxHeadless.Session s) {
        boolean following = ReflectionHelpers.getField(v, "following");
        long top = ReflectionHelpers.getField(v, "viewTop");
        int h = ReflectionHelpers.getField(v, "cellH");
        long row = following ? s.term.screenTop() : top / h;
        return s.term.text(row, 0, row, s.term.cols() - 1).trim();
    }

    private void shot(LinuxTerminalActivity a, String name) throws Exception {
        Bitmap b = BrowserTestKit.window(a);
        BrowserTestKit.save(b, name);
    }

    // ── opening ──

    @Test
    public void theFirstTerminalIsOpenedAtTheSizeOfTheWindow() throws Exception {
        LinuxTerminalActivity a = open();
        for (int i = 0; i < 50 && headless.sessions().isEmpty(); i++) BrowserTestKit.settle(100);
        assertEquals("one shell for one window", 1, PtyShadow.started.size());
        PtyShadow.Started p = PtyShadow.started.get(0);
        int[] room = view(a).room();
        assertEquals(room[0], p.rows);
        assertEquals(room[1], p.cols);
        assertTrue("a phone held upright has room for a shell: " + p.rows + "x" + p.cols,
                p.cols >= 40 && p.rows >= 30);
        assertEquals("/system/bin/sh", p.argv.get(0));
        assertTrue(p.argv.get(1), p.argv.get(1).replace('\\', '/').endsWith("/linux-run.sh"));
        assertEquals("term", p.argv.get(2));
        assertEquals(Linux.root(app).getAbsolutePath(), p.cwd);
        assertEquals("alpine", p.env.get("LINUX_DISTRO"));
        assertTrue(new File(p.env.get("LINUX_PROC_STAT")).isFile());
        assertTrue("the script is the APK's own", new File(Linux.root(app), "linux-run.sh").length() > 1000);

        LinuxHeadless.Session only = headless.sessions().get(0);
        assertEquals(1, only.number);
        BrowserTestKit.settle(200);
        assertNotNull(BrowserTestKit.byDescription(decor(a), s(R.string.te_tab, 1)));
        assertTrue("how this Linux installs something is said once: " + only.term.screenText(),
                only.term.screenText().contains("apk add"));
        assertTrue("something runs now", LinuxHeadless.now(app).on);
        assertEquals("GUEST", BrowserTestKit.actions(BrowserTestKit.drainServices()).get(0));

        BrowserTestKit.byDescription(decor(a), s(R.string.te_new)).performClick();
        for (int i = 0; i < 50 && headless.sessions().size() < 2; i++) BrowserTestKit.settle(100);
        BrowserTestKit.settle(200);
        assertEquals(2, PtyShadow.started.size());
        assertNotNull(BrowserTestKit.byDescription(decor(a), s(R.string.te_tab, 2)));
        assertFalse("and not above every terminal",
                headless.sessions().get(1).term.screenText().contains("apk add"));
    }

    @Test
    public void aTerminalThatDoesNotStartSaysWhy() throws Exception {
        PtyShadow.refuse = "no space left on device";
        LinuxTerminalActivity a = open();
        BrowserTestKit.settle(600);
        assertFalse("the window stays, to be read", a.isFinishing());
        assertTrue(BrowserTestKit.texts(decor(a)).toString(),
                BrowserTestKit.showsText(decor(a), s(R.string.te_failed, "no space left on device")));
        shot(a, "terminal-refused");
        // And the button beside it is the way to try again.
        PtyShadow.refuse = null;
        BrowserTestKit.byDescription(decor(a), s(R.string.te_new)).performClick();
        for (int i = 0; i < 50 && headless.sessions().isEmpty(); i++) BrowserTestKit.settle(100);
        BrowserTestKit.settle(200);
        assertFalse(BrowserTestKit.showsText(decor(a), s(R.string.te_failed, "no space left on device")));
        assertEquals(1, headless.sessions().size());
    }

    @Test
    public void withoutALinuxTheWindowIsTheHomeScreen() throws Exception {
        // Reinstall and Uninstall take all of it away, these two with the rest.
        for (String gone : new String[]{"state.env", ".no-desktop"}) {
            assertTrue(new File(Linux.root(app), gone).delete());
        }
        LinuxTerminalActivity a = open();
        assertTrue(a.isFinishing());
        Intent next = org.robolectric.Shadows.shadowOf((android.app.Application) app).getNextStartedActivity();
        assertEquals(LinuxHomeActivity.class.getName(), next.getComponent().getClassName());
    }

    // ── a keyboard on the screen ──

    @Test
    public void whatAKeyboardOnTheScreenWritesIsTyped() throws Exception {
        LinuxHeadless.Session s = tab(30, 40);
        TermView v = view(open());
        typed(s);
        EditorInfo info = new EditorInfo();
        InputConnection in = v.onCreateInputConnection(info);
        assertEquals("nothing is corrected, suggested or learnt",
                InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS,
                info.inputType & (InputType.TYPE_MASK_VARIATION | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS));
        assertNotEquals(0, info.imeOptions & EditorInfo.IME_FLAG_NO_FULLSCREEN);

        in.commitText("ls -la", 1);
        assertEquals("ls -la", typed(s));
        in.commitText("\n", 1);
        assertEquals("Enter, however it comes", "<CR>", typed(s));
        in.performEditorAction(EditorInfo.IME_ACTION_DONE);
        assertEquals("<CR>", typed(s));

        // A word the keyboard is still at: each state of it, as keys.
        in.setComposingText("h", 1);
        in.setComposingText("he", 1);
        in.setComposingText("hel", 1);
        assertEquals("hel", typed(s));
        in.setComposingText("help", 1);
        in.commitText("hello ", 1);
        assertEquals("p<DEL>lo ", typed(s));
        in.setComposingText("teh", 1);
        in.commitText("the ", 1);
        assertEquals("teh<DEL><DEL>he ", typed(s));
        in.setComposingText("abc", 1);
        in.finishComposingText();
        in.commitText("d", 1);
        assertEquals("what is finished stays", "abcd", typed(s));

        in.deleteSurroundingText(3, 0);
        assertEquals("<DEL><DEL><DEL>", typed(s));
        in.deleteSurroundingText(0, 1);
        assertEquals("<ESC>[3~", typed(s));

        in.commitText("né 日本 😀", 1);
        assertEquals("né 日本 😀", typed(s));
        in.setComposingText("😀", 1);
        in.setComposingText("😁", 1);
        assertEquals("a pair of surrogates is one character to take back",
                "😀<DEL>😁", typed(s));
        in.finishComposingText();

        // From the keyboard's own clipboard: a paste, which a shell is told of.
        prints(s, ESC + "[?2004h");
        in.commitText("one\ntwo\n", 1);
        assertEquals("<ESC>[200~one<CR>two<CR><ESC>[201~", typed(s));
        prints(s, ESC + "[?2004l");
        in.commitText("one\ntwo", 1);
        assertEquals("one<CR>two", typed(s));
    }

    @Test
    public void theKeysAboveTheKeyboardAreTheOnesItLeavesOut() throws Exception {
        LinuxHeadless.Session s = tab(30, 40);
        LinuxTerminalActivity a = open();
        TermView v = view(a);
        InputConnection in = v.onCreateInputConnection(new EditorInfo());
        typed(s);
        key(a, R.string.vw_key_esc);
        key(a, R.string.vw_key_tab);
        key(a, R.string.vw_key_up);
        key(a, R.string.vw_key_down);
        key(a, R.string.vw_key_left);
        key(a, R.string.vw_key_right);
        key(a, R.string.vw_key_home);
        key(a, R.string.vw_key_end);
        key(a, R.string.vw_key_pg_up);
        key(a, R.string.vw_key_pg_dn);
        assertEquals("<ESC><TAB><ESC>[A<ESC>[B<ESC>[D<ESC>[C<ESC>[H<ESC>[F<ESC>[5~<ESC>[6~", typed(s));
        for (String c : new String[]{"/", "-", "|", "~"}) key(a, c);
        assertEquals("/-|~", typed(s));
        // An editor asks for the other kind of arrows.
        prints(s, ESC + "[?1h");
        key(a, R.string.vw_key_up);
        assertEquals("<ESC>OA", typed(s));
        prints(s, ESC + "[?1l");

        // Ctrl, then a letter from the keyboard: once.
        key(a, R.string.vw_key_ctrl);
        assertEquals("nothing by itself", "", typed(s));
        View ctrl = BrowserTestKit.byDescription(decor(a), s(R.string.vw_key_ctrl));
        assertTrue(ctrl.isSelected());
        in.commitText("c", 1);
        assertEquals("^C", typed(s));
        assertFalse(ctrl.isSelected());
        in.commitText("c", 1);
        assertEquals("c", typed(s));
        // Kept with a second press, let go with a third.
        key(a, R.string.vw_key_ctrl);
        key(a, R.string.vw_key_ctrl);
        in.commitText("r", 1);
        in.commitText("R", 1);
        in.commitText("[", 1);
        assertEquals("^R^R<ESC>", typed(s));
        assertTrue(ctrl.isSelected());
        key(a, R.string.vw_key_ctrl);
        assertFalse(ctrl.isSelected());
        // Slowly pressed twice is on and off.
        key(a, R.string.vw_key_ctrl);
        BrowserTestKit.settle(600);
        key(a, R.string.vw_key_ctrl);
        assertFalse(ctrl.isSelected());
        // Alt, both, and with an arrow.
        key(a, R.string.vw_key_alt);
        in.commitText(".", 1);
        assertEquals("<ESC>.", typed(s));
        key(a, R.string.vw_key_ctrl);
        key(a, R.string.vw_key_alt);
        in.commitText("x", 1);
        assertEquals("<ESC>^X", typed(s));
        key(a, R.string.vw_key_ctrl);
        key(a, R.string.vw_key_left);
        assertEquals("<ESC>[1;5D", typed(s));
        // Ctrl with a keyboard that composes: the letter is a letter of a word.
        key(a, R.string.vw_key_ctrl);
        in.setComposingText("d", 1);
        assertEquals("^D", typed(s));
        in.finishComposingText();
    }

    @Test
    public void anArrowHeldDownRepeats() throws Exception {
        LinuxHeadless.Session s = tab(30, 40);
        LinuxTerminalActivity a = open();
        typed(s);
        View up = BrowserTestKit.byDescription(decor(a), s(R.string.vw_key_up));
        touch(up, MotionEvent.ACTION_DOWN, 4, 4);
        BrowserTestKit.settle(1000);
        touch(up, MotionEvent.ACTION_UP, 4, 4);
        String held = typed(s);
        int n = held.length() / "<ESC>[A".length();
        assertTrue("held for a second: " + n, n >= 8 && n <= 16);
        BrowserTestKit.settle(500);
        assertEquals("let go is over", "", typed(s));
        // A key that would do harm repeated does not.
        View esc = BrowserTestKit.byDescription(decor(a), s(R.string.vw_key_esc));
        touch(esc, MotionEvent.ACTION_DOWN, 4, 4);
        BrowserTestKit.settle(1000);
        touch(esc, MotionEvent.ACTION_UP, 4, 4);
        assertEquals("<ESC>", typed(s));
    }

    // ── a keyboard with keys ──

    @Test
    public void aRealKeyboardTypes() throws Exception {
        LinuxHeadless.Session s = tab(30, 40);
        TermView v = view(open());
        typed(s);
        press(v, KeyEvent.KEYCODE_L, 0);
        press(v, KeyEvent.KEYCODE_S, 0);
        press(v, KeyEvent.KEYCODE_SPACE, 0);
        press(v, KeyEvent.KEYCODE_A, KeyEvent.META_SHIFT_ON | KeyEvent.META_SHIFT_LEFT_ON);
        press(v, KeyEvent.KEYCODE_ENTER, 0);
        assertEquals("ls A<CR>", typed(s));
        press(v, KeyEvent.KEYCODE_C, KeyEvent.META_CTRL_ON | KeyEvent.META_CTRL_LEFT_ON);
        press(v, KeyEvent.KEYCODE_D, KeyEvent.META_CTRL_ON | KeyEvent.META_CTRL_LEFT_ON);
        press(v, KeyEvent.KEYCODE_SPACE, KeyEvent.META_CTRL_ON | KeyEvent.META_CTRL_LEFT_ON);
        assertEquals("^C^D^@", typed(s));
        press(v, KeyEvent.KEYCODE_B, KeyEvent.META_ALT_ON | KeyEvent.META_ALT_LEFT_ON);
        assertEquals("<ESC>b", typed(s));
        press(v, KeyEvent.KEYCODE_DEL, 0);
        press(v, KeyEvent.KEYCODE_FORWARD_DEL, 0);
        press(v, KeyEvent.KEYCODE_ESCAPE, 0);
        press(v, KeyEvent.KEYCODE_TAB, 0);
        press(v, KeyEvent.KEYCODE_TAB, KeyEvent.META_SHIFT_ON | KeyEvent.META_SHIFT_LEFT_ON);
        assertEquals("<DEL><ESC>[3~<ESC><TAB><ESC>[Z", typed(s));
        press(v, KeyEvent.KEYCODE_F1, 0);
        press(v, KeyEvent.KEYCODE_F5, 0);
        press(v, KeyEvent.KEYCODE_F12, 0);
        assertEquals("<ESC>OP<ESC>[15~<ESC>[24~", typed(s));
        press(v, KeyEvent.KEYCODE_DPAD_RIGHT, KeyEvent.META_CTRL_ON | KeyEvent.META_CTRL_LEFT_ON);
        assertEquals("<ESC>[1;5C", typed(s));
        // The volume keys and Back are the phone's.
        assertFalse(v.onKeyDown(KeyEvent.KEYCODE_VOLUME_UP,
                new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_VOLUME_UP)));
        assertFalse(v.onKeyDown(KeyEvent.KEYCODE_BACK,
                new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BACK)));
        assertEquals("", typed(s));
    }

    @Test
    public void copyAndPasteWithTheKeyboard() throws Exception {
        LinuxHeadless.Session s = tab(30, 40);
        TermView v = view(open());
        typed(s);
        ClipboardManager cm = app.getSystemService(ClipboardManager.class);
        cm.setPrimaryClip(ClipData.newPlainText("t", "npm start\nnpm test"));
        int ctrlShift = KeyEvent.META_CTRL_ON | KeyEvent.META_CTRL_LEFT_ON
                | KeyEvent.META_SHIFT_ON | KeyEvent.META_SHIFT_LEFT_ON;
        press(v, KeyEvent.KEYCODE_V, ctrlShift);
        assertEquals("npm start<CR>npm test", typed(s));
        press(v, KeyEvent.KEYCODE_INSERT, KeyEvent.META_SHIFT_ON | KeyEvent.META_SHIFT_LEFT_ON);
        assertEquals("npm start<CR>npm test", typed(s));
        prints(s, "$ echo one two\r\none two\r\n");
        v.selectAll();
        press(v, KeyEvent.KEYCODE_C, ctrlShift);
        assertEquals("Ctrl+Shift+C is no Ctrl+C", "", typed(s));
        assertEquals("$ echo one two\none two",
                cm.getPrimaryClip().getItemAt(0).getText().toString().trim());
    }

    // ── fingers ──

    private static String lines(int from, int to) {
        StringBuilder b = new StringBuilder();
        for (int i = from; i <= to; i++) b.append("line ").append(i).append("\r\n");
        return b.toString();
    }

    @Test
    public void aFingerScrollsThroughWhatWasPrinted() throws Exception {
        LinuxHeadless.Session s = tab(30, 40);
        TermView v = view(open());
        typed(s);
        prints(s, lines(1, 500));
        int rows = s.term.rows();
        assertEquals("line " + (500 - rows + 2), firstRowShown(v, s));
        // Down the screen goes back in time.
        float x = v.getWidth() / 2f;
        touch(v, MotionEvent.ACTION_DOWN, x, 300);
        for (int y = 340; y <= 1500; y += 40) {
            org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper())
                    .idleFor(java.time.Duration.ofMillis(16));
            touch(v, MotionEvent.ACTION_MOVE, x, y);
        }
        // Held still before it lifts: a drag and no fling.
        for (int i = 0; i < 10; i++) {
            org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper())
                    .idleFor(java.time.Duration.ofMillis(30));
            touch(v, MotionEvent.ACTION_MOVE, x, 1500);
        }
        touch(v, MotionEvent.ACTION_UP, x, 1500);
        BrowserTestKit.settle(300);
        String back = firstRowShown(v, s);
        int at = Integer.parseInt(back.substring(5));
        assertTrue("moved with the finger: " + back, at < 500 - rows - 10 && at > 500 - 2 * rows);
        // What is printed now does not move it.
        prints(s, lines(501, 520));
        BrowserTestKit.settle(100);
        assertEquals(back, firstRowShown(v, s));
        // Typing does.
        v.onCreateInputConnection(new EditorInfo()).commitText("x", 1);
        assertEquals("line " + (520 - rows + 2), firstRowShown(v, s));
        typed(s);

        // A program with the whole screen has no past: the finger is its arrow keys.
        prints(s, ESC + "[?1049h");
        touch(v, MotionEvent.ACTION_DOWN, x, 300);
        touch(v, MotionEvent.ACTION_MOVE, x, 500);
        BrowserTestKit.settle(100);
        touch(v, MotionEvent.ACTION_MOVE, x, 800);
        touch(v, MotionEvent.ACTION_UP, x, 800);
        String keys = typed(s);
        assertTrue(keys, keys.startsWith("<ESC>[A<ESC>[A") && !keys.contains("[B"));
    }

    @Test
    public void aFlingRunsOn() throws Exception {
        LinuxHeadless.Session s = tab(30, 40);
        LinuxTerminalActivity a = open();
        TermView v = view(a);
        prints(s, lines(1, 2000));
        float x = v.getWidth() / 2f;
        // Android keeps what measures a finger's speed for the next one that asks,
        // and Robolectric's stand-in for it is of no use to a second test.
        for (int i = 0; i < 4; i++) android.view.VelocityTracker.obtain();
        touch(v, MotionEvent.ACTION_DOWN, x, 300);
        for (int y = 380; y <= 1100; y += 80) {
            org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper())
                    .idleFor(java.time.Duration.ofMillis(10));
            touch(v, MotionEvent.ACTION_MOVE, x, y);
        }
        int before = Integer.parseInt(firstRowShown(v, s).substring(5));
        touch(v, MotionEvent.ACTION_UP, x, 1100);
        frames(a, 90);
        int after = Integer.parseInt(firstRowShown(v, s).substring(5));
        assertTrue("on by itself: " + before + " to " + after, after < before - 20);
        // To the top and no further, however hard it is thrown.
        for (int i = 0; i < 60; i++) v.dispatchGenericMotionEvent(wheel(v, 30));
        assertEquals("line 1", firstRowShown(v, s));
        for (int i = 0; i < 60; i++) v.dispatchGenericMotionEvent(wheel(v, -30));
        assertEquals("line " + (2000 - s.term.rows() + 2), firstRowShown(v, s));
    }

    /** So many pictures of the window, sixty a second: a fling moves with each, and nothing else here draws one. */
    private static void frames(LinuxTerminalActivity a, int n) {
        Bitmap b = Bitmap.createBitmap(decor(a).getWidth(), decor(a).getHeight(), Bitmap.Config.ARGB_8888);
        for (int i = 0; i < n; i++) {
            org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper())
                    .idleFor(java.time.Duration.ofMillis(16));
            decor(a).draw(new android.graphics.Canvas(b));
        }
    }

    private static MotionEvent wheel(TermView v, float turns) {
        MotionEvent.PointerProperties p = new MotionEvent.PointerProperties();
        p.toolType = MotionEvent.TOOL_TYPE_MOUSE;
        MotionEvent.PointerCoords c = new MotionEvent.PointerCoords();
        c.x = v.getWidth() / 2f;
        c.y = v.getHeight() / 2f;
        c.setAxisValue(MotionEvent.AXIS_VSCROLL, turns);
        long now = SystemClock.uptimeMillis();
        return MotionEvent.obtain(now, now, MotionEvent.ACTION_SCROLL, 1, new MotionEvent.PointerProperties[]{p},
                new MotionEvent.PointerCoords[]{c}, 0, 0, 1, 1, 0, 0, InputDevice.SOURCE_MOUSE, 0);
    }

    @Test
    public void aLongPressSelectsAWordAndTheHandlesGrowIt() throws Exception {
        LinuxHeadless.Session s = tab(30, 40);
        LinuxTerminalActivity a = open();
        TermView v = view(a);
        prints(s, "open http://192.168.2.25:3000/index.html now\r\nand the second line\r\n");
        assertTrue("the address fits in the first row: " + s.term.cols(), s.term.cols() >= 45);
        float[] at = cell(v, 0, 12);
        touch(v, MotionEvent.ACTION_DOWN, at[0], at[1]);
        BrowserTestKit.settle(900);
        touch(v, MotionEvent.ACTION_UP, at[0], at[1]);
        BrowserTestKit.settle(300);
        assertEquals("http://192.168.2.25:3000/index.html", ReflectionHelpers.callInstanceMethod(v, "selectedText"));
        assertEquals("http://192.168.2.25:3000/index.html", ReflectionHelpers.callInstanceMethod(v, "selectedLink"));
        shot(a, "terminal-selected");
        // The second handle, dragged to the end of "second" in the next row.
        long[] sel = ReflectionHelpers.callInstanceMethod(v, "selection");
        float[] h = ReflectionHelpers.callInstanceMethod(v, "handleSpot",
                ReflectionHelpers.ClassParameter.from(long[].class, sel),
                ReflectionHelpers.ClassParameter.from(int.class, 1),
                ReflectionHelpers.ClassParameter.from(long.class, 0L));
        touch(v, MotionEvent.ACTION_DOWN, h[0], h[1] + 24);
        float[] to = cell(v, 2, 13); // the finger is a row under what it points at
        touch(v, MotionEvent.ACTION_MOVE, (h[0] + to[0]) / 2, to[1]);
        touch(v, MotionEvent.ACTION_MOVE, to[0], to[1]);
        touch(v, MotionEvent.ACTION_UP, to[0], to[1]);
        BrowserTestKit.settle(200);
        assertEquals("http://192.168.2.25:3000/index.html now\nand the second",
                ReflectionHelpers.callInstanceMethod(v, "selectedText"));
        assertTrue(v.copy());
        ClipboardManager cm = app.getSystemService(ClipboardManager.class);
        assertEquals("http://192.168.2.25:3000/index.html now\nand the second",
                cm.getPrimaryClip().getItemAt(0).getText().toString());
        // A tap beside it lets go of it, and types nothing.
        typed(s);
        float[] off = cell(v, 10, 2);
        touch(v, MotionEvent.ACTION_DOWN, off[0], off[1]);
        touch(v, MotionEvent.ACTION_UP, off[0], off[1]);
        BrowserTestKit.settle(500);
        assertNull(ReflectionHelpers.callInstanceMethod(v, "selection"));
        assertEquals("", typed(s));
    }

    @Test
    public void aTapIsAClickInAProgramWithButtons() throws Exception {
        LinuxHeadless.Session s = tab(30, 40);
        TermView v = view(open());
        prints(s, ESC + "[?1049h" + ESC + "[?1000h" + ESC + "[?1006h");
        typed(s);
        float[] at = cell(v, 4, 7);
        touch(v, MotionEvent.ACTION_DOWN, at[0], at[1]);
        touch(v, MotionEvent.ACTION_UP, at[0], at[1]);
        BrowserTestKit.settle(500);
        assertEquals("<ESC>[<0;8;5M<ESC>[<0;8;5m", typed(s));
        // A mouse, its right button too, and Shift to select in spite of it.
        mouse(v, MotionEvent.ACTION_DOWN, at[0], at[1], MotionEvent.BUTTON_SECONDARY, 0);
        mouse(v, MotionEvent.ACTION_UP, at[0], at[1], 0, 0);
        assertEquals("<ESC>[<2;8;5M<ESC>[<2;8;5m", typed(s));
        prints(s, ESC + "[1;1Hselect me please");
        float[] from = cell(v, 0, 0);
        float[] to = cell(v, 0, 8);
        mouse(v, MotionEvent.ACTION_DOWN, from[0], from[1], MotionEvent.BUTTON_PRIMARY, KeyEvent.META_SHIFT_ON);
        mouse(v, MotionEvent.ACTION_MOVE, to[0], to[1], MotionEvent.BUTTON_PRIMARY, KeyEvent.META_SHIFT_ON);
        mouse(v, MotionEvent.ACTION_UP, to[0], to[1], 0, KeyEvent.META_SHIFT_ON);
        assertEquals("", typed(s));
        assertEquals("select me", ReflectionHelpers.callInstanceMethod(v, "selectedText"));
        // The wheel is the program's.
        v.dispatchGenericMotionEvent(wheel(v, 1));
        assertTrue(typed(s).startsWith("<ESC>[<64;"));
    }

    @Test
    public void aMouseSelectsAndDoubleClicksWords() throws Exception {
        LinuxHeadless.Session s = tab(30, 40);
        TermView v = view(open());
        prints(s, "$ cat /etc/alpine-release\r\n3.23.4\r\n");
        typed(s);
        float[] from = cell(v, 0, 2);
        float[] to = cell(v, 0, 4);
        mouse(v, MotionEvent.ACTION_DOWN, from[0], from[1], MotionEvent.BUTTON_PRIMARY, 0);
        mouse(v, MotionEvent.ACTION_MOVE, to[0], to[1], MotionEvent.BUTTON_PRIMARY, 0);
        mouse(v, MotionEvent.ACTION_UP, to[0], to[1], 0, 0);
        assertEquals("cat", ReflectionHelpers.callInstanceMethod(v, "selectedText"));
        BrowserTestKit.settle(1000);
        float[] word = cell(v, 0, 12);
        for (int i = 0; i < 2; i++) {
            mouse(v, MotionEvent.ACTION_DOWN, word[0], word[1], MotionEvent.BUTTON_PRIMARY, 0);
            mouse(v, MotionEvent.ACTION_UP, word[0], word[1], 0, 0);
        }
        assertEquals("/etc/alpine-release", ReflectionHelpers.callInstanceMethod(v, "selectedText"));
        // The middle button pastes.
        app.getSystemService(ClipboardManager.class).setPrimaryClip(ClipData.newPlainText("t", "uptime"));
        mouse(v, MotionEvent.ACTION_DOWN, word[0], word[1], MotionEvent.BUTTON_TERTIARY, 0);
        mouse(v, MotionEvent.ACTION_UP, word[0], word[1], 0, 0);
        assertEquals("uptime", typed(s));
    }

    // ── the size ──

    @Test
    public void theProgramHearsOfEverySize() throws Exception {
        LinuxHeadless.Session s = tab(10, 20);
        LinuxTerminalActivity a = open();
        TermView v = view(a);
        int[] room = v.room();
        assertArrayEquals("as large as the window", room, new int[]{s.term.rows(), s.term.cols()});
        assertEquals(room[0] + "x" + room[1], PtyShadow.resized.get(PtyShadow.resized.size() - 1));
        prints(s, lines(1, 100) + "$ ");
        // The keyboard comes up: a row of the screen for every one it covers.
        int before = v.getHeight();
        View root = ReflectionHelpers.getField(a, "root");
        android.view.WindowInsets up = new android.view.WindowInsets.Builder()
                .setInsets(android.view.WindowInsets.Type.ime(), android.graphics.Insets.of(0, 0, 0, 900))
                .setInsets(android.view.WindowInsets.Type.systemBars(), android.graphics.Insets.of(0, 72, 0, 144))
                .build();
        root.dispatchApplyWindowInsets(up);
        BrowserTestKit.settle(300);
        assertTrue(before + " to " + v.getHeight(), v.getHeight() < before - 700);
        assertEquals(v.room()[0], s.term.rows());
        assertEquals(room[1], s.term.cols());
        assertEquals("the prompt is still in the last row", "$",
                s.term.text(s.term.screenTop() + s.term.cursorY(), 0,
                        s.term.screenTop() + s.term.cursorY(), 5).trim());
        assertEquals(s.term.rows() - 1, s.term.cursorY());
        shot(a, "terminal-with-keyboard");
        // Larger text: fewer cells, and the choice is kept.
        int cols = s.term.cols();
        v.setTextSize(20);
        a.sized(v.textSize());
        BrowserTestKit.settle(100);
        assertTrue(s.term.cols() < cols * 0.75);
        assertEquals(20, app.getSharedPreferences("linux-terminal", Context.MODE_PRIVATE)
                .getFloat("text_size", 0), 0.01);
        v.setTextSize(500);
        assertEquals(TermView.SIZE_MAX, v.textSize(), 0.01);
    }

    // ── tabs ──

    /** On its side, a phone's keyboard leaves a hand's breadth: the tabs give way to the text, and come back. */
    @Test
    public void aLowWindowIsAllText() throws Exception {
        LinuxTerminalActivity a = open();
        TermView v = view(a);
        View bar = ReflectionHelpers.getField(a, "bar");
        int window = decor(a).getHeight();
        int dp = 3;
        keyboard(a, 330 * dp, true);
        assertEquals(View.VISIBLE, bar.getVisibility());
        int upright = v.getHeight();
        keyboard(a, window - 130 * dp, true); // what it leaves on a small phone on its side
        assertEquals("the tabs are in the way", View.GONE, bar.getVisibility());
        assertTrue("room for the text: " + v.getHeight() / dp + " dp", v.getHeight() > 0);
        int low = v.getHeight();
        keyboard(a, window - 130 * dp, true);
        assertEquals("and it stays so", low, v.getHeight());
        // As low a window without a keyboard, in split screen say, keeps its way to the menu.
        keyboard(a, window - 130 * dp, false);
        assertEquals(View.VISIBLE, bar.getVisibility());
        keyboard(a, 330 * dp, true);
        assertEquals(View.VISIBLE, bar.getVisibility());
        assertEquals(upright, v.getHeight());
    }

    /** Something at the foot of the window as high as this: the keyboard, or whatever else. */
    private void keyboard(LinuxTerminalActivity a, int height, boolean up) throws Exception {
        WindowInsets.Builder b = new WindowInsets.Builder()
                .setInsets(WindowInsets.Type.statusBars(), Insets.of(0, 72, 0, 0));
        if (up) b.setInsets(WindowInsets.Type.ime(), Insets.of(0, 0, 0, height));
        else b.setInsets(WindowInsets.Type.navigationBars(), Insets.of(0, 0, 0, height));
        decor(a).dispatchApplyWindowInsets(b.setVisible(WindowInsets.Type.ime(), up).build());
        BrowserTestKit.settle(300);
    }

    @Test
    public void tabsAreSwitchedClosedAndEnd() throws Exception {
        LinuxHeadless.Session one = tab(30, 40);
        LinuxHeadless.Session two = tab(30, 40);
        LinuxHeadless.Session three = tab(30, 40);
        prints(one, "first");
        prints(two, "second");
        prints(three, "third");
        LinuxTerminalActivity a = open();
        View r = decor(a);
        assertEquals("the newest is shown", three, ReflectionHelpers.getField(a, "current"));
        BrowserTestKit.byDescription(r, s(R.string.te_tab, 1)).performClick();
        BrowserTestKit.settle(100);
        assertEquals(one, ReflectionHelpers.getField(a, "current"));
        typed(one);
        view(a).onCreateInputConnection(new EditorInfo()).commitText("x", 1);
        assertEquals("x", typed(one));
        assertEquals("", typed(three));
        shot(a, "terminal-tabs");

        // The cross closes the one that is shown.
        BrowserTestKit.byDescription(r, s(R.string.te_close, 1)).performClick();
        BrowserTestKit.settle(300);
        assertEquals(2, headless.sessions().size());
        assertNotNull(ReflectionHelpers.getField(a, "current"));
        assertNull("its tab went", BrowserTestKit.byDescription(r, s(R.string.te_tab, 1)));
        // `exit` closes the tab it was typed in.
        LinuxHeadless.Session shown = ReflectionHelpers.getField(a, "current");
        shown.shellEnded(0);
        BrowserTestKit.settle(300);
        assertEquals(1, headless.sessions().size());
        assertFalse(a.isFinishing());
        // And the last one the window.
        headless.sessions().get(0).shellEnded(0);
        BrowserTestKit.settle(300);
        assertTrue("nothing is left to show", a.isFinishing());
    }

    @Test
    public void aTerminalThatWasEndedSaysSoAndEnterClosesIt() throws Exception {
        LinuxTerminalActivity a = open();
        for (int i = 0; i < 50 && headless.sessions().isEmpty(); i++) BrowserTestKit.settle(100);
        LinuxHeadless.Session s = headless.sessions().get(0);
        PtyShadow.end(PtyShadow.started.get(0).pid, 137);
        for (int i = 0; i < 50 && !s.over(); i++) BrowserTestKit.settle(100);
        BrowserTestKit.settle(300);
        assertFalse("what it printed can be read", a.isFinishing());
        assertTrue(s.term.screenText(), s.term.screenText().contains(s(R.string.te_ended, 137)));
        shot(a, "terminal-ended");
        InputConnection in = view(a).onCreateInputConnection(new EditorInfo());
        in.commitText("a", 1);
        BrowserTestKit.settle(100);
        assertFalse(a.isFinishing());
        in.commitText("\n", 1);
        BrowserTestKit.settle(300);
        assertTrue(headless.sessions().isEmpty());
        assertTrue(a.isFinishing());
    }

    // ── what it looks like ──

    @Test
    public void pictures() throws Exception {
        LinuxHeadless.Session s = tab(30, 40);
        LinuxTerminalActivity a = open();
        prints(s, ESC + "[2mAlpine Linux. To install a program: apk add …" + ESC + "[0m\r\n"
                + "localhost:~# ls -la --color\r\ntotal 12\r\n"
                + "drwx------ 1 root root 3488 Dec 22 14:02 " + ESC + "[1;34m." + ESC + "[0m\r\n"
                + "drwxr-xr-x 1 root root 3488 Dec 22 14:02 " + ESC + "[1;34m.." + ESC + "[0m\r\n"
                + "-rwxr-xr-x 1 root root  120 Dec 22 14:03 " + ESC + "[1;32mstart.sh" + ESC + "[0m\r\n"
                + "localhost:~# echo \"äöü ß ñ é — 日本語 한국어 😀 ✓\"\r\näöü ß ñ é — 日本語 한국어 😀 ✓\r\n"
                + "localhost:~# for i in 0 1 2 3 4 5 6 7; do printf '\\e[4%dm  ' $i; done\r\n");
        for (int i = 0; i < 8; i++) prints(s, ESC + "[4" + i + "m  ");
        for (int i = 0; i < 8; i++) prints(s, ESC + "[10" + i + "m  ");
        prints(s, ESC + "[0m\r\n");
        for (int i = 16; i < 60; i++) prints(s, ESC + "[48;5;" + i + "m ");
        prints(s, ESC + "[0m\r\n" + ESC + "[1mbold" + ESC + "[0m " + ESC + "[3mitalic" + ESC + "[0m " + ESC
                + "[4munderlined" + ESC + "[0m " + ESC + "[9mstruck" + ESC + "[0m " + ESC + "[7minverse"
                + ESC + "[0m " + ESC + "[2mdim" + ESC + "[0m\r\n");
        prints(s, "┌─────┬─────┐ ╔═════╦═════╗ ╭─────╮\r\n"
                + "│ a   │ b   │ ║ c   ║ d   ║ │ e   │\r\n"
                + "├─────┼─────┤ ╠═════╬═════╣ ╰─────╯\r\n"
                + "└─────┴─────┘ ╚═════╩═════╝ ┏━━┓╌╌┄┄\r\n"
                + "▁▂▃▄▅▆▇█ ▏▎▍▌▋▊▉█ ░▒▓█ ▖▗▘▝▚▞ ┗━━┛⣿⣀⡇\r\n");
        prints(s, "localhost:~# ");
        BrowserTestKit.settle(200);
        shot(a, "terminal");
        // Ctrl held, Alt kept.
        key(a, R.string.vw_key_ctrl);
        key(a, R.string.vw_key_alt);
        key(a, R.string.vw_key_alt);
        BrowserTestKit.settle(200);
        shot(a, "terminal-ctrl-alt");
    }

    @Test
    @Config(qualifiers = "w892dp-h412dp-land-xxhdpi")
    public void picturesOnItsSide() throws Exception {
        LinuxHeadless.Session s = tab(30, 40);
        LinuxTerminalActivity a = open();
        prints(s, lines(1, 30) + "localhost:~# ");
        BrowserTestKit.settle(200);
        List<Float> tops = new ArrayList<>();
        for (int k : new int[]{R.string.vw_key_esc, R.string.vw_key_pg_dn}) {
            int[] at = new int[2];
            BrowserTestKit.byDescription(decor(a), s(k)).getLocationInWindow(at);
            tops.add((float) at[1]);
        }
        assertEquals("one row of keys where there is no height to spare", tops.get(0), tops.get(1));
        shot(a, "terminal-wide");
    }

    @Test
    @Config(qualifiers = "w1280dp-h800dp-land-mdpi-qwerty")
    public void withARealKeyboardThereAreNoKeysOnTheScreen() throws Exception {
        LinuxHeadless.Session s = tab(30, 40);
        LinuxTerminalActivity a = open();
        prints(s, "localhost:~# ");
        assertNull(BrowserTestKit.byDescription(decor(a), s(R.string.vw_key_esc)));
        assertNull("nor a button for a keyboard on it",
                BrowserTestKit.byDescription(decor(a), s(R.string.vw_keyboard)));
        shot(a, "terminal-desktop");
        boolean any = false;
        for (View v : BrowserTestKit.all(decor(a))) any |= v instanceof TextView && v.isShown();
        assertTrue("the tab is there", any);
    }
}
