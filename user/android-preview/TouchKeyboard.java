package org.bndroid.preview;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;

/** Software-display keyboard. Composition and edits use the active Android connection. */
final class TouchKeyboard {
    interface Actions {
        void hide();
        boolean canCompose();
        void erase(boolean before);
        void touchEnter();
    }

    private static final int INK = 0xff17181b, BLUE = 0xff007aff;
    static final int PAPER = 0xffd4d7de;
    private final TouchKeys keys = new TouchKeys();
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path icon = new Path();

    boolean visible() { return keys.visible(); }
    int edge() { return keys.top(); }
    void place(int caret) { keys.place(caret); }

    void open(int caret, int type) {
        int kind = type & InputType.TYPE_MASK_CLASS;
        keys.open(caret, kind == InputType.TYPE_CLASS_NUMBER || kind == InputType.TYPE_CLASS_PHONE
                || kind == InputType.TYPE_CLASS_DATETIME);
    }

    void close() { keys.close(); }

    private final PreviewLanguage language;
    private float aspect = 1;
    void aspect(float ratio) {
        aspect = ratio;
        paint.setTextScaleX(ratio);
    }

    String morePinyin() {
        return language.text("Keep typing, or press Enter for letters", "继续输入拼音，按回车保留字母",
                "入力を続けるか改行で英字を確定", "계속 입력하거나 엔터로 영문 입력");
    }

    TouchKeyboard(PreviewLanguage language) {
        this.language = language;
    }

    private String action(EditorInfo editor) {
        if ((editor.inputType & InputType.TYPE_TEXT_FLAG_MULTI_LINE) != 0
                || (editor.imeOptions & EditorInfo.IME_FLAG_NO_ENTER_ACTION) != 0) return language.text("Return", "换行", "改行", "줄바꿈");
        switch (editor.imeOptions & EditorInfo.IME_MASK_ACTION) {
            case EditorInfo.IME_ACTION_GO: return language.text("Go", "前往", "移動", "이동");
            case EditorInfo.IME_ACTION_NEXT: return language.text("Next", "下个", "次へ", "다음");
            case EditorInfo.IME_ACTION_PREVIOUS: return language.text("Prev", "上个", "前へ", "이전");
            case EditorInfo.IME_ACTION_SEND: return language.text("Send", "发送", "送信", "보내기");
            case EditorInfo.IME_ACTION_SEARCH: return language.text("Search", "搜索", "検索", "검색");
            case EditorInfo.IME_ACTION_DONE: return language.text("Done", "完成", "完了", "완료");
            default: return language.text("Enter", "回车", "確定", "입력");
        }
    }

    boolean touch(Actions keyboard, CompositionBar composition, InputConnection input, int action, int x, int y) {
        if (action == MotionEvent.ACTION_DOWN) return keys.down(x, y);
        if (!keys.captured()) return false;
        int value = keys.track(x, y, action == MotionEvent.ACTION_UP);
        if (value < 0 || !visible() || input == null) return true;
        switch (value) {
            case TouchKeys.HIDE:
                keyboard.hide();
                break;
            case TouchKeys.LANGUAGE:
                if (keyboard.canCompose()) {
                    composition.cycle(input);
                    if (keys.symbols()) keys.toggleLayer();
                    keys.resetShift();
                }
                break;
            case TouchKeys.LAYER:
                keys.toggleLayer();
                break;
            case TouchKeys.SHIFT:
                if (keys.symbols() || composition.allowShift()) keys.toggleShift();
                break;
            case TouchKeys.BACKSPACE:
                if (!composition.key(input, KeyEvent.KEYCODE_DEL, 0, false)) keyboard.erase(true);
                break;
            case TouchKeys.ENTER:
                if (!composition.key(input, KeyEvent.KEYCODE_ENTER, 0, false)) keyboard.touchEnter();
                break;
            case ' ':
                if (!composition.key(input, KeyEvent.KEYCODE_SPACE, 0, false)) input.commitText(" ", 1);
                break;
            default:
                if (composition.active() && !keys.symbols() && Character.isLetter(value)) {
                    composition.letter(input, (char)value);
                } else if (composition.active() && value == '\'' && composition.pending()) {
                    composition.key(input, KeyEvent.KEYCODE_APOSTROPHE, 0, false);
                } else if (composition.japanese() && value == '-') {
                    composition.key(input, KeyEvent.KEYCODE_MINUS, 0, false);
                } else {
                    composition.separator(input, (char)value);
                }
                keys.resetShift();
        }
        return true;
    }

    private void symbol(Canvas canvas, int x, int y, int key) {
        paint.setStyle(Paint.Style.STROKE);
        paint.setStrokeCap(Paint.Cap.ROUND);
        paint.setStrokeJoin(Paint.Join.ROUND);
        paint.setStrokeWidth(4);
        icon.reset();
        if (key == TouchKeys.BACKSPACE) {
            icon.moveTo(x - 22, y);
            icon.lineTo(x - 9, y - 15);
            icon.lineTo(x + 21, y - 15);
            icon.lineTo(x + 21, y + 15);
            icon.lineTo(x - 9, y + 15);
            icon.close();
            canvas.drawLine(x - 4, y - 6, x + 8, y + 6, paint);
            canvas.drawLine(x - 4, y + 6, x + 8, y - 6, paint);
        } else if (key == TouchKeys.SHIFT) {
            icon.moveTo(x - 18, y);
            icon.lineTo(x, y - 19);
            icon.lineTo(x + 18, y);
            icon.lineTo(x + 8, y);
            icon.lineTo(x + 8, y + 15);
            icon.lineTo(x - 8, y + 15);
            icon.lineTo(x - 8, y);
            icon.close();
        } else {
            icon.moveTo(x - 15, y - 6);
            icon.lineTo(x, y + 8);
            icon.lineTo(x + 15, y - 6);
        }
        canvas.drawPath(icon, paint);
        paint.setStyle(Paint.Style.FILL);
    }

    void draw(Canvas canvas, EditorInfo editor, CompositionBar composition, boolean canCompose) {
        if (!visible()) return;
        if (!composition.allowShift()) keys.resetShift();
        int top = keys.top();
        paint.setColor(PAPER);
        canvas.drawRect(0, top, 720, top + TouchKeys.HEIGHT, paint);
        paint.setTextAlign(Paint.Align.CENTER);
        for (TouchKeys.Key k : keys.cells()) {
            int x = k.left + k.width / 2, y = k.top + top + TouchKeys.ROW/2, code = k.value;
            boolean active = code == TouchKeys.ENTER || (code == TouchKeys.SHIFT && keys.shifted())
                    || (code == TouchKeys.LANGUAGE && composition.active());
            boolean disabled = (code == TouchKeys.LANGUAGE && !canCompose)
                    || (code == TouchKeys.SHIFT && !composition.allowShift() && !keys.symbols());
            boolean pressed = keys.pressed() == code && !disabled;
            int rise = pressed ? 2 : 0;
            float r = code <= 32 ? 17 : 14;
            paint.setColor(0x59071430);
            canvas.drawRoundRect(k.left+4, y-40, k.left+k.width-4, y+44, r, r, paint);
            paint.setColor(active ? BLUE : code < 32 ? 0xffb1b7c3 : 0xfffcfcff);
            if (pressed) paint.setColor(active ? 0xff005cda : 0xff8cbff9);
            canvas.drawRoundRect(k.left+4, y-43+rise, k.left+k.width-4, y+41+rise, r, r, paint);
            y += rise;
            paint.setColor(disabled ? 0xff626b7a : active ? 0xffffffff : INK);
            if (code == TouchKeys.BACKSPACE || code == TouchKeys.HIDE
                    || (code == TouchKeys.SHIFT && !keys.symbols())) {
                canvas.save();
                canvas.scale(aspect, 1f, x, y);
                symbol(canvas, x, y, code);
                canvas.restore();
                continue;
            }
            String label;
            switch (code) {
                case TouchKeys.SHIFT: label = keys.shifted() ? "123" : "#+="; break;
                case TouchKeys.LAYER: label = keys.symbols() ? "ABC" : "123"; break;
                case TouchKeys.LANGUAGE: label = composition.active() ? composition.modeLabel() : language.text("EN", "英", "英", "영문"); break;
                case TouchKeys.ENTER: label = composition.japanesePending() ? "確定" : composition.pending() ? language.text("Raw", "原文", "原文", "원문") : action(editor); break;
                case ' ': label = composition.japanesePending() ? "変換" : composition.pending() ? language.text("Select", "选词", "選択", "선택") : language.text("Space", "空格", "空白", "공백"); break;
                case ',': case '.': label = composition.punctuation((char)code); break;
                default: label = composition.characterLabel((char)code);
            }
            paint.setTextSize(aspect < .6f ? (code <= 32 ? 38 : 48) : (code <= 32 ? 29 : 42));
            float width = paint.measureText(label);
            if (width > k.width - 16) paint.setTextSize(paint.getTextSize() * (k.width - 16) / width);
            canvas.drawText(label, x, y - (paint.ascent() + paint.descent()) / 2, paint);
        }
    }
}
