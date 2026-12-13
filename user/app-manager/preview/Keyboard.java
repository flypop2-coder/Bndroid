package org.bndroid.preview;

import android.app.Activity;
import android.graphics.Canvas;
import android.os.SystemClock;
import android.text.InputType;
import android.util.Log;
import android.view.InputDevice;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;

/** Physical keyboard on the software display. No host clipboard or key logging. */
final class Keyboard {
    private final PinyinBar pinyin = new PinyinBar();
    private View owner;
    private InputConnection connection;
    private EditorInfo editor;
    private boolean reported;

    void close() {
        pinyin.close();
        if (connection != null) connection.closeConnection();
        owner = null;
        connection = null;
        editor = null;
    }

    private KeyCharacterMap map;

    void attach(int width, int height) {
        InputDevice touch = InputDevice.getDevice(0);
        InputDevice keys = InputDevice.getDevice(KeyCharacterMap.VIRTUAL_KEYBOARD);
        if (touch == null || keys == null || !keys.supportsSource(InputDevice.SOURCE_KEYBOARD)
                || keys.getKeyboardType() != InputDevice.KEYBOARD_TYPE_ALPHABETIC
                || !touch.supportsSource(InputDevice.SOURCE_TOUCHSCREEN)
                || touch.getMotionRange(MotionEvent.AXIS_X).getMax() != width - 1
                || touch.getMotionRange(MotionEvent.AXIS_Y).getMax() != height - 1)
            throw new IllegalStateException("Missing display devices");
        map = KeyCharacterMap.load(KeyCharacterMap.VIRTUAL_KEYBOARD);
        boolean[] supported = keys.hasKeys(KeyEvent.KEYCODE_A, KeyEvent.KEYCODE_ENTER,
                KeyEvent.KEYCODE_VOLUME_UP);
        if (map.getKeyboardType() != KeyCharacterMap.FULL
                || map.get(KeyEvent.KEYCODE_A, 0) != 'a'
                || map.get(KeyEvent.KEYCODE_A, KeyEvent.META_SHIFT_ON) != 'A'
                || map.get(KeyEvent.KEYCODE_1, KeyEvent.META_SHIFT_ON) != '!'
                || !supported[0] || !supported[1] || supported[2])
            throw new IllegalStateException("Unexpected keyboard mapping");
        Log.i("bndroid-preview", "PREVIEW_INPUT_READY keyboard=-1 touch=0 display=0");
    }

    private static int keyCode(int scan) {
        if (scan >= 16 && scan <= 25) return KeyEvent.KEYCODE_A + "qwertyuiop".charAt(scan - 16) - 'a';
        if (scan >= 30 && scan <= 38) return KeyEvent.KEYCODE_A + "asdfghjkl".charAt(scan - 30) - 'a';
        if (scan >= 44 && scan <= 50) return KeyEvent.KEYCODE_A + "zxcvbnm".charAt(scan - 44) - 'a';
        if (scan >= 2 && scan <= 11) return KeyEvent.KEYCODE_0 + (scan - 1) % 10;
        switch (scan) {
            case 12: return KeyEvent.KEYCODE_MINUS;
            case 13: return KeyEvent.KEYCODE_EQUALS;
            case 14: return KeyEvent.KEYCODE_DEL;
            case 15: return KeyEvent.KEYCODE_TAB;
            case 26: return KeyEvent.KEYCODE_LEFT_BRACKET;
            case 27: return KeyEvent.KEYCODE_RIGHT_BRACKET;
            case 28: case 96: return KeyEvent.KEYCODE_ENTER;
            case 39: return KeyEvent.KEYCODE_SEMICOLON;
            case 40: return KeyEvent.KEYCODE_APOSTROPHE;
            case 41: return KeyEvent.KEYCODE_GRAVE;
            case 43: return KeyEvent.KEYCODE_BACKSLASH;
            case 51: return KeyEvent.KEYCODE_COMMA;
            case 52: return KeyEvent.KEYCODE_PERIOD;
            case 53: return KeyEvent.KEYCODE_SLASH;
            case 57: return KeyEvent.KEYCODE_SPACE;
            case 60: return KeyEvent.KEYCODE_F2;
            case 102: return KeyEvent.KEYCODE_MOVE_HOME;
            case 103: return KeyEvent.KEYCODE_DPAD_UP;
            case 105: return KeyEvent.KEYCODE_DPAD_LEFT;
            case 106: return KeyEvent.KEYCODE_DPAD_RIGHT;
            case 107: return KeyEvent.KEYCODE_MOVE_END;
            case 108: return KeyEvent.KEYCODE_DPAD_DOWN;
            case 111: return KeyEvent.KEYCODE_FORWARD_DEL;
            default: return KeyEvent.KEYCODE_UNKNOWN;
        }
    }

    private static int focusDirection(int code, boolean shift, boolean ctrl) {
        if (ctrl) return 0;
        if (code == KeyEvent.KEYCODE_TAB) return shift ? View.FOCUS_BACKWARD : View.FOCUS_FORWARD;
        if (shift) return 0;
        switch (code) {
            case KeyEvent.KEYCODE_DPAD_UP: return View.FOCUS_UP;
            case KeyEvent.KEYCODE_DPAD_DOWN: return View.FOCUS_DOWN;
            case KeyEvent.KEYCODE_DPAD_LEFT: return View.FOCUS_LEFT;
            case KeyEvent.KEYCODE_DPAD_RIGHT: return View.FOCUS_RIGHT;
            default: return 0;
        }
    }

    private static boolean usable(View focus) {
        return focus != null && focus.isAttachedToWindow() && focus.hasWindowFocus()
                && focus.isEnabled() && focus.isShown() && focus.hasFocus();
    }

    boolean refresh(Activity activity, SoftwareWindow window) {
        if (owner == null) return false;
        boolean active = pinyin.active();
        if (window == null || owner != window.focused(activity) || !usable(owner)) close();
        else if (active && !PinyinBar.accepts(owner, editor.inputType)) pinyin.close();
        return active && !pinyin.active();
    }

    boolean back() { return pinyin.cancel(); }

    boolean touch(int action, int x, int y) {
        return pinyin.touch(connection, action, x, y);
    }

    void draw(Canvas canvas, Activity activity, SoftwareWindow window) {
        refresh(activity, window);
        pinyin.draw(canvas, owner, window);
    }

    void send(Activity activity, SoftwareWindow window, int scan, int modifiers, boolean repeat)
            throws ReflectiveOperationException {
        boolean shift = (modifiers & 1) != 0, ctrl = (modifiers & 2) != 0;
        boolean caps = (modifiers & 4) != 0;
        int code = keyCode(scan);
        if (code == KeyEvent.KEYCODE_UNKNOWN || window == null) return;
        if (pinyin.active() && pinyin.key(connection, code, modifiers, repeat)) return;
        int direction = focusDirection(code, shift, ctrl);
        // The first navigation key out of touch mode can itself restore
        // default focus. Do not skip over that first focusable control.
        if (direction != 0 && window.touchMode(false)) {
            close();
            return;
        }
        View focus = window.focused(activity);
        if (owner != focus) close();
        if (!usable(focus)) {
            close();
            return;
        }
        if (connection == null && focus.onCheckIsTextEditor()) {
            editor = new EditorInfo();
            editor.packageName = activity.getPackageName();
            editor.fieldId = focus.getId();
            connection = focus.onCreateInputConnection(editor);
            owner = focus;
            if (connection != null && !reported) {
                Log.i("bndroid-preview", "PREVIEW_EDITOR_CONNECTED display=0");
                reported = true;
            }
        }
        int meta = (shift ? KeyEvent.META_SHIFT_ON : 0) | (ctrl ? KeyEvent.META_CTRL_ON : 0)
                | (caps ? KeyEvent.META_CAPS_LOCK_ON : 0);
        int value = map.get(code, meta);
        if (connection != null) {
            if (!pinyin.active() && PinyinBar.accepts(focus, editor.inputType)
                    && pinyin.key(connection, code, modifiers, repeat)) return;
            if (ctrl && !shift && code == KeyEvent.KEYCODE_A) {
                connection.performContextMenuAction(android.R.id.selectAll);
                return;
            }
            if (!ctrl && !shift && (scan == 14 || scan == 111)) {
                // Android deletes a selection before deleting adjacent text.
                CharSequence selected = connection.getSelectedText(0);
                if (selected != null && selected.length() != 0) connection.commitText("", 1);
                else connection.deleteSurroundingTextInCodePoints(scan == 14 ? 1 : 0, scan == 111 ? 1 : 0);
                return;
            }
            if (!ctrl && value >= 32 && Character.isValidCodePoint(value)) {
                connection.commitText(new String(Character.toChars(value)), 1);
                return;
            }
            if (!ctrl && (scan == 28 || scan == 96)) {
                int action = editor.imeOptions & EditorInfo.IME_MASK_ACTION;
                if ((editor.inputType & InputType.TYPE_TEXT_FLAG_MULTI_LINE) != 0) {
                    connection.commitText("\n", 1);
                    return;
                }
                if (action > EditorInfo.IME_ACTION_NONE
                        && connection.performEditorAction(action)) return;
            }
        }
        long now = SystemClock.uptimeMillis();
        boolean handled = false;
        for (int action : new int[]{KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP}) {
            KeyEvent event = new KeyEvent(now, now, action, code,
                    repeat && action == KeyEvent.ACTION_DOWN ? 1 : 0, meta,
                    KeyCharacterMap.VIRTUAL_KEYBOARD, scan, 0, InputDevice.SOURCE_KEYBOARD);
            // Use TextView's own canCopy/canCut rules, including password
            // fields, plus its Android clipboard, receive-content and undo stack.
            if (ctrl && action == KeyEvent.ACTION_DOWN && focus.dispatchKeyShortcutEvent(event)) return;
            boolean consumed = window.dispatchKey(activity, event);
            if (action == KeyEvent.ACTION_DOWN) handled = consumed;
        }
        if (!handled && direction != 0 && window.focused(activity) == focus) {
            View next = focus.focusSearch(direction);
            if (next != null && next != focus && next.requestFocus(direction)) close();
        }
    }
}
