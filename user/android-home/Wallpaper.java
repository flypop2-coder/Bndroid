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
        return index == PRISM ? "prism.webp" : index == 1 ? "coast.webp" : "alpine.webp";
    }

    static final int PRISM = 3;

    static void cover(Rect crop, Bitmap bitmap, int width, int height) {
        Glass.cover(crop, bitmap, width, height);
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
        low = Glass.diffuse(wall);
        invalidate();
        if (publish && !home.previewOnly()) {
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

    private final Glass lens = new Glass();

    void drawGlass(Canvas c, RectF panel, float radius, int x, int y, int tint, int base) {
        lens.panel(c, panel, radius, getResources().getDisplayMetrics().density, low,
                getWidth(), getHeight(), x, y, tint, base + Math.round(home.appearance.density*1.28f));
    }

    void frost(Canvas canvas) {
        if (low == null) return;
        int w = getWidth(), h = getHeight();
        cover(crop, low, w, h);
        bounds.set(0, 0, w, h);
        paint.setShader(null);
        paint.setColor(Color.WHITE);
        canvas.drawBitmap(low, crop, bounds, paint);
    }

    /** Wrap the content in a lens. A background child with MATCH_PARENT
     * would request the entire viewport when a list measures with AT_MOST. */
    android.widget.FrameLayout sheet(float radius, int tint, int base) {
        return new android.widget.FrameLayout(home) {
            private final RectF panel = new RectF();
            private final int[] at = new int[2];
            { setWillNotDraw(false); }
            @Override protected void onDraw(Canvas c) {
                panel.set(0, 0, getWidth(), getHeight());
                getLocationInWindow(at);
                drawGlass(c, panel, home.px(radius), at[0], at[1], tint, base);
            }
        };
    }

    View glass(float radius, int tint, int base) {
        return sheet(radius,tint,base);
    }
}
