package org.bndroid.preview;

import android.graphics.*;
import android.text.TextPaint;
import android.text.TextUtils;
import java.util.Date;

/** Right-hand pull. Only actions available in this AndroidBox session.
 * The shade owns input dispatch, lifecycle and the wallpaper texture. */
final class QuickCenter {
    static final int NONE=0, CLOSE=1, THEME=2, RECENTS=3, REST=4, WALL=5, LANGUAGE=6,
            APP=7, PAUSE=8, REDUCE=9, TOOL=10, CALCULATOR=14, CALENDAR=15, CLOCK=16;
    private static final int[] LAST={WALL,LANGUAGE,REST,REDUCE};
    private static final int[] MARKS={ControlGlyphs.PHOTO,ControlGlyphs.GLOBE,ControlGlyphs.LOCK,ControlGlyphs.REDUCE};
    private static final int[] KEYS={CALCULATOR,CALENDAR,CLOCK,RECENTS};
    private final TextPaint paint = new TextPaint(Paint.ANTI_ALIAS_FLAG|Paint.FILTER_BITMAP_FLAG);
    private final RectF tile = new RectF();
    private final Path clip = new Path();
    private final PreviewLanguage language;
    private final Glass glass = new Glass();
    private final ControlGlyphs symbols = new ControlGlyphs();
    private final ToolArtwork art = new ToolArtwork();
    private final DeskIcons icons = new DeskIcons();
    private int ink,background,tint;
    private Bitmap frosted;
    private long timerTick;

    QuickCenter(PreviewLanguage language) { this.language=language; }
    boolean stale(TaskHome home) { return home.tools.active() && timerTick!=(home.tools.remaining()+999)/1000; }
    boolean slider(int x,int y) { return x>=516 && x<=678 && y>=255 && y<749; }
    int brightness(int y) { return Math.max(0,Math.min(156,(y-266)*156/382)); }

    int hit(int x,int y) {
        if (slider(x,y)) return NONE;
        if (y<214) {
            if (y<92) return NONE;
            if (Math.abs(x-105)<64) return TOOL+ToolArtwork.STYLE;
            return Math.abs(x-610)<64?CLOSE:NONE;
        }
        if (x>=47 && x<=490 && y>=254 && y<523) return x>=332 && y>=351?PAUSE:TOOL+DeskTools.TIMER;
        if (x>=47 && x<=490 && y>=550 && y<=744) return x<265?THEME:APP;
        if (x<38 || x>682) return NONE;
        int col=Math.min(3,(x-38)/161);
        if (y>=775 && y<979) return TOOL+col;
        if (y>=983 && y<1182) return KEYS[col];
        if (y>=1184 && y<1408) return LAST[col];
        return y>=1410?CLOSE:NONE;
    }
    private void plate(Canvas c,int left,int top,int right,int bottom,int radius,int color,int alpha) {
        tile.set(left,top,right,bottom);
        glass.panel(c,tile,radius,2,frosted,720,1600,0,0,color,alpha);
    }
    private void text(Canvas c,String label,int cx,int y,int size,int max,boolean bold) {
        paint.setTextSize(size);
        paint.setColor(ink);
        paint.setTypeface(Typeface.create(Typeface.DEFAULT,bold?620:510,false));
        paint.setTextAlign(Paint.Align.CENTER);
        if(paint.measureText(label)>max) paint.setTextSize(Math.max(21,size*max/paint.measureText(label)));
        c.drawText(TextUtils.ellipsize(label,paint,max,TextUtils.TruncateAt.END).toString(),cx,y,paint);
    }
    private String t(String en,String zh,String ja,String ko){return language.text(en,zh,ja,ko);}
    void draw(Canvas c,TaskHome home,Bitmap wall,Bitmap atlas,boolean light,int dim,int down) {
        frosted=wall;
        ink=light?0xff181c2c:0xfffafaff;
        background=light?0xfff8f9ff:0xff131833;
        tint=light?127:99;
        Date now=new Date();
        home.status(c,ink);
        plate(c,56,104,154,202,49,background,down==TOOL+ToolArtwork.STYLE?185:tint);
        plate(c,561,104,659,202,49,background,down==CLOSE?185:tint);
        symbols.draw(c,ControlGlyphs.SLIDERS,105,153,53,ink);
        symbols.draw(c,ControlGlyphs.CLOSE,610,153,48,ink);
        text(c,t("Control Center","控制中心","コントロールセンター","제어 센터"),360,167,37,404,true);

        DeskTools tools=home.tools;
        timerTick=(tools.remaining()+999)/1000;
        plate(c,48,250,491,526,76,background,down==TOOL+DeskTools.TIMER?180:tint+15);
        symbols.draw(c,ControlGlyphs.TIMER,112,315,56,light?0xffbe5201:0xffffa532);
        text(c,tools.complete()?t("Time’s up","计时结束","時間です","시간 종료"):tools.title(DeskTools.TIMER),
                225,327,31,172,true);
        text(c,tools.readout(),210,458,76,250,false);
        boolean running=tools.running();
        int color=running?0xffff9e17:0xff20b565;
        int radius=down==PAUSE?46:52;
        if(tools.active()) {
            paint.setStyle(Paint.Style.STROKE);
            paint.setStrokeWidth(6);
            paint.setStrokeCap(Paint.Cap.ROUND);
            paint.setColor(light?0x34bd6100:0x3effdd91);
            c.drawCircle(402,421,64,paint);
            paint.setColor(light?0xffd96500:0xffffb223);
            c.drawArc(338,357,466,485,-90,360*tools.fraction(),false,paint);
            paint.setStyle(Paint.Style.FILL);
        }
        paint.setColor(color);
        c.drawCircle(402,421,radius,paint);
        symbols.draw(c,running?ControlGlyphs.PAUSE:ControlGlyphs.PLAY,402,421,radius*.92f,Color.WHITE);

        plate(c,48,554,249,740,76,background,down==THEME?185:tint);
        symbols.draw(c,light?ControlGlyphs.SUN:ControlGlyphs.MOON,148,626,70,light?0xffea8700:0xffcdccff);
        text(c,light?t("Light","浅色","ライト","라이트"):t("Dark","深色","ダーク","다크"),148,704,27,158,true);
        plate(c,272,554,491,740,76,background,down==APP?185:tint);
        home.appIcon(c,false,338,578,85);
        text(c,home.taskLabel(false),381,704,27,182,true);
        plate(c,518,250,673,740,78,background,tint);
        c.save();
        clip.reset();
        clip.addRoundRect(518,250,673,740,78,78,Path.Direction.CW);
        c.clipPath(clip);
        paint.setColor(light?0xff272b45:Color.WHITE);
        int level=dim==0?250:266+dim*382/156;
        c.drawRect(518,level,673,740,paint);
        if(dim!=0) {
            paint.setColor(light?0x581b2041:0x60ffffff);
            c.drawRect(518,level-3,673,level,paint);
        }
        c.restore();
        symbols.draw(c,ControlGlyphs.SUN,595,683,55,light?Color.WHITE:0xff333a58);

        String[] row={t("Calculator","计算器","電卓","계산기"),t("Calendar","日历","カレンダー","캘린더"),
                t("Clock","时钟","時計","시계"),t("Recents","最近使用","履歴","최근 앱")};
        String[] last={t("Wallpaper","壁纸","壁紙","배경화면"),t("Language","语言","言語","언어"),
                t("Rest","息屏","休止","휴식"),t("Reduce motion","减弱动态","動きを減らす","동작 줄이기")};
        for(int col=0;col<4;col++){
            int x=118+col*161;
            for(int band=0;band<3;band++){
                int cy=854+band*207;
                int id=band==0?TOOL+col:band==1?KEYS[col]:LAST[col];
                int r=down==id?60:68;
                boolean selected=id==REDUCE && home.reduced();
                plate(c,x-r,cy-r,x+r,cy+r,r,selected?0xff087aff:background,selected?210:tint);
                String label;
                if(band==0){
                    label=col==3?home.style.title():tools.title(col);
                    art.draw(c,col,x,cy,r*1.19f);
                } else if (band==1){
                    label=row[col];
                    if(col==1 || col==2) icons.glyph(c,col-1,x,cy,r*1.19f,now,language,atlas);
                    else symbols.draw(c,col==0?ControlGlyphs.CALCULATOR:ControlGlyphs.WINDOWS,x,cy,r,ink);
                } else {
                    label=last[col];
                    symbols.draw(c,MARKS[col],x,cy,r,selected?Color.WHITE:ink);
                }
                text(c,label,x,cy+108,25,148,false);
            }
        }
        frosted=null;
    }
}
