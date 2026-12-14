package org.bndroid.preview;

import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Typeface;
import java.text.DateFormatSymbols;
import java.text.SimpleDateFormat;
import java.util.Calendar;
import java.util.Date;

/** Local time and month on a 160-unit layout shared by the two launchers. */
final class WidgetFace {
    private final PreviewLanguage language;
    private final Paint pen = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.DITHER_FLAG);
    private final Calendar date;
    private final SimpleDateFormat month;
    private final String[] shortDays;
    private final Typeface medium = Typeface.create("sans-serif-medium", Typeface.NORMAL);
    private final Typeface bold = Typeface.create(Typeface.DEFAULT, 660, false);
    private final Typeface book = Typeface.create(Typeface.DEFAULT, 440, false);

    WidgetFace(PreviewLanguage language) {
        this.language = language;
        date = Calendar.getInstance(language.locale);
        month = new SimpleDateFormat("MMMM", language.locale);
        shortDays = new DateFormatSymbols(language.locale).getShortWeekdays();
    }

    void draw(Canvas c, Date now, boolean clock, int ink, int quiet, int red) {
        date.setTime(now);
        if (clock) dial(c, ink, quiet);
        else calendar(c, now, ink, quiet, red);
    }

    private void type(Canvas c, String text, float x, float y, float size, int color, Typeface face) {
        pen.setColor(color);
        pen.setTypeface(face);
        pen.setTextSize(size);
        c.drawText(text, x, y, pen);
    }

    private void calendar(Canvas c, Date now, int ink, int quiet, int red) {
        pen.setTextAlign(Paint.Align.LEFT);
        String heading = month.format(now).toUpperCase(language.locale);
        type(c, heading, 15, 27, 13, red, bold);
        pen.setTextAlign(Paint.Align.CENTER);
        int target = date.get(Calendar.DAY_OF_MONTH), start = date.getFirstDayOfWeek();
        int count = date.getActualMaximum(Calendar.DAY_OF_MONTH);
        date.set(Calendar.DAY_OF_MONTH, 1);
        int offset = (7 + date.get(Calendar.DAY_OF_WEEK) - start) % 7;
        for (int day = 0; day < 7; day++) {
            int weekday = 1 + (day+start-1)%7;
            String value = shortDays[weekday].toUpperCase(language.locale);
            int finalPoint = value.offsetByCodePoints(value.length(), -1);
            String letter = language.index() == 1 ? value.substring(finalPoint)
                    : value.substring(0, value.offsetByCodePoints(0, 1));
            type(c, letter, 21.5f+19.5f*day, 46, 10, quiet, bold);
        }
        float step = count+offset > 35 ? 16.8f : 19.9f;
        for (int i = 1; i <= count; i++) {
            int index = i+offset-1;
            float x = 21.5f+index%7*19.5f, y = 64 + index/7*step;
            int weekday = (index+start-1)%7+1;
            boolean off = weekday == Calendar.SATURDAY || weekday == Calendar.SUNDAY;
            if (i == target) {
                pen.setColor(red);
                c.drawCircle(x, y-4, Math.min(9.3f, step*.54f), pen);
            }
            type(c, Integer.toString(i), x, y, 11.6f, i == target ? Color.WHITE : off ? quiet : ink,
                    i == target ? bold : medium);
        }
    }

    private void hand(Canvas c, float degree, float from, float to, float stroke, int color) {
        c.save();
        c.rotate(degree, 80, 80);
        pen.setStrokeWidth(stroke);
        pen.setStrokeCap(Paint.Cap.ROUND);
        pen.setColor(color);
        c.drawLine(80, 80+from, 80, 80-to, pen);
        c.restore();
    }

    private void dial(Canvas c, int ink, int quiet) {
        pen.setTextAlign(Paint.Align.CENTER);
        for (int i = 0; i < 60; i++)
            hand(c, i*6f, -65, 69, i%5 == 0 ? 1.9f : .95f, i%5 == 0 ? ink : quiet);
        for (int i = 1; i <= 12; i++) {
            double angle = i*Math.PI/6;
            type(c, String.valueOf(i), (float)(80+53*Math.sin(angle)),
                    (float)(85.5-53*Math.cos(angle)), 16.6f, ink, book);
        }
        int minute = date.get(Calendar.MINUTE);
        hand(c, date.get(Calendar.HOUR)*30+minute*.5f, 3, 32, 5.3f, ink);
        hand(c, minute*6, 4, 57, 4.1f, ink);
        hand(c, date.get(Calendar.SECOND)*6, 16, 62, 1.45f, 0xffff8500);
        c.drawCircle(80, 80, 3.1f, pen);
        pen.setColor(ink);
        c.drawCircle(80, 80, 1.3f, pen);
    }

}
