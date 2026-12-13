package org.bndroid.preview;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.graphics.*;
import android.graphics.drawable.Drawable;
import android.text.TextPaint;
import android.text.TextUtils;
import android.util.Log;

import java.text.SimpleDateFormat;
import java.util.Calendar;
import java.util.Date;

/** Session launcher for resident tasks and local desk tools. */
final class TaskHome {
    static final int RECENTS = 0, HOME = 1, CALCULATOR = 2;
    private static final String TAG = "bndroid-preview";
    private static final String[] KEYS = {"AC","±","%","÷", "7","8","9","×", "4","5","6","−",
            "1","2","3","+", "0",".","⌫","="};
    private static final int[] DOCK_X = {122, 280, 440, 598};
    private final TextPaint paint = new TextPaint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private final PreviewLanguage language;
    private final SimpleDateFormat time, date, month;
    private final PocketMath calculator = new PocketMath();
    private ClipboardManager clipboard;
    private String title;
    private Bitmap icon;
    private int screen;
    private boolean copied, copyFailed;
    private long lastMinute;

    private final String peer, peerTitle;
    boolean peerAvailable;

    TaskHome(PreviewLanguage language, String peer, String peerTitle) {
        this.peer = peer;
        this.language = language;
        this.peerTitle = label(peer, peerTitle);
        time = new SimpleDateFormat("HH:mm", language.locale);
        date = new SimpleDateFormat(language.text("EEEE, MMMM d", "M月d日  EEEE",
                "M月d日  EEEE", "M월 d일 EEEE"), language.locale);
        month = new SimpleDateFormat(language.text("MMMM yyyy", "yyyy年 M月", "yyyy年 M月", "yyyy년 M월"),
                language.locale);
    }

    String label(String name, String fallback) {
        if ("org.bndroid.counter".equals(name)) return language.text("Counter", "计数器", "カウンター", "카운터");
        if ("org.bndroid.notes".equals(name)) return language.text("Notes", "随手记", "メモ", "메모");
        return fallback;
    }

    void bind(Activity activity, String label) {
        title = label;
        if (clipboard == null) clipboard = activity.getApplicationContext().getSystemService(ClipboardManager.class);
        if (icon != null) return;
        icon = Bitmap.createBitmap(128, 128, Bitmap.Config.ARGB_8888);
        Canvas c = new Canvas(icon);
        int resource = activity.getApplicationInfo().icon;
        if (resource != 0) {
            try {
                Drawable drawable = activity.getResources().getDrawable(resource, activity.getTheme()).mutate();
                drawable.setBounds(0, 0, 128, 128);
                drawable.draw(c);
                return;
            } catch (RuntimeException ignored) { /* no supported software drawable in this install */ }
        }
        drawEmblem(c, activity.getPackageName(), title);
    }

    private void drawEmblem(Canvas c, String name, String label) {
        if ("org.bndroid.notes".equals(name)) {
            box(c, 0xffffffff, 0, 0, 128, 128, 0);
            paint.setShader(new LinearGradient(0, 0, 0, 47, 0xffffdf71, 0xffffb329, Shader.TileMode.CLAMP));
            box(c, Color.WHITE, 0, 0, 128, 44, 0);
            paint.setShader(null);
            for (int y = 63; y <= 105; y += 21) box(c, 0xffd5d9e2, 14, y, 114, y + 3, 1);
            box(c, 0xfff6afb0, 31, 44, 33, 128, 0);
        } else if ("org.bndroid.counter".equals(name)) {
            paint.setShader(new LinearGradient(20, 0, 100, 128, 0xff34ddbc, 0xff00635e, Shader.TileMode.CLAMP));
            box(c, Color.WHITE, 0, 0, 128, 128, 0);
            paint.setShader(null);
            box(c, 0x33003239, 17, 23, 111, 113, 22);
            box(c, 0xfff6fffc, 17, 18, 111, 108, 22);
            box(c, 0xffd2eee6, 17, 61, 111, 65, 1);
            text(c, "1", 57, 89, 75, 0xff00554e, true, 68);
            box(c, 0xffffb436, 84, 8, 121, 45, 18);
            box(c, Color.WHITE, 91, 24, 114, 29, 2);
            box(c, Color.WHITE, 100, 15, 105, 38, 2);
        } else {
            paint.setShader(new LinearGradient(0, 0, 80, 128, 0xff6dddff, 0xff2651cd, Shader.TileMode.CLAMP));
            box(c, Color.WHITE, 0, 0, 128, 128, 0);
            paint.setShader(null);
            String initial = label.isEmpty() ? "A" : label.substring(0, label.offsetByCodePoints(0, 1));
            text(c, initial, 64, 88, 73, Color.WHITE, true, 105);
        }
    }

    void clockShown() { lastMinute = System.currentTimeMillis() / 60000; }
    boolean stale() { return lastMinute != System.currentTimeMillis() / 60000; }
    String frameName() { return screen == HOME ? "HOME" : screen == CALCULATOR ? "CALCULATOR" : "OVERVIEW"; }
    boolean recents() { return screen == RECENTS; }
    void show(int page) { screen = page; copied = copyFailed = false; }

    boolean back() {
        if (screen == HOME) return false;
        show(HOME);
        return true;
    }

    int tap(int x, int y) {
        if (screen == HOME) {
            if (peer != null && peerAvailable && x >= 97 && x <= 623 && y >= 985 && y <= 1157)
                return PhoneShell.SWITCH;
            if (y >= 1340 && y < 1545) {
                for (int i = 0; i < 4; i++) if (Math.abs(x - DOCK_X[i]) < 74) {
                    if (i == 0) return PhoneShell.RESUME;
                    if (i == 1) show(CALCULATOR);
                    if (i == 2) show(RECENTS);
                    if (i == 3) return PhoneShell.SHADE;
                }
            }
            if (x >= 194 && x <= 526 && y >= 1200 && y <= 1312) return PhoneShell.RESUME;
        } else if (screen == CALCULATOR) {
            if (y >= 76 && y < 196 && x <= 166) show(HOME);
            else if (y >= 376 && y <= 491 && x > 430 && !calculator.failed()) {
                copyResult();
            } else {
                int index = button(x, y);
                if (index >= 0) enter(KEYS[index]);
            }
        }
        return PhoneShell.CONSUME;
    }

    private void enter(String key) {
        copied = copyFailed = false;
        calculator.press(key);
    }

    void key(int scan, int meta, boolean repeat) {
        if (screen != CALCULATOR) return;
        if ((meta & 2) != 0) {
            if (!repeat && scan == 46 && !calculator.failed()) copyResult();
            return;
        }
        String key = PocketMath.key(scan, (meta & 1) != 0);
        if (key != null && (!repeat || "⌫".equals(key))) enter(key);
    }

    private void copyResult() {
        copied = copy();
        copyFailed = !copied;
        if (copied) Log.i(TAG, "PREVIEW_CALC_COPY verified=1");
    }

    private boolean copy() {
        try {
            String value = calculator.display();
            clipboard.setPrimaryClip(ClipData.newPlainText("", value));
            ClipData read = clipboard.getPrimaryClip();
            return read != null && read.getItemCount() == 1 && value.contentEquals(read.getItemAt(0).getText());
        } catch (RuntimeException denied) {
            return false;
        }
    }

    private static int button(int x, int y) {
        if (x < 39 || x >= 681 || y < 504 || y >= 1484) return -1;
        int col = (x - 39) / 161, row = (y - 504) / 196;
        if (Math.abs(119 + 161 * col - x) > 75 || Math.abs(602 + 196 * row - y) > 89) return -1;
        return row * 4 + col;
    }

    private void box(Canvas c, int color, float l, float t, float r, float b, float radius) {
        paint.setStyle(Paint.Style.FILL);
        paint.setColor(color);
        c.drawRoundRect(l, t, r, b, radius, radius, paint);
    }

    private void text(Canvas c, String value, int x, int baseline, int size, int color, boolean bold, int width) {
        paint.setStyle(Paint.Style.FILL);
        paint.setTextAlign(Paint.Align.CENTER);
        paint.setTypeface(bold ? Typeface.DEFAULT_BOLD : Typeface.DEFAULT);
        paint.setTextSize(size);
        paint.setColor(color);
        c.drawText(TextUtils.ellipsize(value, paint, width, TextUtils.TruncateAt.END).toString(), x, baseline, paint);
    }

    void status(Canvas c) {
        clockShown();
        if (screen != HOME) text(c, time.format(new Date()), 91, 54, 32, Color.WHITE, true, 150);
        // The virtual device is externally powered. Do not invent a charge or radio signal.
        paint.setColor(Color.WHITE);
        paint.setStyle(Paint.Style.STROKE);
        paint.setStrokeWidth(3);
        paint.setStrokeCap(Paint.Cap.ROUND);
        c.drawRoundRect(610, 29, 660, 54, 7, 7, paint);
        c.drawLine(665, 37, 665, 46, paint);
        paint.setStyle(Paint.Style.FILL);
        Path bolt = new Path();
        bolt.moveTo(639, 30); bolt.lineTo(625, 43); bolt.lineTo(634, 43);
        bolt.lineTo(631, 54); bolt.lineTo(646, 39); bolt.lineTo(637, 39); bolt.close();
        c.drawPath(bolt, paint);
    }

    private void drawDock(Canvas c, Bitmap icons, boolean light, int downX, int downY) {
        box(c, 0x36060e25, 29, 1346, 691, 1548, 64);
        box(c, 0x66ffffff, 24, 1338, 696, 1540, 65);
        box(c, light ? 0xe8f3f6ff : 0xc0222c4b, 26, 1340, 694, 1538, 63);
        String[] names = {title, language.text("Calculator","计算器","電卓","계산기"),
                language.text("Recents","最近使用","履歴","최근 앱"),
                language.text("Controls","控制中心","コントロール","제어 센터")};
        for (int i = 0; i < 4; i++) {
            int x = DOCK_X[i];
            int size = downY >= 1340 && downY < 1545 && Math.abs(downX - x) < 74 ? 50 : 56;
            Rect dst = new Rect(x - size, 1418 - size, x + size, 1418 + size);
            box(c, 0x30101734, dst.left, dst.top + 5, dst.right, dst.bottom + 5, 28);
            paint.setColor(Color.WHITE);
            if (i == 0) {
                c.save();
                Path mask = new Path();
                mask.addRoundRect(new RectF(dst), 28, 28, Path.Direction.CW);
                c.clipPath(mask);
                c.drawColor(Color.WHITE);
                c.drawBitmap(icon, null, dst, paint);
                c.restore();
            } else {
                int start = 128 * (i == 1 ? 2 : i == 2 ? 4 : 3);
                c.drawBitmap(icons, new Rect(start, 0, start + 128, 128), dst, paint);
            }
            text(c, names[i], x, 1514, 23, light ? 0xff202944 : Color.WHITE, false, 148);
        }
    }

    private void calendar(Canvas c, Date now, boolean light) {
        Calendar day = Calendar.getInstance(language.locale);
        day.setTime(now);
        int today = day.get(Calendar.DAY_OF_MONTH);
        day.set(Calendar.DAY_OF_MONTH, 1);
        int offset = (day.get(Calendar.DAY_OF_WEEK) - day.getFirstDayOfWeek() + 7) % 7;
        int ink = light ? 0xff12204a : Color.WHITE;
        box(c, 0x38041132, 49, 405, 671, 875, 50);
        box(c, 0x58ffffff, 49, 395, 671, 865, 50);
        box(c, light ? 0xeff4f8ff : 0xd218264e, 51, 397, 669, 863, 48);
        text(c, month.format(now), 360, 464, 38, ink, true, 545);
        String[] weekdays = new java.text.DateFormatSymbols(language.locale).getShortWeekdays();
        for (int i = 0; i < 7; i++)
            text(c, weekdays[(day.getFirstDayOfWeek()-1+i)%7+1], 120+80*i, 526, 24,
                    light ? 0xff4d6188 : 0xffc5d8ff, false, 76);
        int length = day.getActualMaximum(Calendar.DAY_OF_MONTH);
        for (int d = 1; d <= length; d++) {
            int cell = d - 1 + offset;
            int x = 120 + cell % 7 * 80, y = 568 + cell / 7 * 49;
            if (d == today) {
                paint.setColor(0xff297bff);
                c.drawCircle(x, y, 24, paint);
            }
            text(c, String.valueOf(d), x, y+10, 28, d == today ? Color.WHITE : ink, d == today, 68);
        }
    }

    void draw(Canvas c, Bitmap icons, boolean light, int downX, int downY) {
        if (screen == CALCULATOR) {
            drawCalculator(c, light, button(downX, downY));
            return;
        }
        Date now = new Date();
        status(c);
        text(c, time.format(now), 360, 246, 126, Color.WHITE, true, 604);
        text(c, date.format(now), 360, 315, 36, Color.WHITE, false, 650);
        calendar(c, now, light);
        if (peer != null && peerAvailable) {
            boolean down = downY >= 985 && downY <= 1157 && downX >= 97 && downX <= 623;
            box(c, 0x66ffffff, 97, 985, 623, 1157, 54);
            box(c, down ? 0xd43b527a : 0xb618294b, 99, 987, 621, 1155, 52);
            c.save();
            c.translate(134, 1017);
            c.scale(108f / 128, 108f / 128);
            Path mask = new Path();
            mask.addRoundRect(new RectF(0, 0, 128, 128), 31, 31, Path.Direction.CW);
            c.clipPath(mask);
            drawEmblem(c, peer, peerTitle);
            c.restore();
            text(c, language.text("Switch to", "切换到", "切り替え", "앱 전환"), 423, 1058,
                    26, 0xcfffffff, false, 307);
            text(c, peerTitle, 423, 1104, 36, Color.WHITE, true, 318);
        }
        box(c, 0x5affffff, 186, 1208, 534, 1298, 45);
        box(c, 0xac142040, 188, 1210, 532, 1296, 43);
        text(c, language.text("Resume","继续","再開","이어하기") + "  ·  " + title, 360, 1264, 28,
                Color.WHITE, true, 300);
        drawDock(c, icons, light, downX, downY);
    }

    private void drawCalculator(Canvas c, boolean light, int pressed) {
        c.drawColor(light ? 0xe1dbe7ff : 0xde0b1531);
        int ink = light ? 0xff122044 : Color.WHITE;
        status(c);
        box(c, 0x52ffffff, 38, 90, 131, 183, 47);
        paint.setStyle(Paint.Style.STROKE);
        paint.setStrokeWidth(6);
        paint.setStrokeJoin(Paint.Join.ROUND);
        paint.setColor(ink);
        Path chevron = new Path();
        chevron.moveTo(91, 120); chevron.lineTo(75, 137); chevron.lineTo(91, 154);
        c.drawPath(chevron, paint);
        text(c, language.text("Calculator", "计算器", "電卓", "계산기"), 360, 154, 40, ink, true, 430);
        text(c, calculator.expression(), 360, 246, 38, light ? 0xff496384 : 0xffc4d3f2, false, 608);
        String display = calculator.failed() ? language.text("Error", "错误", "エラー", "오류") : calculator.display();
        text(c, display, 360, 362, Math.min(100, 980 / Math.max(1, display.length())), ink, true, 652);
        if (!calculator.failed()) {
            box(c, copied ? 0xff018164 : light ? 0x99ffffff : 0x443f639d, 446, 394, 667, 472, 39);
            text(c, copied ? language.text("Copied","已复制","コピー済み","복사됨") :
                    copyFailed ? language.text("Retry","重试","再試行","다시 시도") :
                    language.text("Copy","复制","コピー","복사"), 556, 444, 29, copied ? Color.WHITE : ink, true, 202);
        }
        for (int i = 0; i < KEYS.length; ++i) {
            int x = 119 + i % 4 * 161, y = 602 + i / 4 * 196;
            String label = KEYS[i];
            boolean operator = i % 4 == 3;
            int color = operator ? 0xffffa139 : i < 3 ? (light ? 0xffb3c6ea : 0xff5c6b8a)
                    : (light ? 0xe6ffffff : 0xda2c3a5d);
            boolean selected = operator && label.equals(calculator.operation());
            if (selected) color = Color.WHITE;
            box(c, color, x-73, y-83, x+73, y+83, 55);
            if (i == pressed) box(c, 0x55aecaff, x-73, y-83, x+73, y+83, 55);
            text(c, label, x, y+19, i == 0 ? 43 : 57, selected ? 0xffb45300 : operator ? 0xff321d01 : ink,
                    true, 146);
        }
    }
}
