package org.bndroid.preview;

import android.content.Context;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.ImageDecoder;
import android.graphics.Paint;
import android.graphics.Rect;
import android.net.Uri;
import android.util.AtomicFile;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.ByteBuffer;

/** Only a center-cropped, flattened preview is retained on the disposable device. */
final class PhotoWall {
    static final int PICK = 105;
    static final int PHOTO = 2;
    private static final int INPUT_LIMIT = 12 * 1024 * 1024;
    private static final int WIDTH = 720, HEIGHT = 1600;

    static Intent pick() {
        return new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
                .setType("image/*").putExtra(Intent.EXTRA_LOCAL_ONLY, true)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
    }

    private static AtomicFile file(Context context) {
        return new AtomicFile(new File(context.getFilesDir(), "wall.png"));
    }

    static Bitmap read(Context context) {
        if (!file(context).getBaseFile().isFile()) return null;
        try (FileInputStream stream = file(context).openRead()) {
            return BitmapFactory.decodeStream(stream);
        } catch (IOException | RuntimeException unavailable) {
            return null;
        }
    }

    static Bitmap decode(Context context, Uri uri) throws IOException {
        if (uri == null || !"content".equals(uri.getScheme()) || uri.getAuthority() == null)
            throw new IOException("Choose a local image");
        return decode(context.getContentResolver().openInputStream(uri));
    }

    static Bitmap decode(InputStream sourceStream) throws IOException {
        ByteArrayOutputStream data = new ByteArrayOutputStream();
        try (InputStream in = sourceStream) {
            if (in == null) throw new IOException("No image data");
            byte[] buffer = new byte[32768];
            int count;
            while ((count = in.read(buffer)) > 0) {
                if (count > INPUT_LIMIT-data.size()) throw new IOException("Image is too large");
                data.write(buffer, 0, count);
            }
        }
        // ImageDecoder applies the encoded image orientation before cropping.
        Bitmap source = ImageDecoder.decodeBitmap(
                ImageDecoder.createSource(ByteBuffer.wrap(data.toByteArray())),
                (decoder, info, input) -> {
                    int w = info.getSize().getWidth(), h = info.getSize().getHeight();
                    if (w < 1 || h < 1 || Math.max(w, h) > 16384 || (long)w*h > 64000000)
                        throw new IllegalArgumentException("Image dimensions");
                    double ratio = Math.min(1, 2560d/Math.max(w, h));
                    decoder.setAllocator(ImageDecoder.ALLOCATOR_SOFTWARE);
                    decoder.setTargetSize(Math.max(1, (int)(w*ratio)), Math.max(1, (int)(h*ratio)));
                });
        Bitmap result = Bitmap.createBitmap(WIDTH, HEIGHT, Bitmap.Config.ARGB_8888);
        Canvas c = new Canvas(result);
        c.drawColor(Color.rgb(16, 28, 58));
        Rect crop = new Rect();
        Wallpaper.cover(crop, source, WIDTH, HEIGHT);
        c.drawBitmap(source, crop, new Rect(0, 0, WIDTH, HEIGHT), new Paint(Paint.FILTER_BITMAP_FLAG));
        source.recycle();
        return result;
    }

    static void save(Context context, Bitmap selected) throws IOException {
        AtomicFile file = file(context);
        FileOutputStream output = file.startWrite();
        try {
            if (!selected.compress(Bitmap.CompressFormat.PNG, 100, output))
                throw new IOException("Wallpaper encoding failed");
            file.finishWrite(output);
        } catch (IOException | RuntimeException error) {
            file.failWrite(output);
            throw error;
        }
    }
}
