package org.bndroid.counter;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.Shader;
import android.graphics.Typeface;
import android.net.Uri;
import android.os.ParcelFileDescriptor;

import java.io.IOException;
import java.io.OutputStream;

/** Render the number selected at share time, even if the counter changes later. */
final class CountCard {
    private CountCard() {}

    static Uri uri(int value) {
        return Uri.parse("content://" + StartupProvider.AUTHORITY + "/card/" + value);
    }

    static boolean matches(Uri uri) {
        if (uri == null || uri.getLastPathSegment() == null) return false;
        try {
            int count = Integer.parseInt(uri.getLastPathSegment());
            return count >= 0 && uri.equals(uri(count));
        } catch (NumberFormatException invalid) {
            return false;
        }
    }

    static void write(ParcelFileDescriptor output, String label, String value) {
        Bitmap bitmap = Bitmap.createBitmap(1200, 540, Bitmap.Config.ARGB_8888);
        try (OutputStream stream = new ParcelFileDescriptor.AutoCloseOutputStream(output)) {
            Canvas canvas = new Canvas(bitmap);
            Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.DITHER_FLAG);
            paint.setShader(new LinearGradient(120, 80, 1100, 500,
                    new int[]{0xff092d3c, 0xff126264, 0xff60c1a4}, null, Shader.TileMode.CLAMP));
            canvas.drawPaint(paint);
            paint.setShader(null);
            for (int i = 1; i <= 56; i++) {
                paint.setColor(i % 3 == 0 ? 0x88ffffff : 0x4affffff);
                canvas.drawCircle(540 + i * 157 % 666, i * 93 % 306, i % 3 + 1, paint);
            }
            paint.setColor(0xffffdf96);
            canvas.drawCircle(925, 186, 92, paint);
            paint.setColor(0x37ffffff);
            paint.setStyle(Paint.Style.STROKE);
            paint.setStrokeWidth(2);
            for (int radius = 112; radius <= 212; radius += 25) canvas.drawCircle(925, 186, radius, paint);
            paint.setStyle(Paint.Style.FILL);
            int[] hills = {0xff68b9a5, 0xff269382, 0xff0b6966, 0xff08484e};
            for (int i = 0; i < hills.length; i++) {
                Path path = new Path();
                path.moveTo(200 * i, 554);
                path.cubicTo(534, 530, 728 + 66 * i, 112 + 79 * i, 961, 237 + 69 * i);
                path.quadTo(1080, 292 + i * 35, 1200, 137 + i * 74);
                path.lineTo(1200, 540);
                path.close();
                paint.setColor(hills[i]);
                canvas.drawPath(path, paint);
            }
            paint.setColor(0xffb4efdb);
            paint.setTextSize(51);
            paint.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
            canvas.drawText(label, 76, 122, paint);
            paint.setColor(0xffffffff);
            paint.setTextSize(231);
            paint.setTypeface(Typeface.create("sans-serif", Typeface.BOLD));
            if (paint.measureText(value) > 556) paint.setTextSize(231 * 556 / paint.measureText(value));
            canvas.drawText(value, 62, 360, paint);
            if (!bitmap.compress(Bitmap.CompressFormat.PNG, 100, stream)) throw new IOException();
        } catch (IOException cancelled) {
            // The chooser may close its end before rendering finishes.
        } finally {
            bitmap.recycle();
        }
    }
}
