package org.bndroid.preview;

import android.content.SharedPreferences;
import android.graphics.ColorMatrix;
import android.graphics.ColorMatrixColorFilter;
import android.graphics.ColorFilter;
import android.graphics.Paint;

/** Launcher-only preferences. AndroidBox defaults to a disposable in-memory instance. */
final class Appearance {
    static final int LIGHT = 0, DARK = 1, CLEAR = 2, TINTED = 3;
    private final SharedPreferences prefs;
    int style, density, hue;
    boolean large, reduced, widgets;
    private ColorFilter filter;

    Appearance() {
        prefs = null;
        hue = 205;
        density = 24;
        widgets = true;
    }

    Appearance(SharedPreferences prefs) {
        this.prefs = prefs;
        style = Math.max(0, Math.min(TINTED, prefs.getInt("icons", LIGHT)));
        density = Math.max(0, Math.min(100, prefs.getInt("density", 24)));
        hue = Math.max(0, Math.min(359, prefs.getInt("hue", 205)));
        large = prefs.getBoolean("large", false);
        reduced = prefs.getBoolean("reduced", false);
        widgets = prefs.getBoolean("widgets", true);
        colors();
    }

    void save() {
        colors();
        if (prefs == null) return;
        prefs.edit().putInt("icons", style).putInt("density", density)
                .putBoolean("large", large).putBoolean("reduced", reduced)
                .putBoolean("widgets", widgets).putInt("hue", hue).apply();
    }

    // Transform only icon pixels inside their mask. The transparent finish
    // uses the luminance of the artwork as its opacity on a real glass plate.
    private void colors() {
        if (style == LIGHT) { filter = null; return; }
        if (style == DARK) {
            ColorMatrix matrix = new ColorMatrix();
            matrix.setSaturation(1.14f);
            matrix.postConcat(new ColorMatrix(new float[]{
                .465f, -1.10f, -.112f, 0, 218,
                -.345f, -.29f, -.112f, 0, 224,
                -.345f, -1.10f, .698f, 0, 234,
                0, 0, 0, 1, 0
            }));
            filter = new ColorMatrixColorFilter(matrix);
        } else if (style == CLEAR) {
            filter = new ColorMatrixColorFilter(new float[]{
                .33f, .85f, .12f, 0, -40,
                .33f, .85f, .12f, 0, -35,
                .33f, .85f, .12f, 0, -24,
                0, 0, 0, .73f, 0
            });
        } else {
            int rgb = android.graphics.Color.HSVToColor(new float[]{hue, .61f, 1f});
            float[] data = new float[20];
            for (int i = 0; i < 3; ++i) {
                float tone = ((rgb >> (16-8*i)) & 255)/255f;
                int at = 5*i;
                data[at] = .28f*tone;
                data[at+1] = .86f*tone;
                data[at+2] = .12f*tone;
                data[at+4] = 9 - 21*tone;
            }
            data[18] = 1;
            filter = new ColorMatrixColorFilter(data);
        }
    }

    void finish(Paint layer) {
        layer.setColorFilter(filter);
    }
}
