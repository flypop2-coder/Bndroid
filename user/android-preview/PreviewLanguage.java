package org.bndroid.preview;

import java.util.Locale;

/** The instrumentation overlay is independent of the application's resource table. */
final class PreviewLanguage {
    private static final String[] TAGS = {"en-US", "zh-CN", "ja-JP", "ko-KR"};
    static final String[] NAMES = {"English", "简体中文", "日本語", "한국어"};
    Locale locale;
    private int selected;

    PreviewLanguage(String tag) {
        String language = Locale.forLanguageTag(tag).getLanguage();
        for (int i = 0; i < TAGS.length; i++) if (TAGS[i].startsWith(language)) {
            select(i);
            return;
        }
        select(0);
    }

    int index() { return selected; }

    void select(int index) {
        selected = index;
        locale = Locale.forLanguageTag(TAGS[index]);
    }

    String text(String english, String chinese, String japanese, String korean) {
        switch (selected) {
            case 1: return chinese;
            case 2: return japanese;
            case 3: return korean;
            default: return english;
        }
    }
}
