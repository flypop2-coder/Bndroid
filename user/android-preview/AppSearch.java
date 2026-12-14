package org.bndroid.preview;

import java.text.Normalizer;
import java.util.Locale;

/** Search is local. No queries are logged or saved. */
final class AppSearch {
    private final String title, packageKey, alternatives;

    AppSearch(String label, String packageName) {
        title = key(label);
        packageKey = key(packageName);
        StringBuilder aliases = new StringBuilder();
        for (String alias : names(packageName).split(" ")) {
            if (!alias.isEmpty()) aliases.append(key(alias)).append(' ');
        }
        alternatives = aliases.toString();
    }

    // Exact label or package, then prefix, then other names and substrings.
    int score(String query) {
        if (query.isEmpty() || title.equals(query) || packageKey.equals(query)) return 0;
        if (title.startsWith(query)) return 1;
        return title.contains(query) || packageKey.contains(query) || alternatives.contains(query) ? 2 : -1;
    }

    static String key(String text) {
        // Fold half-width Kana before mapping Katakana to Hiragana. Keep
        // dakuten, small kana, Hangul syllables and CJK characters intact.
        String input = Normalizer.normalize(text, Normalizer.Form.NFKC).toLowerCase(Locale.ROOT);
        StringBuilder result = new StringBuilder();
        for (int i = 0; i < input.length(); ) {
            int cp = input.codePointAt(i);
            i += Character.charCount(cp);
            if (Character.isWhitespace(cp)) continue;
            if (cp >= 0x30a1 && cp <= 0x30f6) cp -= 0x60;
            if (cp >= 0xc0 && cp <= 0x24f) {
                String letter = Normalizer.normalize(new String(Character.toChars(cp)), Normalizer.Form.NFD);
                cp = letter.codePointAt(0);
            }
            result.appendCodePoint(cp);
        }
        return result.toString();
    }

    private static String names(String id) {
        switch (id) {
            case "recent": return "recents switcher windows recentapps 后台 任务切换 houtai 最近使用 最近のアプリ アプリスイッチャー 최근앱";
            case "clock": return "clock stopwatch 时钟 秒表 shizhong miaobiao 時計 とけい ストップウォッチ 시계 스톱워치";
            case "org.bndroid.counter": return "counter count 计数器 jishuqi カウンター 카운터";
            case "timer": return "timer countdown 计时器 倒计时 jishiqi daojishi タイマー カウントダウン 타이머";
            case "world": return "worldclock timezone 世界时钟 世界时间 shijieshizhong 时区 世界時計 せかいどけい 세계시계";
            case "convert": return "convert units converter 换算 单位换算 huansuan 単位換算 たんいかんさん 단위변환";
            case "customize": return "customize edit icons 自定 图标 ziding カスタマイズ アイコン 사용자화 아이콘";
            case "language": return "languages 语言 yuyan 言語 げんご 언어";
            case "wallpaper": return "wallpaper background 壁纸 bizhi 壁紙 かべがみ 배경화면";
            case "org.bndroid.notes": return "notes notebook memo 随手记 备忘录 suishouji beiwanglu メモ 메모";
            case "org.bndroid.bill": return "split bill 一起算 分账 yiqisuan fenzhang 割り勘 わりかん 정산";
            case "com.google.android.deskclock":
            case "com.android.deskclock": return "alarm timer clock 时钟 闹钟 shizhong naozhong 時計 とけい 시계 알람";
            case "calendar":
            case "com.google.android.calendar":
            case "com.android.calendar": return "calendar 日历 rili カレンダー 캘린더 달력";
            case "com.android.settings": return "settings 设置 shezhi 設定 せってい 설정";
            case "com.google.android.documentsui":
            case "com.android.documentsui":
            case "com.google.android.apps.nbu.files": return "files download 文件 下载 wenjian xiazai ファイル 파일 다운로드";
            case "com.google.android.contacts":
            case "com.android.contacts": return "contacts 通讯录 联系人 tongxunlu lianxiren 連絡先 れんらくさき 연락처";
            case "com.google.android.dialer":
            case "com.android.dialer": return "phone 电话 dianhua 電話 でんわ 전화";
            case "com.google.android.apps.messaging":
            case "com.android.mms": return "messages 信息 短信 xinxi duanxin メッセージ 메시지";
            case "org.bndroid.expansion": return "postcards postcard 明信片 mingxinpian 絵はがき 葉書 엽서";
            case "com.brouken.player": return "just player movie film video 视频 播放器 shipin bofangqi 動画 ビデオ 동영상 플레이어";
            case "com.artifex.mupdf.mini.app": return "pdf reader ebook 阅读器 电子书 yuedu dianzi shu リーダー 電子書籍 리더 전자책";
            case "com.maxistar.textpad": return "editor 文本编辑 记事本 jishiben テキスト 편집기";
            case "calculator":
            case "com.google.android.calculator":
            case "com.android.calculator":
            case "com.darkempire78.opencalculator": return "calculator 计算器 jisuanqi 電卓 でんたく 계산기";
            case "org.fossify.gallery": return "gallery photos 图库 相册 tuku xiangce ギャラリー 갤러리";
            case "com.google.android.apps.photos": return "photos 相册 照片 zhaopian xiangce フォト 사진";
            case "com.google.android.GoogleCamera":
            case "com.android.camera":
            case "com.android.camera2": return "camera 相机 xiangji カメラ 카메라";
            default: return "";
        }
    }
}
