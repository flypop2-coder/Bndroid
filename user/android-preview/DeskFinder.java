package org.bndroid.preview;

import android.graphics.*;
import android.text.TextPaint;
import android.text.TextUtils;
import java.util.Arrays;
import java.util.Date;

/** On-device search restricted to the foreground session. Matching can
 * see display names and identifiers, never the contents of a parked task. */
final class DeskFinder {
    private static final int OTHER = 17;
    private static final int DISMISS = -2, CLEAR = -3, TYPE = -4, EMPTY = -5;

    private static final class Entry {
        final int action;
        final String title;
        final AppSearch matcher;
        Entry(int action, String title, String name) {
            this.action = action;
            this.title = title;
            this.matcher = new AppSearch(title, name);
        }
    }

    private final TaskHome home;
    private final PreviewLanguage language;
    private final FinderInput input;
    private final TextPaint paint = new TextPaint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private final Entry[] catalog = new Entry[12];
    private final ControlGlyphs symbols = new ControlGlyphs();
    private final DeskIcons icons = new DeskIcons();
    private final ToolArtwork tools = new ToolArtwork();
    private final Typeface medium = Typeface.create(Typeface.DEFAULT, 540, false);
    private final Typeface heavy = Typeface.create(Typeface.DEFAULT, 690, false);
    private int size;
    private long sorted;
    private boolean typed;

    DeskFinder(TaskHome home, PreviewLanguage language) {
        this.home = home;
        this.language = language;
        input = new FinderInput(language);
    }

    String label() { return language.text("Search", "搜索", "検索", "검색"); }
    boolean keyboard() { return input.visible(); }
    boolean handles(int y) { return input.handles(y); }

    void open(boolean search) {
        close();
        refresh();
        if (search) input.open();
    }

    void close() {
        size = 0;
        sorted = 0;
        typed = false;
        Arrays.fill(catalog, null);
        input.close();
    }

    private void add(int action, String title, String key) {
        if (title != null && key != null) catalog[size++] = new Entry(action, title, key);
    }

    void refresh() {
        size = 0;
        Arrays.fill(catalog, null);
        add(QuickCenter.APP, home.taskLabel(false), home.taskId(false));
        if (home.peerAvailable) add(OTHER, home.taskLabel(true), home.taskId(true));
        add(QuickCenter.CALENDAR, language.text("Calendar","日历","カレンダー","캘린더"), "calendar");
        add(QuickCenter.CLOCK, language.text("Clock","时钟","時計","시계"), "clock");
        add(QuickCenter.CALCULATOR, language.text("Calculator","计算器","電卓","계산기"), "calculator");
        add(QuickCenter.TOOL, home.tools.title(0), "timer");
        add(QuickCenter.TOOL+1, home.tools.title(1), "world");
        add(QuickCenter.TOOL+2, home.tools.title(2), "convert");
        add(QuickCenter.TOOL+3, home.style.title(), "customize");
        add(QuickCenter.WALL, language.text("Wallpaper","壁纸","壁紙","배경화면"), "wallpaper");
        add(QuickCenter.LANGUAGE, language.text("Language","语言","言語","언어"), "language");
        add(QuickCenter.RECENTS, language.text("Recents","最近使用","履歴","최근 앱"), "recent");
        rank();
    }

    private void rank() {
        String query = AppSearch.key(input.query());
        typed = !query.isEmpty();
        long scores = 0;
        for (int i = 0; i < size; i++)
            scores |= (long)(catalog[i].matcher.score(query) + 1) << (4*i);
        sorted = Handset.order(scores);
    }

    private int activate(int slot) {
        int index = Handset.findItem(sorted, slot, size);
        if (index < 0) return PhoneShell.CONSUME;
        int action = catalog[index].action;
        if (action == OTHER && !home.peerAvailable) return PhoneShell.CONSUME;
        home.show(TaskHome.HOME);
        switch (action) {
            case QuickCenter.APP: return PhoneShell.RESUME;
            case OTHER: return PhoneShell.SWITCH;
            case QuickCenter.WALL: return PhoneShell.WALL;
            case QuickCenter.LANGUAGE: return PhoneShell.LANGUAGE;
            default: home.destination(action); return PhoneShell.CONSUME;
        }
    }

    int tap(int x, int y) {
        int target = Handset.findHit(x,y,keyboard(),typed);
        switch (target) {
            case CLEAR: input.clear(); input.open(); rank(); break;
            case TYPE: input.open(); break;
            case DISMISS: home.show(TaskHome.HOME); break;
            case EMPTY:
                if (keyboard()) input.hide(); else home.show(TaskHome.HOME);
                break;
            default: return activate(target);
        }
        return PhoneShell.CONSUME;
    }

    private int result(boolean enter) {
        rank();
        return enter && typed ? activate(0) : PhoneShell.CONSUME;
    }

    int touch(int action, int x, int y) { return result(input.touch(action,x,y)); }
    int key(int scan, int meta, boolean repeat) { return result(input.key(scan,meta,repeat)); }

    private void text(Canvas c, String text, int x, int y, int px, int color, int width,
                      Paint.Align align, Typeface font) {
        paint.setColor(color);
        paint.setTextAlign(align);
        paint.setTextSize(px);
        paint.setTypeface(font);
        c.drawText(TextUtils.ellipsize(text, paint, width, TextUtils.TruncateAt.END).toString(), x,y,paint);
    }

    private void icon(Canvas c, Bitmap atlas, Date now, int id, int x, int y, int side) {
        if (id == QuickCenter.APP || id == OTHER) {
            home.appIcon(c, id == OTHER, x-side/2, y-side/2, side);
        } else if (id >= QuickCenter.TOOL && id < QuickCenter.TOOL+4) {
            tools.draw(c, id-QuickCenter.TOOL, x,y,side);
        } else if (id == QuickCenter.CALCULATOR || id == QuickCenter.RECENTS) {
            int src = id == QuickCenter.CALCULATOR ? 256 : 512, r = side/2;
            paint.setColor(Color.WHITE);
            c.drawBitmap(atlas, new Rect(src,0,src+128,128), new Rect(x-r,y-r,x+r,y+r), paint);
        } else {
            int glyph = id == QuickCenter.CALENDAR ? 0 : id == QuickCenter.CLOCK ? 1 : id == QuickCenter.WALL ? 2 : 3;
            icons.glyph(c, glyph,x,y,side,now,language,atlas);
        }
    }

    private void field(Canvas c, boolean light, int ink, int muted) {
        int y = keyboard() ? 919 : 1384;
        home.panel(c, 39,y-44,681,y+44,44, light, light ? 206 : 179);
        symbols.draw(c,ControlGlyphs.FIND,92,y,42,muted);
        String raw = input.query();
        boolean blank = raw.isEmpty();
        paint.setTypeface(medium);
        paint.setTextSize(34);
        paint.setTextAlign(Paint.Align.LEFT);
        paint.setColor(blank ? muted : ink);
        String visible = TextUtils.ellipsize(blank ? label() : raw,paint,457,TextUtils.TruncateAt.START).toString();
        c.drawText(visible,131,y+12,paint);
        if (keyboard()) {
            float x = 129 + (blank ? 0 : paint.measureText(visible)+5);
            paint.setColor(light ? 0xff0075f8 : 0xff64c4ff);
            c.drawRoundRect(x,y-23,x+4,y+23,2,2,paint);
        }
        if (typed) {
            paint.setColor(muted);
            c.drawCircle(628,y,21,paint);
            symbols.draw(c,ControlGlyphs.CLOSE,628,y,25,light ? Color.WHITE : 0xff182552);
        }
    }

    void draw(Canvas c, Bitmap atlas, boolean light, int downX, int downY) {
        Date now = new Date();
        int ink = light ? 0xff121526 : Color.WHITE;
        int muted = light ? 0xff47546b : 0xffc5d5ee;
        int hit = Handset.findHit(downX,downY,keyboard(),typed);
        c.drawColor(light ? 0x90dbe9fc : 0x80071122);
        home.status(c,ink);
        String heading = keyboard() || typed ? label()
                : language.text("App Library","App 资源库","Appライブラリ","앱 보관함");
        text(c, heading, 59,164,57,ink,490,Paint.Align.LEFT,heavy);
        home.panel(c,581,98,659,176,39,light, hit == DISMISS ? 237 : 142);
        symbols.draw(c,ControlGlyphs.CLOSE,620,137,41,ink);
        int count = 0;
        while (count < (typed ? 5 : 12) && Handset.findItem(sorted,count,size) >= 0) count++;
        if (typed && count == 0) {
            symbols.draw(c,ControlGlyphs.FIND,360,436,102,muted);
            text(c,language.text("No Results","没有找到结果","結果がありません","결과 없음"),
                    360,562,39,ink,592,Paint.Align.CENTER,heavy);
        }
        if (typed && count > 0) home.panel(c,30,211,690,211+count*128,49,light,light ? 166 : 140);
        for (int i = 0; i < count; i++) {
            Entry e = catalog[Handset.findItem(sorted,i,size)];
            int point = Handset.findPoint(i,typed);
            int x = point & 65535, y = point >> 16;
            boolean pressed = hit == i && !home.reduced();
            if (typed) {
                if (pressed) {
                    paint.setColor(0x287891d8);
                    c.drawRoundRect(42,y-57,678,y+57,41,41,paint);
                }
                icon(c,atlas,now,e.action,109,y,pressed ? 78 : 86);
                text(c,e.title,183,y+13,35,ink,391,Paint.Align.LEFT,medium);
                icons.chevron(c,628,y,-11,muted);
                if (i+1 < count) {
                    paint.setColor(light ? 0x2950586f : 0x34d9e6ff);
                    c.drawRect(182,y+63,659,y+65,paint);
                }
            } else {
                home.style.begin(c,x,y,52);
                icon(c,atlas,now,e.action,x,y,pressed ? 96 : 106);
                home.style.end(c);
                text(c,e.title,x,y+94,26,ink,155,Paint.Align.CENTER,medium);
            }
        }
        field(c,light,ink,muted);
        input.draw(c);
    }
}
