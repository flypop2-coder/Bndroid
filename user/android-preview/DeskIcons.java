package org.bndroid.preview;

import android.graphics.*;
import java.text.SimpleDateFormat;
import java.util.Calendar;
import java.util.Date;

/** Live clock and date glyphs, plus small hand-drawn system controls. */
final class DeskIcons {
    private final Paint pen = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);

    private void fill(int color) {
        pen.setShader(null);
        pen.setStyle(Paint.Style.FILL);
        pen.setColor(color);
    }

    private void stroke(int color, float pixels) {
        fill(color);
        pen.setStyle(Paint.Style.STROKE);
        pen.setStrokeWidth(pixels);
        pen.setStrokeCap(Paint.Cap.ROUND);
        pen.setStrokeJoin(Paint.Join.ROUND);
    }

    private void plate(Canvas c, int top, int bottom) {
        fill(Color.WHITE);
        pen.setShader(new LinearGradient(38, 0, 77, 128, top, bottom, Shader.TileMode.CLAMP));
        c.drawRoundRect(0, 0, 128, 128, 33, 33, pen);
        stroke(0x63ffffff, 2);
        c.drawRoundRect(1, 1, 127, 127, 32, 32, pen);
    }

    void glyph(Canvas c, int kind, float cx, float cy, float side, Date now, PreviewLanguage language, Bitmap art) {
        c.save();
        c.translate(cx - side / 2, cy - side / 2);
        c.scale(side / 128, side / 128);
        fill(0x49152543);
        c.drawRoundRect(1, 5, 127, 133, 33, 33, pen);
        if (kind == 0) {
            plate(c, 0xffffffff, 0xffebf0fa);
            String weekday = new SimpleDateFormat("EEE", language.locale).format(now).toUpperCase(language.locale);
            pen.setTextAlign(Paint.Align.CENTER);
            pen.setTypeface(Typeface.DEFAULT_BOLD);
            fill(0xffe23d52);
            pen.setTextSize(26);
            c.drawText(weekday, 64, 36, pen);
            pen.setTypeface(Typeface.create("sans-serif-light", Typeface.NORMAL));
            pen.setTextSize(77);
            fill(0xff142033);
            c.drawText(new SimpleDateFormat("d", language.locale).format(now), 64, 109, pen);
        } else if (kind == 1) {
            plate(c, 0xff30374a, 0xff030509);
            fill(0xfffdfdfd);
            c.drawCircle(64, 64, 55, pen);
            dial(c, 64, 64, 54, now, false);
        } else if (kind == 2) {
            fill(Color.WHITE);
            c.drawBitmap(art, new Rect(896, 0, 1024, 128), new Rect(0, 0, 128, 128), pen);
        } else if (kind == 3) {
            plate(c, 0xff6cdcff, 0xff185ae1);
            stroke(0xffffffff, 5);
            c.drawCircle(64, 64, 44, pen);
            c.drawOval(44, 20, 84, 108, pen);
            c.drawLine(22, 52, 106, 52, pen);
            c.drawLine(22, 77, 106, 77, pen);
            fill(0xffd8faff);
            c.drawCircle(92, 30, 11, pen);
            fill(0xff12aaa4);
            c.drawCircle(92, 30, 7, pen);
        } else {
            plate(c, 0xff91a1bd, 0xff3b4c73);
            stroke(Color.WHITE, 8);
            c.drawRoundRect(43, 20, 85, 77, 21, 21, pen);
            fill(Color.WHITE);
            c.drawRoundRect(28, 51, 100, 104, 14, 14, pen);
            stroke(0xff566c94, 7);
            c.drawLine(64, 73, 64, 85, pen);
        }
        c.restore();
    }

    void dial(Canvas c, float cx, float cy, float radius, Date now, boolean large) {
        Calendar value = Calendar.getInstance();
        value.setTime(now);
        c.save();
        c.translate(cx, cy);
        c.scale(radius / 100, radius / 100);
        for (int i = 0; i < 60; i++) {
            if (i % 5 == 0 || large) {
                stroke(i % 5 == 0 ? 0xff111e31 : 0xff9eacbf, i % 5 == 0 ? 4 : 1);
                c.drawLine(0, -92, 0, i % 5 == 0 ? -81 : -89, pen);
            }
            c.rotate(6);
        }
        if (large) {
            pen.setTextAlign(Paint.Align.CENTER);
            pen.setTypeface(Typeface.DEFAULT_BOLD);
            pen.setTextSize(18);
            fill(0xff222d48);
            for (int i = 3; i <= 12; i += 3) {
                double theta = i * Math.PI / 6;
                c.drawText(String.valueOf(i), (float)(68 * Math.sin(theta)),
                        6 - (float)(68 * Math.cos(theta)), pen);
            }
        }
        int minute = value.get(Calendar.MINUTE);
        hand(c, value.get(Calendar.HOUR) * 30 + minute * .5f, 49, 9, 0xff101a2b);
        hand(c, minute * 6, 74, 6, 0xff101a2b);
        if (large) hand(c, value.get(Calendar.SECOND) * 6, 85, 2, 0xfff45b26);
        fill(0xfffc6726);
        c.drawCircle(0, 0, 6, pen);
        c.restore();
    }

    private void hand(Canvas c, float rotation, int length, int width, int color) {
        c.save();
        c.rotate(rotation);
        stroke(color, width);
        c.drawLine(0, 10, 0, -length, pen);
        c.restore();
    }

    void chevron(Canvas c, float cx, float cy, float size, int color) {
        stroke(color, Math.abs(size) * .34f);
        Path line = new Path();
        line.moveTo(cx + size / 2, cy - Math.abs(size));
        line.lineTo(cx - size / 2, cy);
        line.lineTo(cx + size / 2, cy + Math.abs(size));
        c.drawPath(line, pen);
    }
}
