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
    static final int RECENTS = 0, HOME = 1, CALCULATOR = 2, CALENDAR = 3, CLOCK = 4, TOOLS = 5, STYLE = 6, FINDER = 7;
    private static final String TAG = "bndroid-preview";
    private static final String[] KEYS = {"AC","±","%","÷", "7","8","9","×", "4","5","6","−",
            "1","2","3","+", "0",".","⌫","="};
    private static final int[] DOCK_X = {122, 280, 440, 598};
    private final TextPaint paint = new TextPaint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private final PreviewLanguage language;
    private SimpleDateFormat time, date, month;
    private final DeskIcons glyphs = new DeskIcons();
    private final Glass glass = new Glass();
    private final ControlGlyphs symbols = new ControlGlyphs();
    private WidgetFace widgets;
    private Bitmap frosted;
    private final RectF tile = new RectF(), appBox = new RectF();
    private final Path appMask = new Path();
    private final Paint rim = new Paint(Paint.ANTI_ALIAS_FLAG);
    private int monthShift;
    private long clockTick, start, elapsed, homeSecond;
    private boolean running;
    private String packageName, packageTitle;
    final DeskTools tools;
    final HomeStyle style;
    final DeskFinder finder;
    private final ToolArtwork art = new ToolArtwork();
    private final PocketMath calculator = new PocketMath();
    private ClipboardManager clipboard;
    private String title;
    private Bitmap icon, peerIcon;
    private int screen;
    private boolean copied, copyFailed;
    private long lastMinute;

    private final String peer, otherTitle;
    private String peerTitle;
    boolean peerAvailable;

    TaskHome(PreviewLanguage language, String peer, String peerTitle) {
        this.peer = peer;
        this.language = language;
        tools = new DeskTools(language,this::copy);
        style = new HomeStyle(language);
        finder = new DeskFinder(this,language);
        otherTitle = peerTitle;
        localize();
    }

    void localize() {
        widgets = new WidgetFace(language);
        peerTitle = label(peer, otherTitle);
        title = label(packageName, packageTitle);
        if (finding()) finder.refresh();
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
        packageName = activity.getPackageName();
        packageTitle = label;
        title = label(packageName, label);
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

    void writeIcon(java.nio.ByteBuffer buffer) { icon.copyPixelsToBuffer(buffer); }

    void readIcon(java.nio.ByteBuffer buffer) {
        if (peerIcon == null) peerIcon = Bitmap.createBitmap(128, 128, Bitmap.Config.ARGB_8888);
        peerIcon.copyPixelsFromBuffer(buffer);
    }

    String taskId(boolean other) { return other ? peer : packageName; }
    String taskLabel(boolean other) { return other ? peerTitle : title; }

    void appIcon(Canvas c, boolean other, int x, int y, int size) {
        float radius = size * 0.255f;
        appBox.set(x, y, x + size, y + size);
        Glass.shape(appMask, appBox, radius);
        c.save();
        c.translate(0, size*.038f);
        rim.setStyle(Paint.Style.FILL);
        rim.setColor(0x34030921);
        c.drawPath(appMask,rim);
        c.restore();
        c.save();
        c.clipPath(appMask);
        paint.setColor(Color.WHITE);
        c.drawColor(Color.WHITE);
        Bitmap source = other ? peerIcon : icon;
        if (source != null) c.drawBitmap(source, null, appBox, paint);
        else {
            c.translate(x, y);
            c.scale(size / 128f, size / 128f);
            drawEmblem(c, peer, peerTitle);
        }
        c.restore();
        rim.setColor(0x50ffffff);
        rim.setStrokeWidth(Math.max(1,size*.009f));
        rim.setStyle(Paint.Style.STROKE);
        c.drawPath(appMask,rim);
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
    boolean stale(boolean obscured) {
        if (!obscured && screen == TOOLS && tools.stale()) return true;
        if (!obscured && screen == CLOCK && clockTick != tick()) return true;
        if (!obscured && screen == HOME && homeSecond != android.os.SystemClock.elapsedRealtime()/1000) return true;
        return lastMinute != System.currentTimeMillis() / 60000;
    }
    private long tick() { return android.os.SystemClock.elapsedRealtime() / (running ? 100 : 1000); }
    String frameName() {
        switch (screen) {
            case HOME: return "HOME";
            case FINDER: return finder.keyboard() ? "FINDER" : "LIBRARY";
            case STYLE: return "STYLE";
            case TOOLS: return tools.page()==DeskTools.TIMER?"TIMER":tools.page()==DeskTools.WORLD?"WORLD":"CONVERT";
            case CALCULATOR: return "CALCULATOR";
            case CLOCK: return "CLOCK";
            case CALENDAR: return "CALENDAR";
            default: return "OVERVIEW";
        }
    }
    boolean reduced() { return style.appearance.reduced; }
    boolean finding() { return screen == FINDER; }
    void openFinder(boolean keyboard) {
        show(FINDER);
        finder.open(keyboard);
    }
    void destination(int page) {
        if (page>=QuickCenter.TOOL && page<QuickCenter.TOOL+4) tool(page-QuickCenter.TOOL);
        else if (page==QuickCenter.CALCULATOR) show(CALCULATOR);
        else if (page==QuickCenter.CLOCK) show(CLOCK);
        else if (page==QuickCenter.CALENDAR) show(CALENDAR);
        else show(RECENTS);
    }
    boolean onHome() { return screen==HOME; }
    boolean content() { return screen!=HOME && screen!=RECENTS; }
    void tool(int id) {
        if (id==ToolArtwork.STYLE) show(STYLE);
        else { tools.select(id); show(TOOLS); }
    }
    boolean recents() { return screen == RECENTS; }
    void show(int page) {
        if (finding() && page != FINDER) finder.close();
        screen = page;
        if (screen == CALENDAR) monthShift = 0;
        copied = copyFailed = false;
    }

    boolean shiftMonth(int dx, int dy) {
        if (screen != CALENDAR || Math.abs(dx) < 120 || Math.abs(dx) < Math.abs(dy)) return false;
        monthShift = Math.max(-1200, Math.min(1200, monthShift + (dx < 0 ? 1 : -1)));
        return true;
    }

    boolean back() {
        if (screen == HOME) return false;
        show(HOME);
        return true;
    }

    int tap(int x, int y) {
        if (finding()) return finder.tap(x,y);
        if (screen==STYLE) {
            if (y<840 || y<956 && x>548) show(HOME);
            else style.tap(x,y);
            return PhoneShell.CONSUME;
        }
        if (screen != HOME && x <= 166 && y >= 76 && y < 196) {
            show(HOME);
            return PhoneShell.CONSUME;
        }
        if (screen == HOME) {
            if (tools.active() && y < 76 && x >= 208 && x < 512) {
                Log.i(TAG,"PREVIEW_COUNTDOWN_RETURN");
                tool(DeskTools.TIMER);
                return PhoneShell.CONSUME;
            }
            if ((running || elapsed > 0) && y < 76 && x >= 236 && x < 484) {
                Log.i(TAG, "PREVIEW_LIVE_TIMER");
                show(CLOCK);
                return PhoneShell.CONSUME;
            }
            if (y >= 75 && y < 362) show(x < 360 ? CALENDAR : CLOCK);
            else if (y >= 377 && y <= 592) {
                for (int i = 0; i < 4; i++) if (Math.abs(x - DOCK_X[i]) < 78) {
                    if (i == 0) show(CALENDAR);
                    if (i == 1) show(CLOCK);
                    if (i == 2) return PhoneShell.WALL;
                    if (i == 3) return PhoneShell.LANGUAGE;
                }
            }
            if (y>=593 && y<812) for(int i=0;i<4;i++) {
                if (Math.abs(x-DOCK_X[i])<79) {
                    tool(i);
                    return PhoneShell.CONSUME;
                }
            }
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
            if (x >= 244 && x <= 476 && y >= 1200 && y <= 1312) openFinder(true);
        } else if (screen == TOOLS) {
            int old=tools.phase();
            tools.activate(tools.hit(x,y-200));
            if(old!=tools.phase()) Log.i(TAG,"PREVIEW_COUNTDOWN phase="+tools.phase());
        } else if (screen == CALENDAR) {
            if (y >= 281 && y <= 423) {
                if (x < 173 || x > 547) shiftMonth(x < 173 ? 160 : -160, 0);
                else monthShift = 0;
            }
            if (x >= 207 && x <= 513 && y >= 1160 && y <= 1300) monthShift = 0;
        } else if (screen == CLOCK) {
            if (y >= 1240 && y <= 1380) {
                if (x >= 64 && x < 349) {
                    long now = android.os.SystemClock.elapsedRealtime();
                    if (running) elapsed += now - start;
                    else start = now;
                    running = !running;
                } else if (x >= 371 && x <= 656) {
                    elapsed = 0;
                    start = android.os.SystemClock.elapsedRealtime();
                }
            }
        } else if (screen == CALCULATOR) {
            if (y >= 376 && y <= 491 && x > 430 && !calculator.failed()) {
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
        if (screen==TOOLS) {
            if (tools.page()==DeskTools.UNITS && (meta & 2)==0)
                tools.enter(PocketMath.key(scan,(meta & 1)!=0));
            return;
        }
        if (screen != CALCULATOR) return;
        if ((meta & 2) != 0) {
            if (!repeat && scan == 46 && !calculator.failed()) copyResult();
            return;
        }
        String key = PocketMath.key(scan, (meta & 1) != 0);
        if (key != null && (!repeat || "⌫".equals(key))) enter(key);
    }

    private void copyResult() {
        copied = copy(calculator.display());
        copyFailed = !copied;
        if (copied) Log.i(TAG, "PREVIEW_CALC_COPY verified=1");
    }

    private boolean copy(String value) {
        try {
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

    void status(Canvas c) { status(c, Color.WHITE); }

    void status(Canvas c, int ink) {
        clockShown();
        text(c, time.format(new Date()), 91, 54, 32, ink, true, 150);
        power(c, ink);
    }

    void power(Canvas c, int ink) {
        // The virtual device is externally powered. Do not invent a charge or radio signal.
        paint.setColor(ink);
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

    void wallpaper(Bitmap low) { frosted = low; }

    void panel(Canvas c, float l, float t, float r, float b, float radius, boolean light, int alpha) {
        tile.set(l,t,r,b);
        glass.panel(c, tile, radius, 2, frosted, 720,1600,0,0, light ? 0xffe4ecff : 0xff182349, alpha);
    }

    void dockGlass(Canvas c, boolean light) {
        panel(c, 22, 1349, 698, 1530, 74, light, light ? 131 : 57);
    }

    private void drawDock(Canvas c, Bitmap icons, boolean light, int downX, int downY) {
        dockGlass(c,light);
        for (int i = 0; i < 4; i++) {
            int x = DOCK_X[i];
            int size = downY >= 1340 && downY < 1545 && Math.abs(downX - x) < 74 ? 53 : 60;
            Rect dst = new Rect(x - size, 1439 - size, x + size, 1439 + size);
            box(c, 0x30101734, dst.left, dst.top + 5, dst.right, dst.bottom + 5, 28);
            paint.setColor(Color.WHITE);
            style.begin(c,x,1439,size);
            if (i == 0) {
                appIcon(c, false, dst.left, dst.top, size*2);
            } else {
                int start = 128 * (i == 1 ? 2 : i == 2 ? 4 : 3);
                c.drawBitmap(icons, new Rect(start, 0, start + 128, 128), dst, paint);
            }
            style.end(c);
        }
    }

    private int subpage(Canvas c, String heading, boolean light) {
        c.drawColor(light ? 0xf1eaf0fd : 0xe20a1531);
        int ink = light ? 0xff152449 : Color.WHITE;
        status(c, ink);
        box(c, light ? 0xafffffff : 0x30ffffff, 38, 90, 131, 183, 47);
        glyphs.chevron(c, 83, 137, 17, ink);
        text(c, heading, 360, 154, 40, ink, true, 430);
        return ink;
    }

    private void calendar(Canvas c, Date now, boolean light) {
        int ink = subpage(c, language.text("Calendar", "日历", "カレンダー", "캘린더"), light);
        Calendar day = Calendar.getInstance(language.locale);
        day.setTime(now);
        int today = monthShift == 0 ? day.get(Calendar.DAY_OF_MONTH) : 0;
        day.set(Calendar.DAY_OF_MONTH, 1);
        day.add(Calendar.MONTH, monthShift);
        int offset = (day.get(Calendar.DAY_OF_WEEK) - day.getFirstDayOfWeek() + 7) % 7;
        box(c, light ? 0xeaffffff : 0xcb243455, 42, 260, 678, 1090, 55);
        text(c, month.format(day.getTime()), 360, 367, 43, ink, true, 407);
        if (monthShift > -1200) glyphs.chevron(c, 111, 350, 15, ink);
        if (monthShift < 1200) glyphs.chevron(c, 609, 350, -15, ink);
        String[] weekdays = new java.text.DateFormatSymbols(language.locale).getShortWeekdays();
        for (int i = 0; i < 7; i++) {
            int n = (day.getFirstDayOfWeek()-1+i)%7+1;
            int accent = light ? 0xffae385d : 0xffffadbc;
            text(c, weekdays[n], 102+86*i, 467, 26, n == Calendar.SUNDAY || n == Calendar.SATURDAY
                    ? accent : light ? 0xff536887 : 0xffbdceef, false, 80);
        }
        int length = day.getActualMaximum(Calendar.DAY_OF_MONTH);
        for (int d = 1; d <= length; d++) {
            int cell = d - 1 + offset;
            int x = 102 + cell % 7 * 86, y = 549 + cell / 7 * 91;
            if (d == today) box(c, 0xff3078f9, x-35, y-35, x+35, y+35, 35);
            text(c, String.valueOf(d), x, y+12, 34, d == today ? Color.WHITE : ink, d == today, 72);
        }
        box(c, light ? Color.WHITE : 0xff293d63, 207, 1165, 513, 1283, 59);
        text(c, language.text("Today", "今天", "今日", "오늘"), 360, 1237, 36, ink, true, 285);
        text(c, date.format(now), 360, 1403, 31, ink, false, 644);
    }

    private void clock(Canvas c, Date now, boolean light) {
        int ink = subpage(c, language.text("Clock", "时钟", "時計", "시계"), light);
        clockTick = tick();
        box(c, 0x22081734, 114, 257, 606, 749, 246);
        box(c, Color.WHITE, 114, 244, 606, 736, 246);
        glyphs.dial(c, 360, 490, 244, now, true);
        text(c, time.format(now), 360, 838, 69, ink, false, 626);
        text(c, date.format(now), 360, 898, 32, ink, false, 642);
        text(c, language.text("Stopwatch", "秒表", "ストップウォッチ", "스톱워치"), 360, 1040, 33,
                light ? 0xff3d5375 : 0xffc3d9ff, true, 606);
        long tenths = stopwatch()/100;
        String counter = String.format(language.locale, "%02d:%02d.%d", tenths / 600, tenths / 10 % 60, tenths % 10);
        text(c, counter, 360, 1169, 96, ink, false, 650);
        box(c, running ? 0xffc52d4f : 0xff007e66, 64, 1240, 349, 1370, 65);
        text(c, running ? language.text("Pause", "暂停", "一時停止", "일시 정지") :
                language.text("Start", "开始", "開始", "시작"), 206, 1318, 36, Color.WHITE, true, 265);
        box(c, light ? Color.WHITE : 0xff293d63, 371, 1240, 656, 1370, 65);
        text(c, language.text("Reset", "复位", "リセット", "초기화"), 513, 1318, 36, ink, true, 265);
    }

    private long stopwatch() {
        return elapsed + (running ? android.os.SystemClock.elapsedRealtime() - start : 0);
    }

    private void liveStatus(Canvas c, boolean pressed) {
        homeSecond = android.os.SystemClock.elapsedRealtime()/1000;
        if (tools.active()) {
            int ink=tools.complete()?0xff57e38b:0xffffa32b;
            box(c,pressed?0xff26262b:0xff020204,209,12,511,73,31);
            symbols.draw(c,tools.complete()?ControlGlyphs.CHECK:tools.running()?ControlGlyphs.TIMER:
                    ControlGlyphs.PAUSE,256,41,35,ink);
            text(c,tools.readout(),384,54,32,ink,true,192);
            return;
        }
        if (!running && elapsed == 0) return;
        int fill = pressed ? 0xff212127 : 0xff020204;
        box(c,fill,248,11,472,73,31);
        int ink = running ? 0xffffa42a : 0xfff0f0f6;
        symbols.draw(c, running ? ControlGlyphs.TIMER : ControlGlyphs.PAUSE,289,42,37,ink);
        long seconds = stopwatch()/1000;
        text(c,String.format(language.locale,"%02d:%02d",seconds/60,seconds%60),
                380,54,32,ink,true,132);
    }

    private void widget(Canvas c, boolean clock, boolean down, Date now, boolean light) {
        int x = clock ? 520 : 200;
        c.save();
        if (down) c.scale(.955f,.955f,x,208);
        tile.set(x-125, 84, x+125,334);
        glass.panel(c,tile,54,2,frosted,720,1600,0,0,light ? 0xfff6f9ff : 0xff071331,light ? 207 : 123);
        c.translate(tile.left,tile.top);
        c.scale(250/160f,250/160f);
        widgets.draw(c,now,clock,light ? 0xff14141a : Color.WHITE,light ? 0xff5c6478 : 0xffced8fe,
                light ? 0xffd52a25 : 0xffff796c);
        c.restore();
    }

    void draw(Canvas c, Bitmap icons, boolean light, int downX, int downY) {
        if (finding()) {
            finder.draw(c,icons,light,downX,downY);
            return;
        }
        Date now = new Date();
        if (screen==TOOLS) {
            subpage(c,tools.title(tools.page()),light);
            c.save();
            c.translate(0,200);
            tools.draw(c,light,tools.hit(downX,downY-200));
            c.restore();
            return;
        }
        if (screen == CALCULATOR) {
            drawCalculator(c, light, button(downX, downY));
            return;
        }
        if (screen == CALENDAR) { calendar(c, now, light); return; }
        if (screen == CLOCK) { clock(c, now, light); return; }
        desktop(c,icons,light,downX,downY,screen==STYLE);
    }

    void desktop(Canvas c,Bitmap icons,boolean light,int downX,int downY,boolean custom) {
        Date now=new Date();
        status(c);
        liveStatus(c,downX >= 236 && downX < 484 && downY < 76);
        boolean press = downY >= 75 && downY < 362;
        widget(c, false, press && downX < 360, now, light);
        widget(c, true, press && downX >= 360, now, light);
        box(c, 0x8bffffff, 561,65,664,69,2);
        String[] labels = {language.text("Calendar","日历","カレンダー","캘린더"),
                language.text("Clock","时钟","時計","시계"),
                language.text("Wallpaper","壁纸","壁紙","배경화면"),
                language.text("Language","语言","言語","언어")};
        boolean large=style.appearance.large;
        int normal=large?132:115;
        for (int row=0;row<2;row++) for (int i=0;i<4;i++) {
            int x=DOCK_X[i], y=(large?476:457)+row*213;
            boolean down=screen==HOME && downY >= (row==0?377:593) && downY < (row==0?593:812)
                    && Math.abs(downX-x)<78 && !reduced();
            int side=down?normal-12:normal;
            String label=row==0?labels[i]:i==3?style.title():tools.title(i);
            if(style.appearance.style==Appearance.CLEAR) {
                int r=side/2;
                panel(c,x-r,y-r,x+r,y+r,r*.51f,false,52);
            }
            style.begin(c,x,y,side/2);
            if (row==0) glyphs.glyph(c,i,x,y,side,now,language,icons);
            else art.draw(c,i,x,y,side);
            style.end(c);
            if (!large) {
                paint.setShadowLayer(7,0,2,0xdf001238);
                text(c,label,x,y+101,26,Color.WHITE,true,151);
                paint.clearShadowLayer();
            }
        }
        if(custom) {
            panel(c,24,824,696,1534,82,light,light?218:193);
            style.draw(c,light);
            return;
        }
        if (peer != null && peerAvailable) {
            boolean down = downY >= 985 && downY <= 1157 && downX >= 97 && downX <= 623;
            panel(c,97,985,623,1157,56,light && !down,down ? 188 : light ? 194 : 132);
            appIcon(c, true, 131, 1017, 108);
            int ink = light && !down ? 0xff172646 : Color.WHITE;
            text(c, language.text("Switch to", "切换到", "切り替え", "앱 전환"), 393, 1054,
                    26, light && !down ? 0xff566985 : 0xffd1e2ff, false, 274);
            text(c, peerTitle, 393, 1106, 36, ink, true, 285);
            glyphs.chevron(c, 568, 1070, -14, ink);
        }
        boolean searchPressed = downX >= 244 && downX <= 476 && downY >= 1200 && downY <= 1312;
        int radius = language.index()==0 ? 94 : 80;
        panel(c,360-radius,1222,360+radius,1288,33,false,searchPressed ? 153 : 82);
        symbols.draw(c,ControlGlyphs.FIND,402-radius,1255,31,Color.WHITE);
        text(c,finder.label(),379,1264,26,Color.WHITE,true,2*radius-71);
        drawDock(c, icons, light, downX, downY);
    }
    private void drawCalculator(Canvas c, boolean light, int pressed) {
        int ink = subpage(c, language.text("Calculator", "计算器", "電卓", "계산기"), light);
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
