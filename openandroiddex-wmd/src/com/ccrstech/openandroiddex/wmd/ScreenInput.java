package com.ccrstech.openandroiddex.wmd;

import android.view.KeyEvent;
import android.view.MotionEvent;

import java.util.function.Supplier;

/**
 * The computer's mouse and keyboard on the phone's own screen
 * (doc/phone-screen.md): as {@link AppInput} puts them into an app's window, but
 * the mouse's first button is a finger there. What a phone is moved with from
 * its edges (home, back, the notifications) heeds a finger only, and so do the
 * apps that were never tried with a mouse.
 *
 * <p>The right button is Back and the middle one Home, as in scrcpy. A mouse
 * that only moves touches nothing, so nothing is said of it. With Ctrl held as
 * the finger goes down there are two of them, the second one opposite the first
 * through the middle of the screen: moved apart they zoom in, moved around the
 * middle they turn.
 */
final class ScreenInput extends AppInput {

    /** The mouse's finger, and the one opposite: numbers no finger of the computer's own has, which go to 255. */
    private static final int FINGER = 256;
    private static final int OPPOSITE = 257;

    /** The screen as the computer knows it: what its points are counted in. */
    private int width;
    private int height;
    /** The buttons held, as the computer last said. */
    private int held;
    /** The mouse's finger is on the screen, there, and maybe the one opposite too. */
    private boolean down;
    private boolean two;
    private int x;
    private int y;
    /** The press was taken back while the button was held: it touches nothing more until it is let go. */
    private boolean spent;
    /** The same of the fingers on a touch screen of the computer's, all of them. */
    private boolean fingersSpent;

    ScreenInput(Supplier<AppClipboard> clipboard) {
        super(android.view.Display.DEFAULT_DISPLAY, clipboard);
    }

    /**
     * The screen is {@code w}x{@code h} from now on. A finger that was on it is
     * taken off, as Android does with a real one when the phone turns: where it
     * was is somewhere else now.
     */
    synchronized void screen(int w, int h) {
        if ((w != width || h != height) && fingersDown()) {
            cancelFingers();
            if (down) spent = true;
            else fingersSpent = true;
            down = false;
        }
        width = w;
        height = h;
    }

    @Override
    synchronized void pointer(int px, int py, int want, int meta) {
        int nx = Math.max(0, Math.min(width - 1, px));
        int ny = Math.max(0, Math.min(height - 1, py));
        boolean finger = (want & MotionEvent.BUTTON_PRIMARY) != 0;
        if (!finger) spent = false;
        // The computer's own fingers (game controls) have the screen: the mouse waits for its next press.
        else if (!down && fingersDown()) spent = true;
        if (finger && !spent) {
            if (!down) two = (meta & KeyEvent.META_CTRL_ON) != 0;
            if (!down || nx != x || ny != y) touch(nx, ny);
        } else if (down) {
            if (nx != x || ny != y) touch(nx, ny);
            lift();
        }
        button(want, MotionEvent.BUTTON_SECONDARY, KeyEvent.KEYCODE_BACK);
        button(want, MotionEvent.BUTTON_TERTIARY, KeyEvent.KEYCODE_HOME);
        held = want;
    }

    /** The finger is at that point, put down if it was not. */
    private void touch(int nx, int ny) {
        x = nx;
        y = ny;
        java.util.TreeMap<Integer, int[]> at = new java.util.TreeMap<>();
        at.put(FINGER, new int[]{x, y});
        if (two) at.put(OPPOSITE, new int[]{width - 1 - x, height - 1 - y});
        fingersTo(at);
        down = fingersDown();
        // Android would not have it: this press is over, and the next one starts anew.
        if (!down) spent = true;
    }

    private void lift() {
        fingersTo(new java.util.TreeMap<>());
        down = false;
    }

    /** A mouse button that is one of the phone's keys. */
    private void button(int want, int bit, int code) {
        if (((want ^ held) & bit) != 0) key((want & bit) != 0, code, 0, 0);
    }

    /** The press of a drop in, taken back: here it is the finger's. The person's next press is a new one. */
    @Override
    synchronized void cancel() {
        if (!down) return;
        cancelFingers();
        down = false;
        spent = false;
    }

    /** The computer's own fingers: the mouse's goes first, or Android would take them for fingers of one hand. */
    @Override
    synchronized void touches(byte[] d) {
        if (d.length == 0 || d[0] == 0) fingersSpent = false;
        if (fingersSpent) return;
        if (down && !carrying) {
            lift();
            spent = true;
        }
        super.touches(d);
    }

    /** The computer is back on another connection: a mouse button held is held still, as in an app's window. */
    @Override
    synchronized void releaseFingers() {
        fingersSpent = false;
        if (!down) super.releaseFingers();
    }

    /** The finger of a drop in stays, and only that ({@link #carry}). */
    @Override
    synchronized void releaseAll() {
        held = 0;
        if (down && carrying) {
            releaseKeys();
            return;
        }
        if (down) {
            lift();
            spent = true;
        }
        super.releaseAll();
    }

    /** Nothing to do: nothing was ever hovered. */
    @Override
    synchronized void left() {
    }
}
