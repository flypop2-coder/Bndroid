package org.bndroid.preview;

import java.util.HashMap;

/** Bounded romaji input, with direct kana and a small offline conversion table. */
final class Kana {
    private static final int LIMIT = 40;
    private final StringBuilder spelling = new StringBuilder();
    private String[] choices = {};
    private String display = "";

    private static final class Dictionary {
        static final HashMap<String, String> readings = new HashMap<>();
        static final HashMap<String, String[]> words = new HashMap<>();

        private static void row(String prefix, String kana) {
            for (int i = 0; i < 5; i++) {
                char c = kana.charAt(i);
                if (c != '-') readings.put(prefix + "aiueo".charAt(i), String.valueOf(c));
            }
        }

        static {
            row("", "あいうえお"); row("k", "かきくけこ"); row("g", "がぎぐげご");
            row("s", "さしすせそ"); row("z", "ざじずぜぞ"); row("t", "たちつてと");
            row("d", "だぢづでど"); row("n", "なにぬねの"); row("h", "はひふへほ");
            row("b", "ばびぶべぼ"); row("p", "ぱぴぷぺぽ"); row("m", "まみむめも");
            row("y", "や-ゆ-よ"); row("r", "らりるれろ"); row("w", "わ-う-を");
            row("x", "ぁぃぅぇぉ"); row("l", "ぁぃぅぇぉ");
            row("xy", "ゃ-ゅ-ょ"); row("ly", "ゃ-ゅ-ょ");
            for (String pair : ("shiし chiち tsuつ fuふ jiじ yiい yeいぇ woを wiうぃ weうぇ "
                    + "xwaゎ lwaゎ xtuっ ltuっ xtsuっ ltsuっ xkaゕ xkeゖ "
                    + "jaじゃ juじゅ joじょ jeじぇ shaしゃ shuしゅ shoしょ sheしぇ "
                    + "chaちゃ chuちゅ choちょ cheちぇ "
                    + "faふぁ fiふぃ feふぇ foふぉ fyuふゅ "
                    + "vaゔぁ viゔぃ vuゔ veゔぇ voゔぉ vyuゔゅ "
                    + "tsaつぁ tsiつぃ tseつぇ tsoつぉ thiてぃ thuてゅ dhiでぃ dhuでゅ "
                    + "twuとぅ dwuどぅ kwaくぁ gwaぐぁ").split(" ")) {
                int split = 0;
                while (pair.charAt(split) <= 'z') split++;
                readings.put(pair.substring(0, split), pair.substring(split));
            }
            String initials = "kgsztdnhbpmrjc";
            String bases = "きぎしじちぢにひびぴみりじち";
            for (int i = 0; i < initials.length(); i++) {
                for (int j = 0; j < 4; j++) {
                    readings.put(initials.charAt(i) + "y" + "aueo".charAt(j),
                            "" + bases.charAt(i) + "ゃゅぇょ".charAt(j));
                }
            }
            for (String entry : ("にほん,日本 にっぽん,日本 にほんご,日本語 にほんじん,日本人 "
                    + "きょう,今日,京 あした,明日 きのう,昨日 らいしゅう,来週 こんしゅう,今週 "
                    + "わたし,私 ぼく,僕 ひと,人 なまえ,名前 じかん,時間 いま,今 "
                    + "ともだち,友達 がっこう,学校 せんせい,先生 がくせい,学生 しごと,仕事 "
                    + "とうきょう,東京 きょうと,京都 おおさか,大阪 おきなわ,沖縄 しんかんせん,新幹線 "
                    + "でんわ,電話 でんしゃ,電車 えき,駅 かいしゃ,会社 かいぎ,会議 "
                    + "てんき,天気 あめ,雨,飴 はな,花,鼻 やま,山 かわ,川 うみ,海 そら,空 "
                    + "かんじ,漢字,感じ もじ,文字 にゅうりょく,入力 へんかん,変換 "
                    + "けんさく,検索 じゅうしょ,住所 ほぞん,保存 しゃしん,写真 どうが,動画 "
                    + "おんがく,音楽 せってい,設定 ちず,地図 としょかん,図書館 "
                    + "せかい,世界 へいわ,平和 さくら,桜 はし,橋,箸,端 みず,水 ほん,本 "
                    + "あい,愛 すき,好き げんき,元気 ありがとう,有難う "
                    + "よろしく,宜しく おねがいします,お願いします おはよう,お早う "
                    + "こんにちは,今日は だいじょうぶ,大丈夫 わかりました,分かりました "
                    + "いきます,行きます みる,見る たべる,食べる かえる,帰る,変える").split(" ")) {
                String[] fields = entry.split(",");
                words.put(fields[0], java.util.Arrays.copyOfRange(fields, 1, fields.length));
            }
        }
    }

    boolean pending() { return spelling.length() > 0; }
    String spelling() { return spelling.toString(); }
    String display() { return display; }
    String choice(int slot) { return slot >= 0 && slot < choices.length ? choices[slot] : null; }
    int count() { return choices.length; }

    boolean type(char key) {
        if (spelling.length() >= LIMIT) return false;
        spelling.append(Character.toLowerCase(key));
        rebuild();
        return true;
    }

    void erase() {
        if (pending()) spelling.setLength(spelling.length() - 1);
        rebuild();
    }

    void clear() {
        spelling.setLength(0);
        choices = new String[0];
        display = "";
    }

    private void rebuild() {
        if (!pending()) {
            clear();
            return;
        }
        String raw = spelling();
        StringBuilder kana = new StringBuilder();
        int n = raw.length();
        for (int at = 0; at < n;) {
            char c = raw.charAt(at);
            char next = at + 1 < n ? raw.charAt(at + 1) : 0;
            if (c == '-') {
                kana.append('ー');
                at++;
            } else if (c == 'n' && "aiueoy".indexOf(next) < 0) {
                kana.append('ん');
                // nn at the end represents one ん. In nna the second n begins な.
                at += next == '\'' || (next == 'n' && (at + 2 == n
                        || "aiueoy".indexOf(raw.charAt(at + 2)) < 0)) ? 2 : 1;
            } else if ((c == next && "aiueo".indexOf(c) < 0) || raw.startsWith("tch", at)) {
                kana.append('っ');
                at++;
            } else {
                int end = Math.min(n, at + 4);
                String converted = null;
                while (end > at && (converted = Dictionary.readings.get(raw.substring(at, end))) == null)
                    end--;
                if (converted == null) {
                    kana.append(c);
                    at++;
                } else {
                    kana.append(converted);
                    at = end;
                }
            }
        }
        display = kana.toString();
        StringBuilder katakana = new StringBuilder();
        for (int i = 0; i < kana.length(); i++) {
            char c = kana.charAt(i);
            katakana.append(c >= 'ぁ' && c <= 'ゖ' ? (char)(c + 0x60) : c);
        }
        String[] words = Dictionary.words.get(display);
        choices = new String[2 + (words == null ? 0 : words.length)];
        choices[0] = display;
        choices[1] = katakana.toString();
        if (words != null) System.arraycopy(words, 0, choices, 2, words.length);
    }
}
