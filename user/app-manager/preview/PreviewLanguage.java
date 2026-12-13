package org.bndroid.preview;

import java.util.Locale;

/** The instrumentation overlay is independent of the application's resource table. */
final class PreviewLanguage {
    final Locale locale;

    PreviewLanguage(String tag) {
        locale = Locale.forLanguageTag(tag);
    }

    String text(String english, String chinese, String japanese, String korean) {
        switch (locale.getLanguage()) {
            case "zh": return chinese;
            case "ja": return japanese;
            case "ko": return korean;
            default: return english;
        }
    }
}
