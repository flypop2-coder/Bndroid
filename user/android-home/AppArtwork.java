package org.bndroid.preview;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RadialGradient;
import android.graphics.Shader;

/** Small, locally rasterized launcher drawings. The installed APK stays untouched. */
final class AppArtwork {
    private final Bitmap bitmap = Bitmap.createBitmap(192, 192, Bitmap.Config.ARGB_8888);
    private final Canvas c = new Canvas(bitmap);
    private final Paint p = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.DITHER_FLAG);

    private AppArtwork() {
        c.scale(1.5f, 1.5f);
    }

    static Bitmap forApp(String name) {
        AppArtwork art;
        switch (name) {
            case "com.brouken.player":
                art = new AppArtwork();
                art.cinema();
                break;
            case "com.artifex.mupdf.mini.app":
                art = new AppArtwork();
                art.book();
                break;
            case "com.maxistar.textpad":
                art = new AppArtwork();
                art.paper();
                break;
            case "com.darkempire78.opencalculator":
                art = new AppArtwork();
                art.calculator();
                break;
            case "org.fossify.gallery":
                art = new AppArtwork();
                art.landscape();
                break;
            case "com.google.android.documentsui":
            case "com.android.documentsui":
                art = new AppArtwork();
                art.folder();
                break;
            case "com.google.android.contacts":
            case "com.android.contacts":
                art = new AppArtwork();
                art.contacts();
                break;
            case "com.android.camera2":
            case "com.google.android.GoogleCamera":
            case "com.android.camera":
                art = new AppArtwork();
                art.camera();
                break;
            default: return null;
        }
        return art.bitmap;
    }

    private void color(int argb) {
        p.setStyle(Paint.Style.FILL);
        p.setShader(null);
        p.setColor(argb);
    }

    private void shade(float top, float bottom, int light, int dark) {
        color(Color.WHITE);
        p.setShader(new LinearGradient(32, top, 54, bottom, light, dark, Shader.TileMode.CLAMP));
    }

    private void background(int light, int dark) {
        shade(0, 128, light, dark);
        c.drawRect(0, 0, 128, 128, p);
    }

    private void round(float x, float y, float w, float h, float r) {
        c.drawRoundRect(x, y, x+w, y+h, r, r, p);
    }

    private void circle(float x, float y, float radius, int argb) {
        color(argb);
        c.drawCircle(x, y, radius, p);
    }

    private void polygon(int argb, float... coords) {
        Path shape = new Path();
        shape.moveTo(coords[0], coords[1]);
        for (int i = 2; i < coords.length; i += 2) shape.lineTo(coords[i], coords[i+1]);
        shape.close();
        color(argb);
        c.drawPath(shape, p);
    }

    private void cinema() {
        background(0xff333165, 0xff090922);
        p.setShader(new RadialGradient(83, 83, 70, 0xff6429be, 0x007937d5, Shader.TileMode.CLAMP));
        c.drawRect(0, 0, 128, 128, p);
        c.save();
        c.rotate(-14, 64, 64);
        shade(17, 101, 0xffffd186, 0xffff3a76);
        round(23, 22, 82, 84, 22);
        c.rotate(29, 64, 64);
        shade(33, 101, 0xff66f5f7, 0xff3681ff);
        round(23, 22, 82, 84, 22);
        c.restore();
        color(0x42093293);
        round(23, 26, 82, 84, 22);
        shade(22, 106, 0xff8b8cf9, 0xff523fee);
        round(23, 22, 82, 84, 22);
        color(0xffffffff);
        Path play = new Path();
        play.moveTo(49, 46);
        play.quadTo(49, 38, 56, 42);
        play.lineTo(87, 60);
        play.quadTo(94, 64, 87, 68);
        play.lineTo(56, 86);
        play.quadTo(49, 90, 49, 82);
        play.close();
        c.drawPath(play, p);
    }

    private void book() {
        background(0xffff8969, 0xffe52244);
        c.save();
        c.rotate(-6, 64, 64);
        color(0x490f1a51);
        round(29, 23, 78, 94, 10);
        shade(18, 110, 0xff783548, 0xffae2042);
        round(24, 16, 80, 96, 11);
        shade(84, 110, 0xfffffbec, 0xffffc4ac);
        round(29, 81, 72, 25, 7);
        color(0xffdf927f);
        round(37, 99, 59, 2, 1);
        shade(14, 94, 0xffffffff, 0xffffedd9);
        round(25, 14, 79, 80, 9);
        color(0x2ed6795f);
        round(37, 14, 3, 80, 1);
        polygon(0xfff24743, 71, 14, 90, 14, 90, 51, 81, 44, 71, 51);
        polygon(0xffff8f66, 71, 14, 75, 14, 75, 48, 71, 51);
        color(0xffcc3640);
        p.setTypeface(android.graphics.Typeface.create("sans-serif-black", android.graphics.Typeface.BOLD));
        p.setTextAlign(Paint.Align.CENTER);
        p.setTextSize(23);
        c.drawText("PDF", 71, 79, p);
        c.restore();
    }

    private void paper() {
        background(0xff7deafa, 0xff1962ec);
        c.save();
        c.rotate(-7, 64, 64);
        color(0x350b2e87);
        round(23, 19, 70, 99, 10);
        shade(15, 111, 0xffffffff, 0xffdceeff);
        round(22, 14, 70, 99, 10);
        color(0xff5498db);
        round(34, 32, 39, 6, 3);
        color(0xffa6beda);
        for (int i = 0; i < 4; i++) round(34, 49 + i*13, i == 3 ? 19 : 44, 4, 2);
        c.restore();
        c.save();
        c.rotate(35, 88, 66);
        color(0x4311387b);
        round(80, 24, 23, 72, 7);
        polygon(0x4311387b, 80, 89, 103, 89, 91, 114);
        shade(16, 34, 0xffffa488, 0xffea4750);
        round(77, 16, 22, 25, 7);
        color(0xff873e12);
        round(77, 29, 22, 59, 2);
        color(0xffff951c);
        round(77, 31, 22, 55, 1);
        color(0xffffce41);
        round(77, 31, 14, 55, 1);
        color(0xaffff99d);
        round(80, 31, 4, 55, 2);
        color(0xffeffaff);
        round(76, 28, 24, 10, 2);
        color(0xffabc1d4);
        round(76, 35, 24, 3, 1);
        polygon(0xffffecbc, 77, 86, 99, 86, 88, 110);
        polygon(0xffffb779, 91, 86, 99, 86, 88, 110);
        polygon(0xff152e59, 84, 101, 92, 101, 88, 111);
        c.restore();
    }

    private void calculator() {
        background(0xff465171, 0xff0c101c);
        for (int i = 0; i < 4; i++) {
            float x = 39 + (i%2)*50, y = 39 + (i/2)*50;
            circle(x, y+2, 22, 0x64070d1d);
            shade(y-22, y+20, i == 3 ? 0xffffbf47 : 0xff8290b2, i == 3 ? 0xfffa7312 : 0xff414e6e);
            c.drawCircle(x, y, 22, p);
            c.save();
            if (i == 2) c.rotate(45, x, y);
            color(Color.WHITE);
            round(x - 11, y - (i == 3 ? 7 : 2.4f), 22, 4.8f, 2.4f);
            if (i % 2 == 0) round(x-2.4f, y-11, 4.8f, 22, 2.4f);
            if (i == 3) round(x-11, y+2, 22, 4.8f, 2.4f);
            c.restore();
        }
    }

    private void landscape() {
        background(0xff3edac7, 0xff006ba2);
        c.save();
        c.rotate(-10, 64, 64);
        color(0x8afaffff);
        round(16, 16, 91, 87, 16);
        c.restore();
        color(0x413e3585);
        round(23, 30, 90, 86, 15);
        color(0xfffbfeff);
        round(22, 26, 90, 86, 15);
        Path frame = new Path();
        frame.addRoundRect(29, 33, 105, 105, 10, 10, Path.Direction.CW);
        c.save();
        c.clipPath(frame);
        shade(30, 88, 0xff3f8ce8, 0xff94e5ff);
        c.drawRect(28, 32, 106, 106, p);
        circle(50, 54, 11, 0xffffec81);
        polygon(0xff197da8, 24, 110, 55, 84, 82, 55, 108, 81, 108, 108);
        polygon(0xffbdffff, 69, 69, 82, 55, 96, 69, 86, 66, 82, 70, 77, 66);
        polygon(0xff32ce9d, 22, 69, 49, 75, 82, 95, 112, 100, 110, 110, 22, 111);
        polygon(0xff04817d, 22, 101, 56, 94, 86, 82, 109, 78, 109, 110, 22, 111);
        c.restore();
    }

    private void folder() {
        background(0xffffffff, 0xffdfe9fb);
        color(0x263d6dbe);
        round(15, 38, 98, 69, 12);
        shade(24, 95, 0xff007af4, 0xff004fc0);
        round(15, 25, 43, 38, 9);
        polygon(0xff066ee3, 47, 25, 55, 26, 70, 41, 46, 41);
        shade(30, 90, 0xff0671e8, 0xff1554aa);
        round(15, 36, 98, 64, 10);
        color(0xffd4f4ff);
        round(22, 42, 84, 37, 7);
        color(0xffffffff);
        round(20, 47, 88, 33, 7);
        shade(50, 103, 0xff64d6ff, 0xff187ff4);
        round(15, 53, 98, 50, 10);
        color(0x8cd4f7ff);
        round(22, 53, 84, 2, 1);
    }

    private void contacts() {
        background(0xffe0eafc, 0xffb6c3db);
        for (int i = 0; i < 4; i++) {
            color(new int[]{0xffed515b, 0xffffa727, 0xff2cbd8e, 0xff2869ec}[i]);
            round(91, 12 + i*26, 23, 25, 6);
        }
        color(0x3a23476a);
        round(12, 11, 93, 111, 15);
        shade(5, 125, 0xffffffff, 0xffdce8fa);
        round(10, 8, 92, 111, 15);
        circle(56, 48, 19, 0xff5577ac);
        shade(72, 99, 0xff6485ba, 0xff385884);
        round(26, 72, 60, 28, 14);
    }

    private void camera() {
        background(0xffe3e7ef, 0xff99a0ad);
        shade(30, 104, 0xff343745, 0xff141620);
        round(12, 36, 104, 68, 15);
        round(38, 23, 52, 37, 10);
        circle(64, 69, 30, 0xffb5bbc8);
        circle(64, 69, 26, 0xff101723);
        color(Color.WHITE);
        p.setShader(new RadialGradient(66, 76, 23, new int[]{0xff80d6e6, 0xff1b598a, 0xff101b3b},
                new float[]{0f, .44f, 1f}, Shader.TileMode.CLAMP));
        c.drawCircle(64, 69, 21, p);
        circle(64, 69, 11, 0xff091125);
        circle(57, 59, 5, 0x84e5fdff);
        circle(100, 50, 6, 0xffffc33c);
    }
}
