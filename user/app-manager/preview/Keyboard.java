package org.bndroid.preview;

import android.app.Activity;
import android.os.SystemClock;
import android.text.InputType;
import android.util.Log;
import android.view.InputDevice;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.View;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;

/** US keyboard on the software display. No clipboard, dictionary or key logging. */
final class Keyboard {
    private View owner;
    private InputConnection connection;
    private EditorInfo editor;
    private boolean reported;

    void close() {
        if (connection != null) connection.closeConnection();
        owner = null;
        connection = null;
        editor = null;
    }

    private static char printable(int scan, boolean shift, boolean caps) {
        String letters = null;
        int base = 0;
        if (scan >= 16 && scan <= 25) { letters = "qwertyuiop"; base = 16; }
        if (scan >= 30 && scan <= 38) { letters = "asdfghjkl"; base = 30; }
        if (scan >= 44 && scan <= 50) { letters = "zxcvbnm"; base = 44; }
        if (letters != null) {
            char value = letters.charAt(scan - base);
            return shift != caps ? Character.toUpperCase(value) : value;
        }
        if (scan >= 2 && scan <= 13)
            return (shift ? "!@#$%^&*()_+" : "1234567890-=").charAt(scan - 2);
        switch (scan) {
            case 26: return shift ? '{' : '[';
            case 27: return shift ? '}' : ']';
            case 39: return shift ? ':' : ';';
            case 40: return shift ? '"' : '\'';
            case 41: return shift ? '~' : 96;
            case 43: return shift ? '|' : '\\';
            case 51: return shift ? '<' : ',';
            case 52: return shift ? '>' : '.';
            case 53: return shift ? '?' : '/';
            case 57: return ' ';
            default: return 0;
        }
    }

    private static int keyCode(int scan, char value) {
        switch (scan) {
            case 14: return KeyEvent.KEYCODE_DEL;
            case 15: return KeyEvent.KEYCODE_TAB;
            case 28: case 96: return KeyEvent.KEYCODE_ENTER;
            case 102: return KeyEvent.KEYCODE_MOVE_HOME;
            case 103: return KeyEvent.KEYCODE_DPAD_UP;
            case 105: return KeyEvent.KEYCODE_DPAD_LEFT;
            case 106: return KeyEvent.KEYCODE_DPAD_RIGHT;
            case 107: return KeyEvent.KEYCODE_MOVE_END;
            case 108: return KeyEvent.KEYCODE_DPAD_DOWN;
            case 111: return KeyEvent.KEYCODE_FORWARD_DEL;
            case 57: return KeyEvent.KEYCODE_SPACE;
        }
        if (value >= 'a' && value <= 'z') return KeyEvent.KEYCODE_A + value - 'a';
        if (value >= '0' && value <= '9') return KeyEvent.KEYCODE_0 + value - '0';
        return KeyEvent.KEYCODE_UNKNOWN;
    }

    void send(Activity activity, int scan, int modifiers, boolean repeat) {
        View focus = activity.getCurrentFocus();
        if (owner != focus) close();
        if (focus == null || !focus.isAttachedToWindow() || !focus.hasWindowFocus()
                || !focus.isEnabled() || !focus.isShown() || !focus.hasFocus()) {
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
        boolean shift = (modifiers & 1) != 0, ctrl = (modifiers & 2) != 0;
        boolean caps = (modifiers & 4) != 0;
        char value = printable(scan, shift, caps);
        if (connection != null) {
            if (ctrl && scan == 30) {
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
            if (!ctrl && value != 0) {
                connection.commitText(String.valueOf(value), 1);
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
        int code = keyCode(scan, printable(scan, false, false));
        if (code == KeyEvent.KEYCODE_UNKNOWN) return;
        int meta = (shift ? KeyEvent.META_SHIFT_ON : 0) | (ctrl ? KeyEvent.META_CTRL_ON : 0)
                | (caps ? KeyEvent.META_CAPS_LOCK_ON : 0);
        long now = SystemClock.uptimeMillis();
        for (int action : new int[]{KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP}) {
            KeyEvent event = new KeyEvent(now, now, action, code,
                    repeat && action == KeyEvent.ACTION_DOWN ? 1 : 0, meta,
                    KeyCharacterMap.VIRTUAL_KEYBOARD, scan, 0, InputDevice.SOURCE_KEYBOARD);
            activity.dispatchKeyEvent(event);
        }
    }
}
