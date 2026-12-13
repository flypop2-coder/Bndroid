package org.bndroid.preview;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.text.InputType;
import android.text.Layout;
import android.text.method.PasswordTransformationMethod;
import android.util.Log;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.inputmethod.InputConnection;
import android.widget.TextView;

/** Local composition for one focused editor on the 720px software display. */
final class PinyinBar {
    private static final int LEFT = 30, CELL = 132, HEIGHT = 174, TOP = 24;
    private static final int OUTSIDE = -1, BACK = -2, NEXT = -3, EXIT = -4, INSIDE = -5;
    private static final int PAPER = 0xff123e39, INK = 0xfff5faf5, MINT = 0xffa3f0ce;
    private final Pinyin input = new Pinyin();
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final int[] location = new int[2];
    private int top, pressed = OUTSIDE;
    private boolean enabled, capturing;

    boolean active() { return enabled; }
    boolean pending() { return input.pending(); }
    private boolean withKeys;

    private static boolean text(int type) {
        if ((type & InputType.TYPE_MASK_CLASS) != InputType.TYPE_CLASS_TEXT) return false;
        switch (type & InputType.TYPE_MASK_VARIATION) {
            case InputType.TYPE_TEXT_VARIATION_PASSWORD:
            case InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD:
            case InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD:
            case InputType.TYPE_TEXT_VARIATION_URI:
            case InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS:
            case InputType.TYPE_TEXT_VARIATION_WEB_EMAIL_ADDRESS:
                return false;
            default: return true;
        }
    }

    static boolean accepts(View view, int type) {
        if (!text(type)) return false;
        if (!(view instanceof TextView)) return true;
        TextView field = (TextView)view;
        return text(field.getInputType()) && !(field.getTransformationMethod() instanceof PasswordTransformationMethod);
    }

    void close() {
        enabled = false;
        pressed = OUTSIDE;
        input.clear();
    }

    boolean cancel() {
        if (!input.pending()) return false;
        input.clear();
        pressed = OUTSIDE;
        Log.i("bndroid-preview", "PREVIEW_PINYIN_CANCEL");
        return true;
    }

    private void toggle() {
        if (enabled) close();
        else enabled = true;
        Log.i("bndroid-preview", "PREVIEW_PINYIN_MODE enabled=" + (enabled ? 1 : 0));
    }

    private void select(InputConnection connection, int slot) {
        Pinyin.Choice item = input.choice(slot);
        if (item != null && connection.commitText(item.text, 1)) {
            input.accept(item);
            Log.i("bndroid-preview", "PREVIEW_PINYIN_COMMIT");
        }
    }

    boolean key(InputConnection connection, int code, int modifiers, boolean repeat) {
        pressed = OUTSIDE;
        if (code == KeyEvent.KEYCODE_F2 ||
                (code == KeyEvent.KEYCODE_SPACE && (modifiers & 3) == 2)) {
            if (!repeat) toggle();
            return true;
        }
        if (!enabled) return false;
        if (modifiers != 0) {
            cancel();
            return false;
        }
        if (code >= KeyEvent.KEYCODE_A && code <= KeyEvent.KEYCODE_Z) {
            input.type((char)('a' + code - KeyEvent.KEYCODE_A));
            return true;
        }
        if (!input.pending()) return false;
        if (code >= KeyEvent.KEYCODE_1 && code <= KeyEvent.KEYCODE_5) {
            if (!repeat) select(connection, code - KeyEvent.KEYCODE_1);
            return true;
        }
        switch (code) {
            case KeyEvent.KEYCODE_APOSTROPHE: input.type('\''); break;
            case KeyEvent.KEYCODE_DEL: input.erase(); break;
            case KeyEvent.KEYCODE_DPAD_LEFT:
            case KeyEvent.KEYCODE_MINUS: input.turn(-1); break;
            case KeyEvent.KEYCODE_DPAD_RIGHT:
            case KeyEvent.KEYCODE_EQUALS: input.turn(1); break;
            case KeyEvent.KEYCODE_ENTER:
                if (connection.commitText(input.spelling(), 1)) input.clear();
                break;
            case KeyEvent.KEYCODE_SPACE:
                if (!repeat) select(connection, 0);
                break;
            default:
                cancel();
                return false;
        }
        return true;
    }

    private int target(int x, int y) {
        if (!enabled) return OUTSIDE;
        if (withKeys && !input.pending()) return OUTSIDE;
        int dy = y - top;
        if (!input.pending())
            return x >= 580 && x < 700 && dy >= 0 && dy < 68 ? EXIT : OUTSIDE;
        if (dy < 0 || dy >= HEIGHT || x < 18 || x >= 702) return OUTSIDE;
        if (dy >= 73 && x >= LEFT && x < LEFT + Pinyin.PAGE * CELL)
            return (x - LEFT) / CELL;
        if (dy < 73 && x >= 532) return x < 612 ? BACK : NEXT;
        return INSIDE;
    }

    boolean touch(InputConnection connection, int action, int x, int y) {
        int hit = target(x, y);
        if (action == MotionEvent.ACTION_DOWN) {
            pressed = hit;
            capturing = hit != OUTSIDE;
            if (!capturing) cancel();
        }
        if (!capturing) return false;
        if (hit != pressed) pressed = OUTSIDE;
        if (action == MotionEvent.ACTION_UP) {
            capturing = false;
            if (connection != null && enabled) {
                if (pressed == BACK || pressed == NEXT) input.turn(pressed == BACK ? -1 : 1);
                else if (pressed == EXIT) toggle();
                else if (pressed >= 0) select(connection, pressed);
            }
            pressed = OUTSIDE;
        }
        return true;
    }

    int caret(View owner, SoftwareWindow window) {
        owner.getLocationInWindow(location);
        int y = location[1] + window.bounds.top + owner.getHeight() / 2;
        if (owner instanceof TextView) {
            TextView view = (TextView)owner;
            Layout layout = view.getLayout();
            int cursor = view.getSelectionEnd();
            if (layout != null && cursor >= 0 && cursor <= layout.getText().length())
                y = location[1] + window.bounds.top + view.getTotalPaddingTop()
                        + layout.getLineBottom(layout.getLineForOffset(cursor)) - view.getScrollY();
        }
        return y;
    }

    private void box(Canvas canvas, int left, int y, int right, int bottom, int radius, int color) {
        paint.setColor(color);
        canvas.drawRoundRect(left, top + y, right, top + bottom, radius, radius, paint);
    }

    private void label(Canvas canvas, String text, int x, int baseline, int size, int color, int width) {
        paint.setColor(color);
        paint.setTextSize(size);
        float extent = paint.measureText(text);
        if (extent > width) paint.setTextSize(size * width / extent);
        canvas.drawText(text, x, top + baseline, paint);
    }

    void draw(Canvas canvas, int caret, TouchKeyboard keys) {
        withKeys = keys.visible();
        if (!enabled || (withKeys && !input.pending())) return;
        int height = input.pending() ? HEIGHT : 68;
        int bottom = canvas.getHeight() - TOP - height;
        top = withKeys ? (keys.edge() == 0 ? TouchKeys.HEIGHT + 8 : keys.edge() - HEIGHT - 8)
                : caret > bottom - 16 ? TOP : bottom;
        if (!input.pending()) {
            box(canvas, 580, 0, 700, height, 34, PAPER);
            label(canvas, "中  F2", 603, 44, 28, MINT, 86);
            return;
        }
        box(canvas, 18, 0, 702, HEIGHT, 26, PAPER);
        label(canvas, "拼", 51, 51, 31, MINT, 40);
        label(canvas, input.spelling(), 108, 50, 33, INK, 329);
        int pages = input.pages(), page = input.page();
        if (pages > 0) {
            label(canvas, (page + 1) + " / " + pages, 462, 49, 24, MINT, 75);
            label(canvas, "‹", 562, 51, 46, page > 0 ? INK : 0xff68837f, 41);
            label(canvas, "›", 638, 51, 46, page + 1 < pages ? INK : 0xff68837f, 41);
        } else {
            label(canvas, "继续输入拼音，按回车保留字母", 51, 130, 28, INK, 594);
        }
        for (int i = 0; i < Pinyin.PAGE; ++i) {
            Pinyin.Choice item = input.choice(i);
            if (item == null) break;
            int left = LEFT + i * CELL;
            boolean bright = pressed >= 0 ? pressed == i : i == 0;
            box(canvas, left + 4, 74, left + CELL - 4, 158, 16, bright ? MINT : 0xff22554e);
            label(canvas, Integer.toString(i + 1), left + 15, 124, 24, bright ? PAPER : MINT, 17);
            label(canvas, item.text, left + 41, 129, 38, bright ? PAPER : INK, 78);
        }
    }
}
