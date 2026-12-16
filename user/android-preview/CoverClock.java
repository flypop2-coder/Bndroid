package org.bndroid.preview;

import android.graphics.*;
import android.text.TextPaint;
import android.text.TextUtils;
import java.text.SimpleDateFormat;
import java.util.Date;

/** Wallpaper clock shared by the notification cover and the dimmed screen.
 * It uses the guest clock. No app window is sampled to produce the material. */
final class CoverClock {
    private final PreviewLanguage language;
    private final TextPaint ink = new TextPaint(Paint.ANTI_ALIAS_FLAG | Paint.DITHER_FLAG);
    private final Typeface display = Typeface.create(Typeface.DEFAULT, 660, false);
    private final Typeface medium = Typeface.create(Typeface.DEFAULT, 550, false);
    private final Typeface emphasis = Typeface.create(Typeface.DEFAULT, 640, false);
    private final LinearGradient depth = new LinearGradient(0,0,0,1600,
            new int[]{0x47020b2c,0x080a1c54,0x26031844,0x87021439},
            new float[]{0,.30f,.51f,1},Shader.TileMode.CLAMP);
    private final LinearGradient numerals = new LinearGradient(140,193,474,409,
            new int[]{0xfdfbffff,0xc7e5edff,0xa9e7efff,0xe3ffffff},
            new float[]{0,.43f,.72f,1},Shader.TileMode.CLAMP);
    private final LinearGradient edge = new LinearGradient(0,196,0,427,
            new int[]{0xffffffff,0x3fffffff,0x08ffffff,0xc5f3ffff},
            new float[]{0,.33f,.74f,1},Shader.TileMode.CLAMP);
    private final ControlGlyphs glyphs = new ControlGlyphs();
    private final Path digits = new Path();
    private final RectF bounds = new RectF();
    private String last = "";
    private long tick;

    CoverClock(PreviewLanguage value) { language = value; }
    boolean stale(TaskHome home) { return home.tools.active() && tick != (home.tools.remaining()+999)/1000; }

    private void label(Canvas c, String value, int x, int y, int size, int width, boolean bold) {
        ink.setTextAlign(Paint.Align.CENTER);
        ink.setColor(Color.WHITE);
        ink.setTypeface(bold ? emphasis : medium);
        ink.setTextSize(size);
        if (ink.measureText(value) > width) ink.setTextSize(Math.max(22,size*width/ink.measureText(value)));
        c.drawText(TextUtils.ellipsize(value,ink,width,TextUtils.TruncateAt.END).toString(),x,y,ink);
    }

    private void timePath(String value) {
        if (value.equals(last)) return;
        last = value;
        ink.setTextAlign(Paint.Align.LEFT);
        ink.setTextSize(204);
        ink.setTypeface(display);
        digits.reset();
        ink.getTextPath(value,0,value.length(),0,0,digits);
        digits.computeBounds(bounds,true);
        if (bounds.isEmpty()) return;
        Matrix fit = new Matrix();
        float width = Math.min(599,bounds.width()*1.09f);
        fit.setRectToRect(bounds,new RectF(360-width/2,198,360+width/2,404),Matrix.ScaleToFit.FILL);
        digits.transform(fit);
    }

    void draw(Canvas c, TaskHome home, SimpleDateFormat time, SimpleDateFormat date) {
        home.clockShown();
        ink.setColor(Color.WHITE);
        ink.setShader(depth);
        c.drawPaint(ink);
        ink.setShader(null);
        home.power(c,Color.WHITE);
        ink.setColor(0x95ffffff);
        c.drawRoundRect(561,65,664,69,2,2,ink);
        Date now = new Date();
        label(c,date.format(now),360,159,40,620,true);
        timePath(time.format(now));
        c.save();
        c.translate(0,5);
        ink.setColor(0x23061446);
        c.drawPath(digits,ink);
        c.restore();
        ink.setColor(Color.WHITE);
        ink.setShader(numerals);
        c.drawPath(digits,ink);
        ink.setStyle(Paint.Style.STROKE);
        ink.setStrokeWidth(2.4f);
        ink.setShader(edge);
        c.drawPath(digits,ink);
        ink.setShader(null);
        ink.setStyle(Paint.Style.FILL);
    }

    void center(Canvas c, TaskHome home, NotificationShade notices, boolean light, int dragY, int dx, int downX) {
        tick = (home.tools.remaining()+999)/1000;
        if (notices != null && notices.hasItems()) {
            notices.drawList(c,Color.WHITE,light,home,dragY,dx);
        } else {
            home.panel(c,295,722,425,852,65,false,68);
            glyphs.draw(c,ControlGlyphs.BELL,360,787,66,Color.WHITE);
            label(c,language.text("Notification Center","通知中心","通知センター","알림 센터"),
                    360,928,47,624,true);
            String status = notices == null
                    ? language.text("Notifications are off","通知未开启","通知はオフです","알림이 꺼져 있습니다")
                    : language.text("No notifications","暂无通知","通知はありません","알림이 없습니다");
            ink.setShadowLayer(6,0,2,0x58011238);
            label(c,status,360,984,31,604,false);
            ink.clearShadowLayer();
        }
        for (int i=0;i<2;i++) {
            int x=i==0?125:595;
            boolean down=dragY>=1370 && dragY<1536 && Math.abs(x-downX)<86;
            int r=down?62:69;
            home.panel(c,x-r,1450-r,x+r,1450+r,r,false,down?156:96);
            if (i==0) home.appIcon(c,false,x-39,1411,78);
            else glyphs.draw(c,ControlGlyphs.TIMER,x,1450,66,home.tools.active()?0xffffbd5d:Color.WHITE);
        }
        if (home.tools.active()) {
            home.panel(c,225,1400,495,1500,50,false,112);
            label(c,home.tools.readout(),360,1466,43,231,true);
        }
    }
}
