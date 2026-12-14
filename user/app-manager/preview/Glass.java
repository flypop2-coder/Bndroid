package org.bndroid.preview;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.Shader;

/**
 * Shared software/hardware Canvas geometry. The corners are tangent to the
 * straight runs and ease in gradually. All measurements are local pixels.
 * The glass samples a downscaled copy of the current wallpaper, including
 * the small optical displacement around its edge. It never reads app pixels.
 */
final class Glass {
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG | Paint.DITHER_FLAG);
    private final Path edge = new Path();
    private final RectF inner = new RectF(), outer = new RectF();
    private final Rect crop = new Rect();
    private float width, height;
    private LinearGradient sheen, rim;

    static void shape(Path path, RectF bounds, float radius) {
        float l = bounds.left, t = bounds.top, r = bounds.right, b = bounds.bottom;
        float limit = Math.min(r-l, b-t)*.5f;
        float a = Math.min(limit, radius * 1.48f);
        path.reset();
        if (radius >= limit * .93f) {
            path.addRoundRect(bounds, limit, limit, Path.Direction.CW);
            return;
        }
        // Continuous-curvature rounded rectangle. Each corner has three
        // cubic segments. The start and end have zero curvature.
        float v = a*.065f, w = a*.186f, f = a*.32f, g = a*.47f, h = a*.62f;
        path.moveTo(l+a,t);
        path.lineTo(r-a,t);
        path.cubicTo(r-h,t,r-g,t,r-f,t+v);
        path.cubicTo(r-w,t+v*2,r-v*2,t+w,r-v,t+f);
        path.cubicTo(r,t+g,r,t+h,r,t+a);
        path.lineTo(r,b-a);
        path.cubicTo(r,b-h,r,b-g,r-v,b-f);
        path.cubicTo(r-v*2,b-w,r-w,b-v*2,r-f,b-v);
        path.cubicTo(r-g,b,r-h,b,r-a,b);
        path.lineTo(l+a,b);
        path.cubicTo(l+h,b,l+g,b,l+f,b-v);
        path.cubicTo(l+w,b-v*2,l+v*2,b-w,l+v,b-f);
        path.cubicTo(l,b-g,l,b-h,l,b-a);
        path.lineTo(l,t+a);
        path.cubicTo(l,t+h,l,t+g,l+v,t+f);
        path.cubicTo(l+v*2,t+w,l+w,t+v*2,l+f,t+v);
        path.cubicTo(l+g,t,l+h,t,l+a,t);
        path.close();
    }

    static void cover(Rect area, Bitmap bitmap, int width, int height) {
        int w = bitmap.getWidth(), h = bitmap.getHeight();
        int cutX = Math.max(0, (w - Math.max(1, h*width / Math.max(1, height))) / 2);
        int cutY = Math.max(0, (h - Math.max(1, w*height / Math.max(1, width))) / 2);
        area.set(cutX, cutY, w-cutX, h-cutY);
    }

    static Bitmap diffuse(Bitmap source) {
        // Blur at a fraction of display resolution, once per wallpaper. A
        // simple downscale alone leaves visible blocks at sharp colour edges.
        int w = 90, h = Math.max(12, Math.min(256, Math.round(90f*source.getHeight()/source.getWidth())));
        Bitmap first = Bitmap.createScaledBitmap(source, w, h, true);
        int[] pixels = new int[w*h], transposed = new int[w*h];
        first.getPixels(pixels, 0, w, 0, 0, w, h);
        for (int pass = 0; pass < 3; pass++) {
            blur(pixels, transposed, w, h);
            blur(transposed, pixels, h, w);
        }
        return Bitmap.createBitmap(pixels, w, h, Bitmap.Config.ARGB_8888);
    }

    private static void blur(int[] pixels, int[] out, int width, int height) {
        for (int y = 0; y < height; ++y) {
            int base = width*y, red = 0, green = 0, blue = 0;
            for (int x = -10; x < width; ++x) {
                int value = pixels[base + Math.min(width-1,Math.max(0,x+5))];
                red += (value >>> 16)&255;
                green += (value >>> 8)&255;
                blue += value&255;
                if (x < 0) continue;
                out[x*height+y] = 0xff000000 | (((red+5)/11)<<16) | (((green+5)/11)<<8) | ((blue+5)/11);
                int dropped = pixels[base + Math.max(0, x-5)];
                red -= (dropped >>> 16)&255;
                green -= (dropped >>> 8)&255;
                blue -= dropped&255;
            }
        }
    }

    private void size(float w, float h) {
        if (width == w && height == h) return;
        width = w;
        height = h;
        sheen = new LinearGradient(0, 0, .2f*w, h,
                new int[]{0x4cffffff, 0x19e9f5ff, 0x12d3e7ff, 0x32ffffff},
                new float[]{0, .36f, .77f, 1}, Shader.TileMode.CLAMP);
        rim = new LinearGradient(0, 0, .7f*w, h,
                new int[]{0xd5ffffff, 0x33ffffff, 0x51e4f0ff, 0x24ffffff, 0x95ffffff},
                new float[]{0, .26f, .53f, .81f, 1}, Shader.TileMode.CLAMP);
    }

    /** x and y locate the origin of the local Canvas on the underlying wallpaper. */
    void panel(Canvas c, RectF box, float radius, float density, Bitmap low, int w, int h,
               float x, float y, int tint, int opacity) {
        if (box.isEmpty()) return;
        c.save();
        c.translate(box.left, box.top);
        size(box.width(), box.height());
        float line = Math.max(1, .76f*density);
        outer.set(line*.5f, line*.5f, width-line*.5f, height-line*.5f);
        shape(edge, outer, radius);
        paint.setShader(null);
        paint.setStyle(Paint.Style.FILL);
        paint.setColor(0x18000928);
        c.save();
        c.translate(0, density * 2.2f);
        c.drawPath(edge, paint);
        c.restore();
        c.save();
        c.clipPath(edge);
        if (low != null && w > 0 && h > 0) {
            cover(crop, low, w, h);
            paint.setColor(Color.WHITE);
            float left = -x-box.left, top = -y-box.top;
            inner.set(left, top, left+w, top+h);
            // A wider refraction at the very rim and a much weaker lens
            // through the centre keep recognisable colours across the surface.
            c.save();
            c.scale(1.16f, 1.16f, width*.5f, height*.5f);
            c.drawBitmap(low, crop, inner, paint);
            c.restore();
            c.save();
            float inset = 2.15f*density;
            outer.inset(inset, inset);
            shape(edge, outer, Math.max(1, radius-inset));
            c.clipPath(edge);
            c.scale(1.03f, 1.03f, width*.5f, height*.5f);
            c.drawBitmap(low, crop, inner, paint);
            c.restore();
            outer.inset(-inset, -inset);
            shape(edge, outer, radius);
        }
        c.drawColor((tint & 0x00ffffff) | (Math.max(0, Math.min(255, opacity)) << 24));
        paint.setColor(Color.WHITE);
        paint.setShader(sheen);
        c.drawPaint(paint);
        c.restore();
        paint.setShader(rim);
        paint.setStrokeWidth(line);
        paint.setStyle(Paint.Style.STROKE);
        c.drawPath(edge, paint);
        paint.setShader(null);
        c.restore();
    }
}
