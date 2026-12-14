package org.bndroid.preview;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;

/** Tone-free, bounded full pinyin. All indices count ASCII input, including separators. */
final class Pinyin {
    static final int PAGE = 5;
    static final int LIMIT = 24;
    private String spelling = "";
    private final ArrayList<Choice> choices = new ArrayList<>();
    private int page;

    static final class Choice {
        final String text;
        final int consumed;
        Choice(String text, int consumed) {
            this.text = text;
            this.consumed = consumed;
        }
    }

    // The dictionary is only initialized when the user types in Chinese mode.
    private static final class Dictionary {
        static final HashMap<String, List<String>> rows = new HashMap<>();
        static {
            for (String row : PinyinData.ROWS) {
                String key = row.substring(0, row.indexOf(' ')).replace("'", "");
                List<String> entries = rows.get(key);
                if (entries == null) {
                    entries = new ArrayList<>();
                    rows.put(key, entries);
                }
                entries.add(row);
            }
        }
    }

    String spelling() { return spelling; }
    boolean pending() { return !spelling.isEmpty(); }
    int page() { return page; }
    int pages() { return (choices.size() + PAGE - 1) / PAGE; }

    void turn(int delta) {
        page = Math.max(0, Math.min(pages() - 1, page + delta));
    }

    Choice choice(int slot) {
        int index = page * PAGE + slot;
        return slot >= 0 && slot < PAGE && index < choices.size() ? choices.get(index) : null;
    }

    void clear() {
        spelling = "";
        page = 0;
        choices.clear();
    }

    void type(char ch) {
        if (spelling.length() == LIMIT) return;
        if (ch == '\'') {
            if (!pending() || spelling.endsWith("'")) return;
        } else if (ch < 'a' || ch > 'z') {
            return;
        }
        update(spelling + ch);
    }

    void erase() {
        if (pending()) update(spelling.substring(0, spelling.length() - 1));
    }

    void accept(Choice selected) {
        if (choices.contains(selected)) update(spelling.substring(selected.consumed));
    }

    private void update(String value) {
        clear();
        spelling = value;
        // Try longer matches first. A single syllable wins a tie with a
        // phrase (xian vs xi'an). An explicit apostrophe forces a boundary.
        for (int end = value.length(); end > 0; --end) {
            if (value.charAt(end - 1) == '\'') continue;
            String prefix = value.substring(0, end);
            List<String> rows = Dictionary.rows.get(prefix.replace("'", ""));
            if (rows == null) continue;
            int consumed = end + (end < value.length() && value.charAt(end) == '\'' ? 1 : 0);
            boolean syllable = false;
            for (int i = rows.size() - 1; i >= 0; --i) {
                String row = rows.get(i);
                int split = row.indexOf(' ');
                if (!matches(prefix, row, split)) continue;
                String words = row.substring(split + 1);
                if (row.indexOf('\'') >= 0) {
                    for (String word : words.split("/")) choices.add(new Choice(word, consumed));
                } else {
                    for (int j = 0; j < words.length(); ++j)
                        choices.add(new Choice(words.substring(j, j + 1), consumed));
                    syllable = true;
                }
            }
            if (syllable) break;
        }
    }

    private static boolean matches(String prefix, String row, int length) {
        int input = 0;
        for (int i = 0; i < length; ++i) {
            if (input < prefix.length() && prefix.charAt(input) == row.charAt(i)) ++input;
            else if (row.charAt(i) != '\'') return false;
        }
        return input == prefix.length();
    }
}
