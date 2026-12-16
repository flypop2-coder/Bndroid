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
import android.text.method.PasswordTransformationMethod;
import android.widget.TextView;

/** The touch and physical keyboards share one focused Android editor. */
final class Keyboard implements TouchKeyboard.Actions {
    private final CompositionBar composition = new CompositionBar();
    private final TouchKeyboard keys;
    private final boolean automatic;
    private WindowInput source;
    private WindowInput.Editor binding;
    private View owner;
    private InputConnection connection;
    private EditorInfo editor;
    private boolean reported;
    private KeyCharacterMap map;

    Keyboard(PreviewLanguage language, boolean automatic) {
        this.automatic = automatic;
        keys = new TouchKeyboard(language);
    }

    @Override public void hide() {
        if (source != null) source.request(false);
        dismiss();
    }

    private void dismiss() {
        if (keys.visible()) Log.i("bndroid-preview", "PREVIEW_TOUCH_KEYS visible=0");
        keys.close();
        composition.close(connection);
    }

    void close() {
        hide();
        forget();
    }

    private void forget() {
        // Android's RemoteInputConnectionImpl owns closeConnection().
        source = null;
        binding = null;
        owner = null;
        connection = null;
        editor = null;
    }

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

    static int keyCode(int scan) {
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
            case 61: return KeyEvent.KEYCODE_F3;
            case 62: return KeyEvent.KEYCODE_F4;
            case 63: return KeyEvent.KEYCODE_F5;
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

    boolean refresh(Activity activity, SoftwareWindow window) throws ReflectiveOperationException {
        boolean visible = keys.visible(), active = composition.active();
        View focus = window == null ? null : window.focused(activity);
        if (window == null || !usable(focus) || !focus.onCheckIsTextEditor()) {
            if (owner != null) close();
            return active || visible || (window != null && window.input.pending());
        }
        boolean wanted = automatic && window.input.requested();
        if (owner != null || wanted) connect(window, focus);
        if (wanted && allowed()) show();
        else {
            if (wanted && owner != null) window.input.request(false);
            if (keys.visible()) hide();
            else if (active && !canCompose()) composition.close(connection);
        }
        return visible != keys.visible() || active != composition.active() || window.input.pending();
    }

    @Override public boolean canCompose() {
        return connection != null && CompositionBar.accepts(owner, editor.inputType);
    }

    static boolean safe(int type) {
        int variation = type & InputType.TYPE_MASK_VARIATION;
        switch (type & InputType.TYPE_MASK_CLASS) {
            case InputType.TYPE_CLASS_TEXT:
                return variation != InputType.TYPE_TEXT_VARIATION_PASSWORD
                        && variation != InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
                        && variation != InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD;
            case InputType.TYPE_CLASS_NUMBER: return variation != InputType.TYPE_NUMBER_VARIATION_PASSWORD;
            case InputType.TYPE_CLASS_PHONE:
            case InputType.TYPE_CLASS_DATETIME: return true;
            default: return false;
        }
    }

    private boolean allowed() {
        if (connection == null || !safe(editor.inputType)) return false;
        if (!(owner instanceof TextView)) return true;
        TextView view = (TextView)owner;
        return safe(view.getInputType()) && !(view.getTransformationMethod() instanceof PasswordTransformationMethod);
    }

    boolean back() {
        if (composition.cancel(connection)) return true;
        if (composition.active() && !keys.visible()) {
            composition.close(connection);
            return true;
        }
        if (!keys.visible()) return false;
        hide();
        return true;
    }

    private void connect(SoftwareWindow window, View focus) throws ReflectiveOperationException {
        WindowInput.Editor served = window.input.current(focus, binding);
        if (served != null && owner == focus && binding == served) return;
        // An editor can call restartInput without moving focus. Release our
        // composing state before borrowing the replacement connection.
        if (source != null && source != window.input) source.request(false);
        if (owner != null) {
            // The previous connection has already been deactivated by IMM.
            // Do not send finishComposingText to an obsolete editor.
            forget();
            dismiss();
        }
        if (served == null) return;
        source = window.input;
        binding = served;
        editor = served.info;
        connection = served.input;
        owner = focus;
        if (!reported) {
            Log.i("bndroid-preview", "PREVIEW_EDITOR_CONNECTED display=0");
            reported = true;
        }
    }

    private void show() {
        if (keys.visible() || !allowed()) return;
        source.request(true);
        keys.open(editor.inputType);
        Log.i("bndroid-preview", "PREVIEW_TOUCH_KEYS visible=1");
    }

    boolean touch(int action, int x, int y) {
        return keys.touch(this, composition, connection, action, x, y)
                || composition.touch(connection, action, x, y);
    }

    void draw(Canvas canvas, Activity activity, SoftwareWindow window) throws ReflectiveOperationException {
        refresh(activity, window);
        if (owner == null || (!keys.visible() && !composition.active())) return;
        int caret = composition.caret(owner, window.bounds.top);
        keys.draw(canvas, editor, composition, canCompose());
        composition.draw(canvas, caret, keys, canCompose());
    }

    boolean visible() { return keys.visible(); }

    int bottomInset(SoftwareWindow window) {
        if (!keys.visible() || owner == null || window == null) return 0;
        return TouchKeys.HEIGHT + (canCompose() ? composition.stripHeight() + 8 : 0);
    }

    private final int[] location = new int[2];

    int pan(SoftwareWindow window, int inset) {
        if (inset==0 || owner==null || source!=window.input || !keys.visible()) return 0;
        int caret=composition.caret(owner,window.bounds.top);
        owner.getLocationInWindow(location);
        int bottom=location[1]+window.bounds.top+owner.getHeight();
        return Handset.editorPan(caret,bottom,inset);
    }

    @Override public void erase(boolean before) {
        CharSequence selection = connection.getSelectedText(0);
        if (selection != null && selection.length() != 0) connection.commitText("", 1);
        else connection.deleteSurroundingTextInCodePoints(before ? 1 : 0, before ? 0 : 1);
    }

    @Override public void touchEnter() {
        if (enter()) return;
        long now = SystemClock.uptimeMillis();
        for (int action : new int[]{KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP}) {
            if (connection == null) break;
            connection.sendKeyEvent(new KeyEvent(now, now, action, KeyEvent.KEYCODE_ENTER, 0, 0,
                    KeyCharacterMap.VIRTUAL_KEYBOARD, 0, KeyEvent.FLAG_SOFT_KEYBOARD, InputDevice.SOURCE_KEYBOARD));
        }
    }

    private boolean enter() {
        int action = editor.imeOptions & EditorInfo.IME_MASK_ACTION;
        if ((editor.inputType & InputType.TYPE_MASK_CLASS) == InputType.TYPE_CLASS_TEXT
                && (editor.inputType & InputType.TYPE_TEXT_FLAG_MULTI_LINE) != 0)
            return connection.commitText("\n", 1);
        if (action > EditorInfo.IME_ACTION_NONE && (editor.imeOptions & EditorInfo.IME_FLAG_NO_ENTER_ACTION) == 0
                && connection.performEditorAction(action)) {
            if (action == EditorInfo.IME_ACTION_DONE) hide();
            return true;
        }
        return false;
    }

    void send(Activity activity, SoftwareWindow window, int scan, int modifiers, boolean repeat)
            throws ReflectiveOperationException {
        boolean shift = (modifiers & 1) != 0, ctrl = (modifiers & 2) != 0;
        boolean caps = (modifiers & 4) != 0;
        int code = keyCode(scan);
        if (code == KeyEvent.KEYCODE_UNKNOWN || window == null) return;
        refresh(activity, window);
        if (composition.active() && canCompose() && composition.key(connection, code, modifiers, repeat)) return;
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
        if (focus.onCheckIsTextEditor()) connect(window, focus);
        if (code == KeyEvent.KEYCODE_F3 && connection != null) {
            if (!repeat) {
                if (keys.visible()) hide();
                else show();
            }
            return;
        }
        int meta = (shift ? KeyEvent.META_SHIFT_ON : 0) | (ctrl ? KeyEvent.META_CTRL_ON : 0)
                | (caps ? KeyEvent.META_CAPS_LOCK_ON : 0);
        int value = map.get(code, meta);
        if (connection != null) {
            if (!composition.active() && CompositionBar.accepts(focus, editor.inputType)
                    && composition.key(connection, code, modifiers, repeat)) return;
            if (ctrl && !shift && code == KeyEvent.KEYCODE_A) {
                connection.performContextMenuAction(android.R.id.selectAll);
                return;
            }
            if (!ctrl && !shift && (scan == 14 || scan == 111)) {
                // Android deletes a selection before deleting adjacent text.
                erase(scan == 14);
                return;
            }
            if (!ctrl && value >= 32 && Character.isValidCodePoint(value)) {
                connection.commitText(new String(Character.toChars(value)), 1);
                return;
            }
            if (!ctrl && (scan == 28 || scan == 96) && enter()) return;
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
