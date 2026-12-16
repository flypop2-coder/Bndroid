package org.bndroid.preview;

import android.graphics.*;
import android.os.SystemClock;
import android.text.TextPaint;
import android.text.TextUtils;
import java.math.BigDecimal;
import java.math.MathContext;
import java.math.RoundingMode;
import java.text.SimpleDateFormat;
import java.util.ArrayList;
import java.util.Date;
import java.util.TimeZone;

/**
 * A draw adapter for the Rust handset tools. One list of visible controls
 * drives touch hit tests in Preview and native accessibility buttons in Home.
 * Coordinates occupy the 720 × 1340 area below the title bar.
 */
final class DeskTools {
    static final int TIMER = 0, WORLD = 1, UNITS = 2;
    private static final int TOGGLE = 20, CANCEL = 21, PRESET = 30, ADJUST = 40,
            PREVIOUS = 60, NEXT = 61, SWAP = 62, COPY = 63, KEY = 70, ZONE = 100;
    private static final int IDLE = 0, RUNNING = 1, PAUSED = 2, COMPLETE = 3;
    private static final int ORANGE = 0xffff9819, GREEN = 0xff34c759;
    private static final String[] KEYS = {"1","2","3","4","5","6","7","8","9","±","0",".","AC","⌫"};
    private static final String[][] UNITS_LIST = {{"km","mi"},{"m","ft"},{"cm","in"},{"kg","lb"},
            {"°C","°F"},{"L","gal US"},{"km/h","m/s"},{"m²","ft²"},{"h","min"},{"GB","GiB"}};
    private static final String[] ZONES = {"Asia/Shanghai","Asia/Tokyo","Asia/Seoul","Europe/London",
            "Europe/Paris","America/New_York","America/Los_Angeles","Australia/Sydney"};
    private static final String[][] CITIES = {
            {"Shanghai","上海","上海","상하이"}, {"Tokyo","东京","東京","도쿄"}, {"Seoul","首尔","ソウル","서울"},
            {"London","伦敦","ロンドン","런던"}, {"Paris","巴黎","パリ","파리"}, {"New York","纽约","ニューヨーク","뉴욕"},
            {"Los Angeles","洛杉矶","ロサンゼルス","로스앤젤레스"}, {"Sydney","悉尼","シドニー","시드니"}};
    private static final int[] STEP = {3,2,1,-3,-2,-1};
    interface Clipboard { boolean copy(String value); }
    static final class Control {
        final Rect bounds = new Rect();
        int id;
        String label;
        boolean selected;
    }
    private final ArrayList<Control> slots = new ArrayList<>();
    private final PreviewLanguage language;
    private final TextPaint pen = new TextPaint(Paint.ANTI_ALIAS_FLAG | Paint.DITHER_FLAG);
    private final Typeface medium = Typeface.create(Typeface.DEFAULT, 530, false);
    private final Typeface bold = Typeface.create(Typeface.DEFAULT, 655, false);
    private final RectF ring = new RectF(155,165,565,575);
    private final TimeZone[] zones = new TimeZone[ZONES.length];
    private final Clipboard clipboard;
    private int page, used, ink, secondary, tile, surface, tint, pressed;
    private long duration = 300_000, mark, drawn = -1;
    private String input = "0";
    private int pair, copyState, city;
    private boolean reverse, light;

    DeskTools(PreviewLanguage language, Clipboard clipboard) {
        this.language = language;
        this.clipboard = clipboard;
        for (int i=0;i<zones.length;i++) zones[i] = TimeZone.getTimeZone(ZONES[i]);
    }

    int count() { return used; }
    Control control(int index) { return slots.get(index); }
    int page() { return page; }
    void select(int value) { page = value; copyState = used = 0; drawn = -1; }
    boolean active() { return mark != 0; }
    boolean running() { return phase() == RUNNING; }
    boolean complete() { return phase() == COMPLETE; }
    int phase() { return Handset.phase(duration,mark,SystemClock.elapsedRealtime()); }
    long remaining() { return Handset.remaining(duration,mark,SystemClock.elapsedRealtime()); }
    float fraction() { return complete() ? 1 : remaining()/(float)duration; }
    long tick() {
        if (page == WORLD) return System.currentTimeMillis()/1000;
        return page == TIMER ? (remaining()+999)/1000 : 0;
    }
    boolean stale() { return tick() != drawn; }

    String title(int which) {
        switch (which) {
            case TIMER: return t("Timer","计时器","タイマー","타이머");
            case WORLD: return t("World Clock","世界时钟","世界時計","세계 시계");
            default: return t("Convert","换算","単位換算","단위 변환");
        }
    }
    String readout() {
        long seconds=(remaining()+999)/1000;
        if (seconds >= 3600) return String.format(language.locale,"%d:%02d:%02d", seconds/3600,seconds/60%60,seconds%60);
        return String.format(language.locale,"%02d:%02d",seconds/60,seconds%60);
    }

    private String t(String en, String zh, String ja, String ko) { return language.text(en,zh,ja,ko); }
    private void area(int id, String label, int x, int y, int w, int h, boolean selected) {
        if (slots.size() == used) slots.add(new Control());
        Control item = slots.get(used++);
        item.id = id; item.label = label; item.selected = selected;
        item.bounds.set(x-w/2, y-h/2, x+w/2, y+h/2);
    }
    int hit(int x, int y) {
        for (int i=0;i<used;i++) if (slots.get(i).bounds.contains(x,y)) return slots.get(i).id;
        return -1;
    }
    void toggle() { mark=Handset.toggle(duration,mark,SystemClock.elapsedRealtime()); }
    void activate(int id) {
        if (id<0) return;
        if (id<=UNITS) { select(id); return; }
        if (page==TIMER) {
            if (id==TOGGLE) toggle();
            else if (id==CANCEL) { if (phase()==IDLE) duration=300_000; mark=0; }
            else if (id>=PRESET && id<PRESET+6) {
                duration=Handset.adjust(duration,10+id-PRESET);
                mark=0;
            } else if (id>=ADJUST && id<ADJUST+STEP.length && phase()==IDLE)
                duration=Handset.adjust(duration,STEP[id-ADJUST]);
        } else if (page==WORLD && id>=ZONE && id<ZONE+zones.length) {
            city=id-ZONE;
        } else if (page==UNITS) {
            copyState=0;
            if (id==PREVIOUS || id==NEXT) {
                pair=(pair+(id==NEXT ? 1 : UNITS_LIST.length-1))%UNITS_LIST.length;
                reverse=false;
            } else if (id==SWAP) reverse=!reverse;
            else if (id==COPY) copyState=clipboard.copy(converted()) ? 1 : -1;
            else if (id>=KEY && id<KEY+KEYS.length) enter(KEYS[id-KEY]);
        }
    }
    void enter(String key) {
        if (key==null || page!=UNITS) return;
        copyState=0;
        if ("AC".equals(key)) input="0";
        else if ("±".equals(key) || "−".equals(key)) input=input.startsWith("-") ? input.substring(1) : "-"+input;
        else if ("⌫".equals(key)) {
            input=input.substring(0,input.length()-1);
            if (input.isEmpty() || input.equals("-")) input="0";
        } else if (".".equals(key)) {
            if (!input.contains(".")) input+=".";
        } else if (key.length()==1 && "0123456789".contains(key)) {
            if (input.equals("0") || input.equals("-0")) input=input.substring(0,input.length()-1)+key;
            else if (input.replace(".","").replace("-","").length()<11) input+=key;
        }
    }
    private String converted() {
        double value=Handset.convert(pair,reverse,Double.parseDouble(input));
        if (Math.abs(value)<1e-13) return "0";
        return BigDecimal.valueOf(value).round(new MathContext(10,RoundingMode.HALF_UP)).stripTrailingZeros().toPlainString();
    }

    private void shape(Canvas c,int cx,int cy,int w,int h,int radius,int color) {
        pen.setStyle(Paint.Style.FILL);
        pen.setColor(color);
        c.drawRoundRect(cx-w*.5f,cy-h*.5f,cx+w*.5f,cy+h*.5f,radius,radius,pen);
    }
    private void text(Canvas c,String label,int x,int cy,int size,int color,boolean strong,int width) {
        pen.setStyle(Paint.Style.FILL); pen.setColor(color);
        pen.setTypeface(strong?bold:medium); pen.setTextSize(size);
        pen.setTextAlign(Paint.Align.CENTER);
        float span=pen.measureText(label);
        if (span>width) pen.setTextSize(Math.max(22, size*width/span));
        c.drawText(TextUtils.ellipsize(label,pen,width,TextUtils.TruncateAt.END).toString(),
                x,cy-(pen.ascent()+pen.descent())*.5f,pen);
    }
    private void button(Canvas c,int id,String label,int x,int y,int w,int h,int color,int foreground,int size) {
        boolean down=pressed==id;
        shape(c,x,y,w-(down?8:0),h-(down?6:0),h/2,color);
        text(c,label,x,y,down?size-2:size,foreground,true,w-20);
        area(id,label,x,y,w,h,false);
    }
    void draw(Canvas c,boolean light,int pressed) {
        this.light=light; this.pressed=pressed;
        ink=light ? 0xff14151a : Color.WHITE;
        secondary=light ? 0xff515462 : 0xffc2c5d1;
        tile=light ? 0xafffffff : 0x21ffffff;
        surface=light ? 0x21a6b2cb : 0x17ffffff;
        tint=light ? 0xff095acf : 0xff61b9ff;
        used=0; drawn=tick();
        shape(c,360,57,640,98,49,surface);
        for (int i=0;i<3;i++) {
            int x=150+210*i;
            if (i==page) shape(c,x,57,213,83,42,light?Color.WHITE:0x43ffffff);
            text(c,title(i),x,57,29,ink,i==page,193);
            area(i,title(i),x,57,210,98,i==page);
        }
        if (page==TIMER) timer(c);
        if (page==WORLD) world(c);
        if (page==UNITS) converter(c);
    }

    private void timer(Canvas c) {
        int state=phase();
        int color=light?0xffbb5300:ORANGE;
        if (state==IDLE) {
            String[] names={t("hours","时","時間","시간"),t("min","分","分","분"),t("sec","秒","秒","초")};
            long[] values={duration/3600000,duration/60000%60,duration/1000%60};
            shape(c,360,362,636,408,73,tile);
            for (int i=0;i<3;i++) {
                int x=158+202*i;
                for (int row=0;row<2;row++) {
                    int y=230+265*row, id=ADJUST+row*3+i;
                    shape(c,x,y,154,97,48,pressed==id?tile:surface);
                    text(c,row==0?"+":"−",x,y-2,51,ink,false,125);
                    area(id,(row==0?"+1 ":"−1 ")+names[i],x,y,184,112,false);
                }
                text(c,String.format(language.locale,"%02d",values[i]),x,335,87,ink,false,178);
                text(c,names[i],x,414,30,secondary,false,176);
                if(i!=2) text(c,":",x+101,329,55,secondary,true,36);
            }
        } else {
            pen.setStyle(Paint.Style.STROKE);
            pen.setStrokeWidth(14); pen.setStrokeCap(Paint.Cap.ROUND);
            pen.setColor(light ? 0x28905602 : 0x42ffa117);
            c.drawOval(ring,pen);
            pen.setColor(ORANGE);
            c.drawArc(ring,-90,360*fraction(),false,pen);
            text(c,readout(),360,349,83,ink,false,364);
            String subtitle=state==COMPLETE?t("Time’s up","计时结束","時間です","시간 종료"):
                    state==PAUSED?t("Paused","已暂停","一時停止中","일시 정지됨"):title(TIMER);
            text(c,subtitle,360,434,32,state==RUNNING?secondary:color,true,305);
        }
        String label=state==RUNNING?t("Pause","暂停","一時停止","일시 정지"):
                state==PAUSED?t("Resume","继续","再開","계속"):state==COMPLETE?
                t("Repeat","重复","繰り返す","반복"):t("Start","开始","開始","시작");
        button(c,TOGGLE,label,516,695,296,127,state==RUNNING?0x37ff9f0a:0x3428c667,
                state==RUNNING?color:light?0xff007633:GREEN,39);
        button(c,CANCEL, state==COMPLETE?t("Done","完成","完了","완료"):state==IDLE?
                t("Reset","重置","リセット","초기화"):t("Cancel","取消","キャンセル","취소"),
                203,695,296,127,tile,ink,38);
        text(c,t("Quick timers","常用时长","よく使う時間","빠른 타이머"),360,851,34,secondary,true,596);
        for (int i=0;i<6;i++) {
            int x=152+208*(i%3),y=972+153*(i/3);
            long selection=Handset.adjust(duration,10+i);
            String value=(selection<60000?selection/1000:selection/60000)+(selection<60000?
                    t(" sec"," 秒"," 秒","초"):t(" min"," 分钟"," 分","분"));
            boolean active=selection==duration;
            button(c,PRESET+i,value,x,y,186,120,active?0x37ff9f0a:tile,active?color:ink,34);
            slots.get(used-1).selected=active;
        }
        text(c,t("Visible in this session","本次会话内显示","このセッション内で表示","현재 세션에서만 표시"),
                360,1272,26,secondary,false,620);
    }

    private void converter(Canvas c) {
        String from=UNITS_LIST[pair][reverse?1:0],to=UNITS_LIST[pair][reverse?0:1];
        shape(c,360,206,630,120,60,tile);
        for (int side=0;side<2;side++) {
            int x=108+504*side;
            int id=side==0?PREVIOUS:NEXT;
            text(c,side==0?"‹":"›",x,198,74,tint,false,90);
            area(id,side==0?t("Previous pair","上一组","前へ","이전"):t("Next pair","下一组","次へ","다음"),
                    x,207,117,120,false);
        }
        text(c,from+"    ⇄    "+to,360,205,44,ink,true,346);
        area(SWAP,t("Swap units","对调单位","単位を入れ替え","단위 전환"),360,207,375,120,false);
        shape(c,360,430,634,264,52,tile);
        text(c,input,302,365,61,ink,false,478);
        text(c,from,592,365,36,secondary,true,119);
        shape(c,360,430,560,2,1,light?0x222b3140:0x3affffff);
        text(c,converted(),302,490,61,tint,true,478);
        text(c,to,592,492,36,secondary,true,119);
        for(int i=0;i<12;i++) {
            button(c,KEY+i,KEYS[i],152+208*(i%3),667+143*(i/3),186,124,tile,ink,49);
        }
        button(c,KEY+12,"AC",132,1257,164,122,surface,ink,39);
        button(c,KEY+13,"⌫",317,1257,166,122,surface,ink,48);
        String name=copyState==1?t("Copied","已复制","コピー済み","복사됨"):copyState<0?
                t("Retry","重试","再試行","다시 시도"):t("Copy","复制结果","コピー","복사");
        button(c,COPY,name,546,1257,245,122,copyState==1?0xff078446:0xff087af5,Color.WHITE,35);
        slots.get(used-1).label=name+"  "+converted()+" "+to;
    }
    private void world(Canvas c) {
        Date now=new Date();
        SimpleDateFormat format=new SimpleDateFormat("HH:mm",language.locale);
        SimpleDateFormat exact=new SimpleDateFormat("HH:mm:ss",language.locale);
        SimpleDateFormat day=new SimpleDateFormat(t("EEE, MMM d","M月d日 EEE","M月d日 EEE","M월 d일 EEE"),language.locale);
        exact.setTimeZone(zones[city]);
        day.setTimeZone(zones[city]);
        text(c,CITIES[city][language.index()]+"  ·  "+day.format(now),360,197,33,secondary,true,604);
        text(c,exact.format(now),360,301,103,ink,false,630);
        for(int i=0;i<zones.length;i++) {
            int x=201+318*(i%2),y=509+222*(i/2);
            TimeZone zone=zones[i];
            format.setTimeZone(zone);
            int offset=zone.getOffset(now.getTime())/60000;
            String value=String.format(language.locale,"UTC%s%02d:%02d",offset<0?"−":"+",
                    Math.abs(offset)/60,Math.abs(offset)%60);
            boolean selected=i==city;
            int color=selected ? Color.WHITE:ink;
            String label=CITIES[i][language.index()];
            shape(c,x,y,300,201,45,selected ? 0xff0979ef : pressed==ZONE+i ? surface : tile);
            text(c,label,x,y-58,32,color,true,266);
            text(c,format.format(now),x,y+4,64,color,false,264);
            text(c,value,x,y+66,25,selected?0xffe2f1ff:secondary,false,266);
            area(ZONE+i,label+" "+format.format(now)+" "+value,x,y,300,200,selected);
        }
    }
}
