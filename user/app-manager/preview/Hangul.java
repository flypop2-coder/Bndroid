package org.bndroid.preview;

/** Two-set Korean. Keep only the keystrokes of the unfinished syllable. */
final class Hangul {
    // Indices are the Unicode L, V and T indices of a modern Hangul syllable.
    private static final String INITIAL = "rRseEfaqQtTdwWczxvg";
    private static final String VOWELS = "koiOjpuPhynbml";
    private static final String[] MEDIAL = {
        "k", "o", "i", "O", "j", "p", "u", "P", "h", "hk", "ho", "hl",
        "y", "n", "nj", "np", "nl", "b", "m", "ml", "l"
    };
    private static final String[] FINAL = {
        "", "r", "R", "rt", "s", "sw", "sg", "e", "f", "fr", "fa", "fq", "ft", "fx",
        "fv", "fg", "a", "q", "qt", "t", "T", "d", "w", "c", "z", "x", "v", "g"
    };
    private String keys = "";

    static char normalize(char key) {
        return "REQTWOP".indexOf(key) >= 0 ? key : Character.toLowerCase(key);
    }

    private static int index(String[] table, String token) {
        for (int i = 0; i < table.length; i++) if (table[i].equals(token)) return i;
        return -1;
    }

    static String label(char key) {
        char normalized = normalize(key);
        int initial = INITIAL.indexOf(normalized);
        if (initial >= 0) return String.valueOf("ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ".charAt(initial));
        int vowel = index(MEDIAL, String.valueOf(normalized));
        return String.valueOf(vowel >= 0 ? (char)('ㅏ' + vowel) : key);
    }

    private static String render(String spelling) {
        if (spelling.isEmpty()) return "";
        int initial = INITIAL.indexOf(spelling.charAt(0));
        if (initial < 0) {
            int vowel = index(MEDIAL, spelling);
            return vowel < 0 ? null : String.valueOf((char)('ㅏ' + vowel));
        }
        if (spelling.length() == 1) return label(spelling.charAt(0));
        int end = 1;
        while (end < spelling.length() && VOWELS.indexOf(spelling.charAt(end)) >= 0) end++;
        int vowel = index(MEDIAL, spelling.substring(1, end));
        int last = index(FINAL, spelling.substring(end));
        if (vowel < 0 || last < 0) return null;
        return String.valueOf((char)(0xac00 + (initial * 21 + vowel) * 28 + last));
    }

    /** Return the completed prefix. The final consonant may move to the next syllable. */
    String type(char key) {
        char letter = normalize(key);
        if (INITIAL.indexOf(letter) < 0 && VOWELS.indexOf(letter) < 0)
            throw new IllegalArgumentException("Expected a two-set letter");
        if (render(keys + letter) != null) {
            keys += letter;
            return "";
        }
        int split = keys.length();
        if (VOWELS.indexOf(letter) >= 0 && split > 1 && INITIAL.indexOf(keys.charAt(split - 1)) >= 0)
            split--;
        String done = render(keys.substring(0, split));
        keys = keys.substring(split) + letter;
        return done;
    }

    String current() { return render(keys); }
    String spelling() { return keys; }
    boolean pending() { return !keys.isEmpty(); }
    void clear() { keys = ""; }
    void erase() {
        if (pending()) keys = keys.substring(0, keys.length() - 1);
    }
    void restore(String previous) { keys = previous; }
}
