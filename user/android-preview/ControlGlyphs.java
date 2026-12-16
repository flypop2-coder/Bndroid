package org.bndroid.preview;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;

/** Vector symbols on a 32-unit grid for both the AndroidBox shell and the SDK launcher. */
final class ControlGlyphs {
    static final int SUN = 0, SPEAKER = 1, MUTE = 2, WIFI = 3, BLUETOOTH = 4, FLIGHT = 5,
            CELL = 6, PLAY = 7, PAUSE = 8, PREVIOUS = 9, NEXT = 10, WAVE = 11, ADD = 12, CLOSE = 13,
            TIMER = 14, CAMERA = 15, CALCULATOR = 16, MEDIA = 17, MOON = 18, GLOBE = 19,
            LOCK = 20, WINDOWS = 21, PHOTO = 22, SLIDERS = 23, ROTATE = 24, CHECK = 25, FIND = 26, REDUCE = 27, BELL = 28;
    private final Paint p = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF rect = new RectF();
    private final Path path = new Path();

    private void line(Canvas c, float x, float y, float a, float b) {
        c.drawLine(x,y,a,b,p);
    }

    private void round(Canvas c, float x, float y, float r, float b, float radius) {
        rect.set(x,y,r,b);
        c.drawRoundRect(rect,radius,radius,p);
    }

    private void solid() { p.setStyle(Paint.Style.FILL); }

    void draw(Canvas c, int id, float cx, float cy, float size, int color) {
        c.save();
        c.translate(cx-size*.5f, cy-size*.5f);
        c.scale(size/32, size/32);
        p.setStyle(Paint.Style.STROKE);
        p.setStrokeCap(Paint.Cap.ROUND);
        p.setStrokeJoin(Paint.Join.ROUND);
        p.setStrokeWidth(2.35f);
        p.setColor(color);
        path.reset();
        switch (id) {
        case SUN:
            solid();
            c.drawCircle(16,16,7,p);
            p.setStrokeWidth(2.35f);
            for (int i = 0; i < 8; i++) {
                line(c,16,2.4f,16,5.6f);
                c.rotate(45,16,16);
            }
            break;
        case SPEAKER: case MUTE:
            path.moveTo(4,11);
            path.lineTo(9,11);
            path.lineTo(15.5f,5.3f);
            path.quadTo(17.2f,4,17.2f,6.6f);
            path.lineTo(17.2f,25.5f);
            path.quadTo(17.2f,28,15.5f,26.7f);
            path.lineTo(9,21);
            path.lineTo(4,21);
            path.quadTo(2,21,2,19);
            path.lineTo(2,13);
            path.quadTo(2,11,4,11);
            solid();
            c.drawPath(path,p);
            p.setStyle(Paint.Style.STROKE);
            if (id == SPEAKER) {
                c.drawArc(10,9,24,23,-40,80,false,p);
                c.drawArc(5,4,29,28,-42,84,false,p);
            } else {
                line(c,22,12,29,20);
                line(c,22,20,29,12);
            }
            break;
        case WIFI:
            p.setStrokeWidth(3.55f);
            for (int r = 20; r >= 8; r -= 6)
                c.drawArc(16-r,26-r,16+r,26+r,228,84,false,p);
            solid();
            c.drawCircle(16,25,2.65f,p);
            break;
        case BLUETOOTH:
            path.moveTo(8,9); path.lineTo(23,22.5f);
            path.lineTo(15.5f,29); path.lineTo(15.5f,3);
            path.lineTo(23,9.5f); path.lineTo(8,23);
            c.drawPath(path,p);
            break;
        case FLIGHT:
            solid();
            path.moveTo(2,15); path.lineTo(2,12.2f); path.lineTo(4,12.2f);
            path.lineTo(8,14); path.lineTo(14,14); path.lineTo(9.2f,4);
            path.lineTo(12.6f,4); path.lineTo(21.4f,13.5f); path.lineTo(26,13.5f);
            path.cubicTo(31,13.5f,31,18.5f,26,18.5f);
            path.lineTo(21.4f,18.5f); path.lineTo(12.6f,28); path.lineTo(9.2f,28);
            path.lineTo(14,18); path.lineTo(8,18); path.lineTo(4,19.8f);
            path.lineTo(2,19.8f); path.close();
            c.drawPath(path,p);
            break;
        case CELL:
            solid();
            for (int i = 0; i < 4; i++) round(c,2.7f+i*7,19-i*4.5f,7.6f+i*7,26,1.55f);
            break;
        case PLAY: case PREVIOUS: case NEXT:
            solid();
            if (id == PREVIOUS) c.scale(-1,1,16,16);
            if (id != PLAY) {
                round(c,24,6,28,26,1);
                c.translate(-3,0);
            }
            path.moveTo(7.75f,6);
            path.quadTo(7.75f,3.5f,10.2f,4.9f);
            path.lineTo(26,14.4f);
            path.quadTo(28.7f,16,26,17.6f);
            path.lineTo(10.2f,27.1f);
            path.quadTo(7.75f,28.5f,7.75f,26);
            path.close();
            c.drawPath(path,p);
            break;
        case PAUSE:
            solid();
            round(c,6,5,13,27,1.8f);
            round(c,19,5,26,27,1.8f);
            break;
        case WAVE:
            p.setStrokeWidth(3.2f);
            for (int i = -2; i <= 2; i++) {
                float d = i == 0 ? 12 : Math.abs(i) == 1 ? 7 : 3;
                line(c,16+i*6,16-d,16+i*6,16+d);
            }
            break;
        case ADD: case CLOSE:
            if (id == CLOSE) c.rotate(45,16,16);
            line(c,4.5f,16,27.5f,16);
            line(c,16,4.5f,16,27.5f);
            break;
        case TIMER:
            p.setStrokeWidth(2.65f);
            line(c,13,2.4f,19,2.4f);
            c.drawCircle(16,18.5f,11,p);
            line(c,24,10,26,8);
            line(c,16,18.5f,16,11.5f);
            break;
        case CAMERA:
            solid();
            path.moveTo(4,8);
            path.lineTo(9,8);
            path.lineTo(11.75f,4.6f);
            path.lineTo(20.25f,4.6f);
            path.lineTo(23,8);
            path.lineTo(28,8);
            path.quadTo(30,8,30,10.5f);
            path.lineTo(30,24);
            path.quadTo(30,26.5f,27,26.5f);
            path.lineTo(5,26.5f);
            path.quadTo(2,26.5f,2,24);
            path.lineTo(2,10.5f);
            path.quadTo(2,8,4,8);
            path.addCircle(16,16.9f,6.7f,Path.Direction.CW);
            path.addCircle(26,11,1.1f,Path.Direction.CW);
            path.setFillType(Path.FillType.EVEN_ODD);
            c.drawPath(path,p);
            c.drawCircle(16,16.9f,4.8f,p);
            path.setFillType(Path.FillType.WINDING);
            break;
        case CALCULATOR:
            round(c,5.5f,2.7f,26.5f,29.3f,4.8f);
            solid();
            round(c,9.1f,6.3f,22.9f,11.3f,1.35f);
            for(int y=0;y<3;y++) for(int i=0;i<3;i++) c.drawCircle(10.8f+5.2f*i,15.4f+4.8f*y,1.62f,p);
            break;
        case MEDIA:
            solid();
            round(c,11.7f,6,14.4f,22,1.3f);
            round(c,24,3.8f,26.7f,20,1.3f);
            path.moveTo(12,6); path.lineTo(26.4f,3.7f); path.lineTo(26.4f,9);
            path.lineTo(12,11.5f); path.close();
            c.drawPath(path,p);
            c.drawOval(4,19,14.4f,27.5f,p); c.drawOval(16.3f,17,26.7f,25.5f,p);
            break;
        case MOON:
            solid();
            path.moveTo(15,3);
            path.cubicTo(8,15,19,24,29,19);
            path.cubicTo(26,34,3,31,3,16);
            path.cubicTo(3,9,8,4,15,3);
            c.drawPath(path,p);
            break;
        case GLOBE:
            c.drawCircle(16,16,13,p);
            c.drawOval(10,3,22,29,p);
            line(c,4.5f,11,27.5f,11); line(c,4.5f,21,27.5f,21);
            break;
        case LOCK:
            round(c,9,2,23,23,7);
            solid();
            round(c,5,12,27,29,4);
            break;
        case WINDOWS:
            round(c,11,12,30,27,3);
            path.moveTo(6,20); path.lineTo(5,20);
            path.quadTo(2,20,2,17); path.lineTo(2,8);
            path.quadTo(2,5,5,5); path.lineTo(18,5);
            path.quadTo(21,5,21,7.5f);
            c.drawPath(path,p);
            break;
        case PHOTO:
            round(c,2.5f,4,29.5f,28,4);
            solid();
            c.drawCircle(10,11,3,p);
            path.moveTo(3,24); path.lineTo(10,17); path.lineTo(14,20);
            path.lineTo(21,12); path.lineTo(29,20); path.lineTo(29,25);
            path.lineTo(27,28); path.lineTo(4,28); path.close();
            c.drawPath(path,p);
            break;
        case SLIDERS:
            for (int i=0;i<3;i++) {
                float x=i==1?21:11, y=7+9*i;
                line(c,3,y,x-3,y); line(c,x+3,y,29,y);
                c.drawCircle(x,y,3,p);
            }
            break;
        case REDUCE:
            // Motion trails ending at a stationary dot.
            line(c,5,10,13,10);
            line(c,2,16,10,16);
            line(c,5,22,13,22);
            c.drawCircle(22,16,7,p);
            solid();
            c.drawCircle(22,16,2.4f,p);
            break;
        case ROTATE:
            c.drawArc(4,4,28,28,-47,286,false,p);
            line(c,25,7,25,14); line(c,18,14,25,14);
            break;
        case CHECK:
            path.moveTo(5,16); path.lineTo(12,23); path.lineTo(27,8); c.drawPath(path,p);
            break;
        case BELL:
            path.moveTo(16,4);
            path.cubicTo(10.6f,4,7,8,7,14);
            path.cubicTo(7,19,4,20,4,22);
            path.cubicTo(4,24,11,24,16,24);
            path.cubicTo(21,24,28,24,28,22);
            path.cubicTo(28,20,25,19,25,14);
            path.cubicTo(25,8,21.4f,4,16,4);
            c.drawPath(path,p);
            line(c,16,2.2f,16,4);
            c.drawArc(12.8f,23,19.2f,29,22,136,false,p);
            break;
        case FIND:
            c.drawCircle(13,13,9.7f,p); line(c,20.3f,20.3f,28.5f,28.5f);
            break;
        }
        c.restore();
    }
}
