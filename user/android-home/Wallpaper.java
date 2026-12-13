package org.bndroid.preview;

import android.app.WallpaperManager;
import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.Shader;
import android.util.Log;
import android.view.View;
import java.io.IOException;
import java.io.InputStream;
import java.util.concurrent.Executor;

/** A full-bleed wall with independently sampled translucent glass in the dock. */
final class Wallpaper extends View {
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private final Rect crop = new Rect();
    private final RectF bounds = new RectF();
    private Bitmap wall, low;
    private LinearGradient dim;
    private final HomeActivity home;
    private final Executor disk;

    Wallpaper(HomeActivity home, Executor disk) {
        super(home);
        this.home = home;
        this.disk = disk;
        setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
    }

    static Bitmap image(Context owner, String file) {
        try (InputStream stream = owner.getAssets().open(file)) {
            Bitmap image = BitmapFactory.decodeStream(stream);
            if (image == null) throw new IOException(file);
            return image;
        } catch (IOException failure) {
            throw new IllegalStateException("Missing desktop artwork", failure);
        }
    }

    static String asset(int index) {
        return index == 1 ? "coast.webp" : "alpine.webp";
    }

    static void cover(Rect crop, Bitmap bitmap, int width, int height) {
        int w = bitmap.getWidth(), h = bitmap.getHeight();
        int cutX = Math.max(0, (w - Math.max(1, h*width / Math.max(1, height))) / 2);
        int cutY = Math.max(0, (h - Math.max(1, w*height / Math.max(1, width))) / 2);
        crop.set(cutX, cutY, w-cutX, h-cutY);
    }

    void select(int index, boolean publish) {
        Bitmap selected = index == PhotoWall.PHOTO ? home.customWall : image(home, asset(index));
        if (selected == null) {
            home.prefs.edit().putInt("wall", 0).apply();
            select(0, true);
            return;
        }
        final Bitmap frame = selected;
        wall = frame;
        low = Bitmap.createScaledBitmap(wall, 15, 32, true);
        invalidate();
        if (publish) {
            Context app = home.getApplicationContext();
            disk.execute(() -> {
                try {
                    WallpaperManager service = app.getSystemService(WallpaperManager.class);
                    if (service.isWallpaperSupported() && service.isSetWallpaperAllowed()) {
                        service.setBitmap(frame, null, false, WallpaperManager.FLAG_SYSTEM);
                        app.getSharedPreferences("home", 0).edit().putInt("published", index).apply();
                    }
                } catch (IOException | RuntimeException failure) {
                    Log.w("BndroidHome", "System wallpaper was unavailable", failure);
                }
            });
        }
    }

    @Override protected void onSizeChanged(int width, int height, int ow, int oh) {
        dim = new LinearGradient(0, 0, 0, height,
                new int[]{0x2a05122a, 0x08051131, 0x00071428, 0x36091632, 0x63081735},
                new float[]{0f, .29f, .47f, .68f, 1f}, Shader.TileMode.CLAMP);
    }

    @Override protected void onDraw(Canvas c) {
        if (wall == null) return;
        bounds.set(0, 0, getWidth(), getHeight());
        cover(crop, wall, getWidth(), getHeight());
        paint.setShader(null);
        paint.setColor(Color.WHITE);
        c.drawBitmap(wall, crop, bounds, paint);
        paint.setShader(dim);
        c.drawRect(bounds, paint);
        if (wall == home.customWall) c.drawColor(0x46081222);
    }

    View glass() {
        return new View(home) {
            private final Paint brush = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
            private final Rect source = new Rect();
            private final RectF panel = new RectF();
            private final android.graphics.Path clip = new android.graphics.Path();
            private LinearGradient tint;

            @Override protected void onSizeChanged(int w, int h, int ow, int oh) {
                float r = home.px(29);
                panel.set(.75f, .75f, w-.75f, h-.75f);
                clip.reset();
                clip.addRoundRect(panel, r, r, android.graphics.Path.Direction.CW);
                tint = new LinearGradient(0, 0, w, h,
                        new int[]{0x75b4c8e6,0x4761799c,0x608299be},
                        new float[]{0, .55f, 1}, Shader.TileMode.CLAMP);
            }

            @Override protected void onDraw(Canvas c) {
                c.save();
                c.clipPath(clip);
                brush.setStyle(Paint.Style.FILL);
                brush.setColor(Color.WHITE);
                brush.setShader(null);
                if (low != null && Wallpaper.this.getHeight() > 0) {
                    int w = Wallpaper.this.getWidth(), h = Wallpaper.this.getHeight();
                    int y = getTop(), x = getLeft();
                    cover(source, low, w, h);
                    c.drawBitmap(low, source, new Rect(-x, -y, w-x, h-y), brush);
                }
                c.drawColor(0x400c1834);
                brush.setShader(tint);
                c.drawPaint(brush);
                c.restore();
                brush.setShader(null);
                brush.setColor(0x72ffffff);
                brush.setStyle(Paint.Style.STROKE);
                brush.setStrokeWidth(1.45f);
                c.drawPath(clip, brush);
            }
        };
    }
}
