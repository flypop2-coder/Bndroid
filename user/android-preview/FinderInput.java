package org.bndroid.preview;

import android.graphics.Canvas;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnectionWrapper;

/** A bounded, end-of-line editor owned by the launcher APK. It never receives
 * an Activity, a window token, a user's clipboard or the parked app's editor. */
final class FinderInput implements TouchKeyboard.Actions {
    private static final int LIMIT = 80;
    private final TouchKeyboard keys;
    private final CompositionBar composition = new CompositionBar();
    private final EditorInfo editor = new EditorInfo();
    private String value = "";
    private int composing = -1;
    private boolean submit;

    FinderInput(PreviewLanguage language) {
        keys = new TouchKeyboard(language);
        editor.inputType = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
        editor.imeOptions = EditorInfo.IME_ACTION_SEARCH;
    }

    private boolean replace(CharSequence text, boolean provisional) {
        if (text == null) return false;
        int offset = composing < 0 ? value.length() : composing;
        if (text.length() > LIMIT - offset) return false;
        value = value.substring(0, offset) + text;
        composing = provisional ? offset : -1;
        return true;
    }

    // Only the five synchronous operations used by TouchKeyboard and
    // CompositionBar. A null target prevents forwarding to another editor.
    private final InputConnectionWrapper input = new InputConnectionWrapper(null, false) {
        @Override public boolean beginBatchEdit() { return true; }
        @Override public boolean endBatchEdit() { return true; }
        @Override public boolean commitText(CharSequence text, int cursor) {
            return replace(text, false);
        }
        @Override public boolean setComposingText(CharSequence text, int cursor) {
            return replace(text, true);
        }
        @Override public boolean finishComposingText() {
            composing = -1;
            return true;
        }
    };

    void clear() {
        composition.cancel(input);
        value = "";
        composing = -1;
        submit = false;
    }

    String query() { return value; }
    boolean visible() { return keys.visible(); }
    void open() { if (!visible()) keys.open(600, editor.inputType); }
    void close() { hide(); clear(); }

    @Override public void hide() {
        composition.close(input);
        keys.close();
    }

    @Override public boolean canCompose() { return true; }

    @Override public void erase(boolean before) {
        if (!before || value.isEmpty()) return;
        input.finishComposingText();
        value = value.substring(0, value.offsetByCodePoints(value.length(), -1));
    }

    @Override public void touchEnter() { submit = true; }

    boolean handles(int y) {
        return visible() && y >= keys.edge() - 8 - composition.stripHeight() && y < 1552;
    }

    boolean touch(int action, int x, int y) {
        submit = false;
        if (!keys.touch(this, composition, input, action, x, y)) composition.touch(input, action, x, y);
        return submit;
    }

    boolean key(int scan, int meta, boolean repeat) {
        int code = Keyboard.keyCode(scan);
        if (code == KeyEvent.KEYCODE_F3) {
            if (!repeat) { if (visible()) hide(); else open(); }
            return false;
        }
        open();
        if (composition.key(input, code, meta, repeat) || (meta & 2) != 0) return false;
        if (code == KeyEvent.KEYCODE_ENTER) return !repeat;
        if (code == KeyEvent.KEYCODE_DEL) erase(true);
        else if (code >= KeyEvent.KEYCODE_A && code <= KeyEvent.KEYCODE_Z)
            replace(String.valueOf((char) (((meta & 1) == 0 ? 'a' : 'A') + code - KeyEvent.KEYCODE_A)), false);
        else if (code >= KeyEvent.KEYCODE_0 && code <= KeyEvent.KEYCODE_9)
            replace(String.valueOf(code - KeyEvent.KEYCODE_0), false);
        else if (code == KeyEvent.KEYCODE_SPACE) replace(" ", false);
        else if (code == KeyEvent.KEYCODE_PERIOD) replace(".", false);
        else if (code == KeyEvent.KEYCODE_MINUS) replace((meta & 1) == 0 ? "-" : "_", false);
        return false;
    }

    void draw(Canvas c) {
        if (!visible()) return;
        keys.draw(c, editor, composition, true);
        composition.draw(c, 600, keys, true);
    }
}
