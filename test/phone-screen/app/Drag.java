package com.ccrstech.openandroiddex.dragtest;

import android.app.Activity;
import android.content.ClipData;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.os.Build;
import android.os.Bundle;
import android.os.SystemClock;
import android.util.Log;
import android.view.DragEvent;
import android.view.Gravity;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.widget.FrameLayout;

/**
 * A blue square in the middle of the screen: held, it is dragged, with the
 * file it stands for. What becomes of the drag, every press that is none, and
 * where a finger came down and was lifted, is said in the log ("oadxdrag"), as
 * errors: some phones keep nothing less. So are a game controller's buttons and
 * its d-pad. Asked to "move", it is a page of text instead that never stands
 * still, new in every picture the phone can show.
 */
public class Drag extends Activity {

    private static final String TAG = "oadxdrag";

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        if (getIntent().getBooleanExtra("move", false)) {
            setContentView(new Moving(this));
            return;
        }
        if (Build.VERSION.SDK_INT >= 31 && getIntent().getBooleanExtra("hide", false)) getWindow().setHideOverlayWindows(true);
        FrameLayout all = new FrameLayout(this);
        all.setBackgroundColor(Color.WHITE);
        View picture = new View(this);
        picture.setBackgroundColor(Color.rgb(30, 140, 230));
        int size = Math.min(getResources().getDisplayMetrics().widthPixels, getResources().getDisplayMetrics().heightPixels) / 3;
        all.addView(picture, new FrameLayout.LayoutParams(size, size, Gravity.CENTER));
        picture.setOnClickListener(v -> Log.e(TAG, "clicked"));
        picture.setOnLongClickListener(v -> {
            ClipData clip = ClipData.newUri(getContentResolver(), "picture", Files.PICTURE);
            boolean started = v.startDragAndDrop(clip, new View.DragShadowBuilder(v), null,
                    View.DRAG_FLAG_GLOBAL | View.DRAG_FLAG_GLOBAL_URI_READ);
            Log.e(TAG, "started " + started);
            return started;
        });
        all.setOnDragListener((v, e) -> {
            if (e.getAction() == DragEvent.ACTION_DRAG_ENDED) Log.e(TAG, "ended " + e.getResult());
            // Its own drag is not for itself: let go of here, nothing takes it.
            return e.getAction() == DragEvent.ACTION_DRAG_STARTED;
        });
        setContentView(all);
        Log.e(TAG, "here");
    }

    private static final class Moving extends View {
        private final Paint ink = new Paint(Paint.ANTI_ALIAS_FLAG);

        Moving(Activity a) {
            super(a);
            ink.setTextSize(28);
        }

        @Override
        protected void onDraw(Canvas c) {
            c.drawColor(Color.WHITE);
            int down = (int) (SystemClock.uptimeMillis() * 9 / 10 % 40_000);
            for (int line = down / 40; line * 40 - down < getHeight() + 40; line++) {
                ink.setColor(line % 5 == 0 ? Color.rgb(200, 40, 20) : Color.rgb(20, 30, 60));
                c.drawText("Line " + line + ", which is new in every picture, as a page is that is scrolled", 12, line * 40 - down, ink);
            }
            postInvalidateOnAnimation();
        }
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent e) {
        if (!e.isFromSource(InputDevice.SOURCE_GAMEPAD)) return super.dispatchKeyEvent(e);
        if (e.getRepeatCount() == 0) {
            Log.e(TAG, "pad " + KeyEvent.keyCodeToString(e.getKeyCode()) + (e.getAction() == KeyEvent.ACTION_DOWN ? " down" : " up"));
        }
        return true;
    }

    @Override
    public boolean dispatchGenericMotionEvent(MotionEvent e) {
        if (!e.isFromSource(InputDevice.SOURCE_JOYSTICK)) return super.dispatchGenericMotionEvent(e);
        Log.e(TAG, "pad d-pad " + Math.round(e.getAxisValue(MotionEvent.AXIS_HAT_X)) + "," + Math.round(e.getAxisValue(MotionEvent.AXIS_HAT_Y))
                + " stick " + Math.round(e.getAxisValue(MotionEvent.AXIS_X)) + "," + Math.round(e.getAxisValue(MotionEvent.AXIS_Y)));
        return true;
    }

    @Override
    public boolean dispatchTouchEvent(MotionEvent e) {
        int a = e.getActionMasked();
        if (a == MotionEvent.ACTION_DOWN || a == MotionEvent.ACTION_UP) {
            Log.e(TAG, (a == MotionEvent.ACTION_DOWN ? "down " : "up ") + Math.round(e.getRawX()) + "," + Math.round(e.getRawY()));
        }
        return super.dispatchTouchEvent(e);
    }
}
