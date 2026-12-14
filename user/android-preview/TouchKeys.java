package org.bndroid.preview;

/** Geometry and gesture ownership for a 720px software keyboard. */
final class TouchKeys {
    static final int HEIGHT = 448;
    // Leave the last 48 px for the system gesture handle. Keep the same
    // IME inset and candidate-bar anchor observed by the app.
    static final int ROW = (HEIGHT - 48 - 8) / 4;
    static final int NONE = -1, PANEL = -2, SHIFT = 1, LAYER = 2, LANGUAGE = 3, HIDE = 4;
    static final int BACKSPACE = 8, ENTER = 10;
    private static final String[] LETTERS = {"qwertyuiop", "asdfghjkl", "zxcvbnm"};
    private static final String[] SYMBOLS = {"1234567890", "@#$%&-+()", "!?\"':;/"};
    private static final String[] MORE = {"~\u0060|\\^_[]{}", "€£¥=<>*+%", "！？…、《》·"};
    private static final int[] BOTTOM = {LAYER, LANGUAGE, ',', ' ', '.', ENTER, HIDE};
    private static final int[] WIDTHS = {94, 86, 62, 206, 62, 108, 86};

    static final class Key {
        final int value, left, top, width;
        Key(int value, int left, int top, int width) {
            this.value = value;
            this.left = left;
            this.top = top;
            this.width = width;
        }

        boolean contains(int x, int y) {
            return x >= left && x < left + width && y >= top && y < top + ROW;
        }
    }

    private final Key[] cells = new Key[35];
    private int top, pressed = NONE;
    private boolean showing, captured, shifted, symbols;

    int top() { return top; }
    boolean visible() { return showing; }
    boolean shifted() { return shifted; }
    boolean symbols() { return symbols; }
    int pressed() { return pressed; }
    Key[] cells() { return cells; }

    void open(int caret, boolean numbers) {
        showing = true;
        symbols = numbers;
        shifted = false;
        place(caret);
        layout();
    }

    void place(int caret) {
        // Use the opposite edge once the insertion point reaches the
        // composition strip. Never move an active key under a held finger.
        if (!captured) top = caret > 934 ? 0 : 1600 - HEIGHT;
    }

    void close() {
        showing = false;
        pressed = NONE;
        shifted = symbols = false;
        // A release after window focus changed still belongs to us.
    }

    void toggleShift() {
        shifted = !shifted;
        layout();
    }

    void toggleLayer() {
        symbols = !symbols;
        shifted = false;
        layout();
    }

    void resetShift() {
        if (shifted && !symbols) toggleShift();
    }

    private void layout() {
        String[] rows = symbols ? (shifted ? MORE : SYMBOLS) : LETTERS;
        int index = 0;
        for (int row = 0; row < rows.length; ++row) {
            String line = rows[row];
            int x = (720 - 70 * line.length()) / 2;
            if (row == 2) cells[index++] = new Key(SHIFT, 8, 8 + 2 * ROW, x - 8);
            for (int i = 0; i < line.length(); ++i) {
                char value = line.charAt(i);
                if (!symbols && shifted) value = Character.toUpperCase(value);
                cells[index++] = new Key(value, x, 8 + row * ROW, 70);
                x += 70;
            }
            if (row == 2) cells[index++] = new Key(BACKSPACE, x, 8 + 2 * ROW, 712 - x);
        }
        int x = 8;
        for (int i = 0; i < BOTTOM.length; ++i) {
            cells[index++] = new Key(BOTTOM[i], x, 8 + 3 * ROW, WIDTHS[i]);
            x += WIDTHS[i];
        }
    }

    int target(int x, int y) {
        if (!showing || y < top || y >= top + HEIGHT || x < 0 || x >= 720) return NONE;
        for (Key key : cells) if (key.contains(x, y - top)) return key.value;
        return PANEL;
    }

    boolean down(int x, int y) {
        pressed = target(x, y);
        captured = pressed != NONE;
        return captured;
    }

    boolean captured() { return captured; }

    int track(int x, int y, boolean up) {
        if (!captured || pressed != target(x, y)) pressed = NONE;
        if (!up) return NONE;
        captured = false;
        int result = pressed;
        pressed = NONE;
        return result;
    }
}
