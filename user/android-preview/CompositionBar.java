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
final class CompositionBar {
    enum Mode {
        LATIN("ABC", 0), PINYIN("中", 2), KANA("あ", 4), HANGUL("한", 5);
        final String label;
        final int shortcut;
        Mode(String label, int shortcut) {
            this.label = label;
            this.shortcut = shortcut;
        }
    }

    private Mode mode = Mode.LATIN;
    private final Kana kana = new Kana();
    private final Hangul hangul = new Hangul();
    private int candidate;
    private static final int MODE_HEIGHT = 68;
    private static final int MODES = 10;
    private static final int LEFT = 30, CELL = 132, HEIGHT = 174, TOP = 24;
    private static final int OUTSIDE = -1, BACK = -2, NEXT = -3, EXIT = -4, INSIDE = -5;
    private static final int PAPER = 0xffe8eaf0, INK = 0xff17181b, BLUE = 0xff007aff;
    private final Pinyin input = new Pinyin();
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final int[] location = new int[2];
    private int top, pressed = OUTSIDE;
    private boolean capturing;

    boolean active() { return mode != Mode.LATIN; }
    boolean korean() { return mode == Mode.HANGUL; }
    boolean japanese() { return mode == Mode.KANA; }
    boolean japanesePending() { return kana.pending(); }
    boolean pending() { return input.pending() || kana.pending(); }
    boolean allowShift() { return !active() || korean(); }
    String modeLabel() { return mode.label; }
    String punctuation(char c) {
        if (mode == Mode.KANA && c == ',') return "、";
        if (mode == Mode.PINYIN && c == ',') return "，";
        if ((mode == Mode.KANA || mode == Mode.PINYIN) && c == '.') return "。";
        return Character.toString(c);
    }

    String characterLabel(char c) {
        return korean() && Character.isLetter(c) && c <= 'z' ? Hangul.label(c) : Character.toString(c);
    }
    private boolean switcher;
    private boolean withKeys;

    static boolean text(int type) {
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

    /** Never leave an app-owned composing span behind when changing editors. */
    void finish(InputConnection connection) {
        if (connection != null && (hangul.pending() || kana.pending()))
            connection.finishComposingText();
        hangul.clear();
        kana.clear();
        candidate = 0;
    }

    void close(InputConnection connection) {
        finish(connection);
        input.clear();
        mode = Mode.LATIN;
        pressed = OUTSIDE;
        switcher = false;
    }

    boolean cancel(InputConnection connection) {
        pressed = OUTSIDE;
        if (input.pending()) {
            input.clear();
            Log.i("bndroid-preview", "PREVIEW_PINYIN_CANCEL");
            return true;
        }
        if (kana.pending() || hangul.pending()) {
            if (connection != null) connection.commitText("", 1);
            finish(connection);
            return true;
        }
        return false;
    }

    void cycle(InputConnection connection) {
        Mode[] modes = Mode.values();
        switchTo(connection, modes[(mode.ordinal() + 1) % modes.length]);
    }

    private void switchTo(InputConnection connection, Mode next) {
        boolean chinese = mode == Mode.PINYIN;
        close(connection);
        mode = next;
        if (chinese || mode == Mode.PINYIN)
            Log.i("bndroid-preview", "PREVIEW_PINYIN_MODE enabled=" + (mode == Mode.PINYIN ? 1 : 0));
        Log.i("bndroid-preview", "PREVIEW_INPUT_MODE " + mode.name());
    }

    private void select(InputConnection connection, int slot) {
        if (kana.pending()) {
            String value = kana.choice(slot);
            if (value != null && connection.commitText(value, 1)) {
                kana.clear();
                candidate = 0;
                Log.i("bndroid-preview", "PREVIEW_KANA_COMMIT");
            }
            return;
        }
        Pinyin.Choice item = input.choice(slot);
        if (item != null && connection.commitText(item.text, 1)) {
            input.accept(item);
            Log.i("bndroid-preview", "PREVIEW_PINYIN_COMMIT");
        }
    }

    private void updateKana(InputConnection connection) {
        candidate = 0;
        if (!kana.pending()) connection.commitText("", 1);
        else if (!connection.setComposingText(kana.display(), 1)) kana.clear();
    }

    private void typeHangul(InputConnection connection, char key) {
        String before = hangul.spelling();
        String completed = hangul.type(key);
        connection.beginBatchEdit();
        try {
            if (!completed.isEmpty() && !connection.commitText(completed, 1)) {
                hangul.restore(before);
                return;
            }
            if (!connection.setComposingText(hangul.current(), 1)) hangul.clear();
        } finally {
            connection.endBatchEdit();
        }
    }

    boolean letter(InputConnection connection, char value) {
        switch (mode) {
            case PINYIN: input.type(Character.toLowerCase(value)); return true;
            case KANA:
                if (kana.type(value)) updateKana(connection);
                return true;
            case HANGUL: typeHangul(connection, value); return true;
            default: return false;
        }
    }

    void separator(InputConnection connection, char value) {
        if (pending()) select(connection, candidate);
        if (pending()) return;
        finish(connection);
        connection.commitText(punctuation(value), 1);
    }

    private void turn(InputConnection connection, int by) {
        if (kana.pending()) {
            candidate = (candidate + by + kana.count()) % kana.count();
            if (!connection.setComposingText(kana.choice(candidate), 1)) finish(connection);
        } else input.turn(by);
    }

    boolean key(InputConnection connection, int code, int modifiers, boolean repeat) {
        pressed = OUTSIDE;
        Mode direct = code == KeyEvent.KEYCODE_F2 ? Mode.PINYIN
                : code == KeyEvent.KEYCODE_F4 ? Mode.KANA
                : code == KeyEvent.KEYCODE_F5 ? Mode.HANGUL : null;
        if (direct != null || (code == KeyEvent.KEYCODE_SPACE && (modifiers & 3) == 2)) {
            if (!repeat) {
                if (direct == null) switchTo(connection, active() ? Mode.LATIN : Mode.PINYIN);
                else switchTo(connection, mode == direct ? Mode.LATIN : direct);
            }
            return true;
        }
        if (!active()) return false;
        if ((modifiers & 2) != 0 || (mode == Mode.PINYIN && modifiers != 0)) {
            finish(connection);
            cancel(connection);
            return false;
        }
        if (code >= KeyEvent.KEYCODE_A && code <= KeyEvent.KEYCODE_Z) {
            char value = (char)('a' + code - KeyEvent.KEYCODE_A);
            return letter(connection, (modifiers & 1) == 0 ? value : Character.toUpperCase(value));
        }
        if (code == KeyEvent.KEYCODE_F3) return false;
        if (korean()) {
            if (code == KeyEvent.KEYCODE_DEL && hangul.pending()) {
                hangul.erase();
                if (!hangul.pending()) connection.commitText("", 1);
                else if (!connection.setComposingText(hangul.current(), 1)) finish(connection);
                return true;
            }
            finish(connection);
            return false;
        }
        if (code == KeyEvent.KEYCODE_PERIOD || code == KeyEvent.KEYCODE_COMMA) {
            separator(connection, code == KeyEvent.KEYCODE_PERIOD ? '.' : ',');
            return true;
        }
        if (mode == Mode.KANA && (code == KeyEvent.KEYCODE_MINUS
                || (code == KeyEvent.KEYCODE_APOSTROPHE && kana.pending()))) {
            if (kana.type(code == KeyEvent.KEYCODE_MINUS ? '-' : '\'')) updateKana(connection);
            return true;
        }
        if (!pending()) return false;
        if (code >= KeyEvent.KEYCODE_1 && code <= KeyEvent.KEYCODE_5) {
            if (!repeat) select(connection, code - KeyEvent.KEYCODE_1);
            return true;
        }
        switch (code) {
            case KeyEvent.KEYCODE_APOSTROPHE: input.type('\''); break;
            case KeyEvent.KEYCODE_DEL:
                if (kana.pending()) { kana.erase(); updateKana(connection); }
                else input.erase();
                break;
            case KeyEvent.KEYCODE_DPAD_LEFT:
            case KeyEvent.KEYCODE_MINUS: turn(connection, -1); break;
            case KeyEvent.KEYCODE_DPAD_RIGHT:
            case KeyEvent.KEYCODE_EQUALS: turn(connection, 1); break;
            case KeyEvent.KEYCODE_ENTER:
                if (kana.pending()) select(connection, candidate);
                else if (connection.commitText(input.spelling(), 1)) input.clear();
                break;
            case KeyEvent.KEYCODE_SPACE:
                if (kana.pending()) turn(connection, 1);
                else if (!repeat) select(connection, 0);
                break;
            default:
                finish(connection);
                cancel(connection);
                return false;
        }
        return true;
    }

    private int target(int x, int y) {
        int dy = y - top;
        if (switcher && dy >= 0 && dy < MODE_HEIGHT && x >= 0 && x < 720) return MODES + x / 180;
        if (!active() || (withKeys && !pending())) return OUTSIDE;
        if (!pending())
            return x >= 580 && x < 700 && dy >= 0 && dy < 68 ? EXIT : OUTSIDE;
        if (dy < 0 || dy >= HEIGHT || x < 18 || x >= 702) return OUTSIDE;
        if (dy >= 73 && x >= LEFT && x < LEFT + Pinyin.PAGE * CELL)
            return (x - LEFT) / (kana.pending() ? 660 / kana.count() : CELL);
        if (dy < 73 && x >= 532) return x < 612 ? BACK : NEXT;
        return INSIDE;
    }

    boolean touch(InputConnection connection, int action, int x, int y) {
        int hit = target(x, y);
        if (action == MotionEvent.ACTION_DOWN) {
            pressed = hit;
            capturing = hit != OUTSIDE;
            if (!capturing) {
                finish(connection);
                cancel(connection);
            }
        }
        if (!capturing) return false;
        if (hit != pressed) pressed = OUTSIDE;
        if (action == MotionEvent.ACTION_UP) {
            capturing = false;
            if (connection != null && (active() || switcher)) {
                if (pressed >= MODES) switchTo(connection, Mode.values()[pressed - MODES]);
                else if (pressed == BACK || pressed == NEXT) turn(connection, pressed == BACK ? -1 : 1);
                else if (pressed == EXIT) switchTo(connection, Mode.LATIN);
                else if (pressed >= 0) select(connection, pressed);
            }
            pressed = OUTSIDE;
        }
        return true;
    }

    int caret(View owner, int windowTop) {
        owner.getLocationInWindow(location);
        int y = location[1] + windowTop + owner.getHeight() / 2;
        if (owner instanceof TextView) {
            TextView view = (TextView)owner;
            Layout layout = view.getLayout();
            int cursor = view.getSelectionEnd();
            if (layout != null && cursor >= 0 && cursor <= layout.getText().length())
                y = location[1] + windowTop + view.getTotalPaddingTop()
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

    void aspect(float ratio) { paint.setTextScaleX(ratio); }

    int stripHeight() { return pending() ? HEIGHT : MODE_HEIGHT; }

    void draw(Canvas canvas, int caret, TouchKeyboard keys, boolean canCompose) {
        withKeys = keys.visible();
        switcher = withKeys && canCompose && !pending();
        if (!switcher && !active()) return;
        int height = stripHeight();
        int bottom = canvas.getHeight() - TOP - height;
        top = withKeys ? (keys.edge() == 0 ? TouchKeys.HEIGHT + 8 : keys.edge() - height - 8)
                : caret > bottom - 16 ? TOP : bottom;
        if (switcher) {
            box(canvas, 0, 0, 720, height+8, 0, PAPER);
            box(canvas, 0, height+4, 720, height+8, 0, TouchKeyboard.PAPER);
            paint.setTextAlign(Paint.Align.CENTER);
            for (Mode item : Mode.values()) {
                int left = 180 * item.ordinal();
                boolean bright = mode == item || pressed == MODES + item.ordinal();
                if (bright) box(canvas, left + 8, 7, left + 172, height - 7, 29, BLUE);
                String name = item == Mode.KANA ? "日本語" : item == Mode.HANGUL ? "한국어"
                        : item == Mode.PINYIN ? "拼音" : "ABC";
                label(canvas, name, left + 90, 44, 28, bright ? 0xffffffff : INK, 152);
            }
            paint.setTextAlign(Paint.Align.LEFT);
            return;
        }
        if (!pending()) {
            box(canvas, 580, 0, 700, height, 34, PAPER);
            label(canvas, mode.label + "  F" + mode.shortcut, 603, 44, 28, BLUE, 86);
            return;
        }
        box(canvas, 18, 0, 702, HEIGHT, 26, PAPER);
        label(canvas, kana.pending() ? "あ" : "拼", 51, 51, 31, BLUE, 40);
        label(canvas, kana.pending() ? kana.spelling() : input.spelling(), 108, 50, 33, INK, 329);
        boolean japanese = kana.pending();
        int pages = japanese ? kana.count() : input.pages(), page = japanese ? candidate : input.page();
        if (pages > 0) {
            label(canvas, (page + 1) + " / " + pages, 462, 49, 24, BLUE, 75);
            label(canvas, "‹", 562, 51, 46, page > 0 ? INK : 0xffa3a7b3, 41);
            label(canvas, "›", 638, 51, 46, page + 1 < pages ? INK : 0xffa3a7b3, 41);
        } else {
            label(canvas, keys.morePinyin(), 51, 130, 28, INK, 594);
        }
        for (int i = 0; i < Pinyin.PAGE; ++i) {
            Pinyin.Choice item = input.choice(i);
            String value = japanese ? kana.choice(i) : item != null ? item.text : null;
            if (value == null) break;
            int span = japanese ? 660 / kana.count() : CELL;
            int left = LEFT + i * span;
            boolean bright = pressed >= 0 ? pressed == i : i == candidate;
            box(canvas, left + 4, 74, left + span - 4, 158, 23, bright ? BLUE : 0xfffcfcff);
            label(canvas, Integer.toString(i + 1), left + 15, 124, 24, bright ? 0xffffffff : BLUE, 17);
            label(canvas, value, left + 41, 129, 38, bright ? 0xffffffff : INK, span - 54);
        }
    }
}
