package org.bndroid.preview;

import android.graphics.Canvas;
import android.inputmethodservice.InputMethodService;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;

/** Opt-in, offline IME for the temporary device. No surrounding-text history or network permission. */
public final class BndroidInput extends InputMethodService implements TouchKeyboard.Actions {
    private final CompositionBar composition = new CompositionBar();
    private TouchKeyboard keys;
    private Pad pad;
    private EditorInfo editor;
    private boolean allowComposition;
    private int pressed = -1;

    @Override public View onCreateInputView() {
        String locale = getResources().getConfiguration().getLocales().get(0).toLanguageTag();
        keys = new TouchKeyboard(new PreviewLanguage(locale));
        pad = new Pad();
        return pad;
    }

    @Override public boolean onEvaluateFullscreenMode() { return false; }
    @Override public boolean onEvaluateInputViewShown() { return true; }

    @Override public void onStartInputView(EditorInfo info, boolean restarting) {
        super.onStartInputView(info, restarting);
        editor = info;
        pressed = -1;
        composition.close(null);
        allowComposition = CompositionBar.text(info.inputType);
        keys.open(0, info.inputType);
        pad.update();
    }

    @Override public void onFinishInputView(boolean finishingInput) {
        composition.close(getCurrentInputConnection());
        if (keys != null) keys.close();
        editor = null;
        allowComposition = false;
        pressed = -1;
        super.onFinishInputView(finishingInput);
    }

    @Override public boolean canCompose() { return allowComposition; }

    @Override public void hide() {
        composition.close(getCurrentInputConnection());
        requestHideSelf(0);
    }

    @Override public void erase(boolean before) {
        InputConnection connection = getCurrentInputConnection();
        if (connection == null) return;
        boolean sensitive = !allowComposition && editor != null &&
                (editor.inputType & InputType.TYPE_MASK_CLASS) == InputType.TYPE_CLASS_TEXT;
        if (sensitive) {
            sendDownUpKeyEvents(before ? KeyEvent.KEYCODE_DEL : KeyEvent.KEYCODE_FORWARD_DEL);
            return;
        }
        CharSequence selected = connection.getSelectedText(0);
        if (selected != null && selected.length() > 0) connection.commitText("", 1);
        else if (!connection.deleteSurroundingTextInCodePoints(before ? 1 : 0, before ? 0 : 1))
            sendDownUpKeyEvents(before ? KeyEvent.KEYCODE_DEL : KeyEvent.KEYCODE_FORWARD_DEL);
    }

    @Override public void touchEnter() {
        InputConnection connection = getCurrentInputConnection();
        if (connection == null || editor == null) return;
        boolean lines = (editor.inputType & InputType.TYPE_MASK_CLASS) == InputType.TYPE_CLASS_TEXT
                && (editor.inputType & InputType.TYPE_TEXT_FLAG_MULTI_LINE) != 0;
        if (lines) connection.commitText("\n", 1);
        else if (!sendDefaultEditorAction(true)) sendDownUpKeyEvents(KeyEvent.KEYCODE_ENTER);
    }

    @Override public boolean onKeyDown(int code, KeyEvent event) {
        InputConnection connection = getCurrentInputConnection();
        if (editor != null && canCompose() && connection != null && isInputViewShown()
                && !event.isAltPressed() && !event.isMetaPressed()) {
            int modifiers = (event.isShiftPressed() ? 1 : 0) | (event.isCtrlPressed() ? 2 : 0);
            if (composition.key(connection, code, modifiers, event.getRepeatCount() != 0)) {
                pressed = code;
                pad.update();
                return true;
            }
        }
        return super.onKeyDown(code, event);
    }

    @Override public boolean onKeyUp(int code, KeyEvent event) {
        if (code == pressed) {
            pressed = -1;
            return true;
        }
        return super.onKeyUp(code, event);
    }

    private final class Pad extends View {
        private int claimed = -1;

        Pad() {
            super(BndroidInput.this);
            setBackgroundColor(TouchKeyboard.PAPER);
        }

        // Android draws gestural navigation over the bottom of the IME.
        // Reserve the system's full inset outside the shared key geometry.
        private int navPixels;
        @Override public android.view.WindowInsets onApplyWindowInsets(android.view.WindowInsets insets) {
            int bottom = insets.getInsetsIgnoringVisibility(android.view.WindowInsets.Type.navigationBars()).bottom;
            if (bottom != navPixels) {
                navPixels = bottom;
                requestLayout();
            }
            return super.onApplyWindowInsets(insets);
        }

        private int height() { return TouchKeys.HEIGHT + (canCompose() ? composition.stripHeight()+8 : 0); }
        // Keep enough vertical space for the app and for the candidate
        // strip. Bottom-anchor the rows so switching modes never moves a key.
        private boolean wide() {
            return getResources().getConfiguration().orientation ==
                    android.content.res.Configuration.ORIENTATION_LANDSCAPE;
        }
        private float scaleXFor(int w) { return wide() ? w / 840f : w / 720f; }
        private float scaleYFor(int w) { return wide() ? w * .60f / 1600f : w / 720f; }
        private float margin(int w) { return (w - 720 * scaleXFor(w)) * .5f; }
        private int measured(int width) {
            int navigation = Math.round(24 * getResources().getDisplayMetrics().density);
            return Math.round(height()*scaleYFor(width)) + Math.max(navigation, navPixels);
        }

        void update() {
            if (getHeight() != measured(getWidth())) requestLayout();
            invalidate();
        }

        @Override protected void onMeasure(int widthSpec, int heightSpec) {
            int width = MeasureSpec.getSize(widthSpec);
            setMeasuredDimension(width, measured(width));
        }

        @Override protected void onDraw(Canvas canvas) {
            if (editor == null || keys == null) return;
            float horizontal = scaleXFor(getWidth()), vertical = scaleYFor(getWidth());
            canvas.save();
            canvas.translate(margin(getWidth()), 0);
            canvas.scale(horizontal, vertical);
            canvas.translate(0, height()-1600);
            keys.aspect(vertical / horizontal);
            composition.aspect(vertical / horizontal);
            keys.draw(canvas, editor, composition, canCompose());
            composition.draw(canvas, 0, keys, canCompose());
            canvas.restore();
        }

        @Override public boolean onTouchEvent(MotionEvent e) {
            InputConnection connection = getCurrentInputConnection();
            if (editor == null || connection == null || getWidth() == 0) return false;
            int action = e.getActionMasked();
            if (action == MotionEvent.ACTION_DOWN) claimed = e.getPointerId(0);
            int index = e.findPointerIndex(claimed);
            if (index < 0) return true;
            if (action == MotionEvent.ACTION_POINTER_UP && e.getActionIndex() == index)
                action = MotionEvent.ACTION_UP;
            int x = Math.round((e.getX(index) - margin(getWidth())) / scaleXFor(getWidth()));
            int y = Math.round(e.getY(index) / scaleYFor(getWidth())) + 1600 - height();
            if (action == MotionEvent.ACTION_CANCEL) {
                x = y = -1;
                action = MotionEvent.ACTION_UP;
            }
            if (action == MotionEvent.ACTION_UP) claimed = -1;
            if (!keys.touch(BndroidInput.this, composition, connection, action, x, y))
                composition.touch(connection, action, x, y);
            update();
            return true;
        }
    }
}
