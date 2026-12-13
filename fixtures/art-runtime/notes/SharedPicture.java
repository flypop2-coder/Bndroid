package org.bndroid.notes;

import android.content.ClipData;
import android.content.ContentResolver;
import android.content.Intent;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import android.system.Os;
import android.system.OsConstants;
import android.util.Log;

import java.io.ByteArrayOutputStream;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.io.InputStream;

final class SharedPicture {
    private SharedPicture() {}

    static Bitmap read(ContentResolver resolver, Uri uri, Intent intent, Uri previous) throws IOException {
        String mime = intent.getType();
        if (!"content".equals(uri.getScheme()) || !mime.equals(resolver.getType(uri)))
            throw new IOException("Invalid image type");
        byte[] bytes;
        try (InputStream stream = resolver.openInputStream(uri)) {
            if (stream == null) throw new IOException();
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buffer = new byte[32768];
            for (int n; (n = stream.read(buffer)) != -1;) {
                if (n <= 0 || n > 6 * 1024 * 1024 - out.size()) throw new IOException();
                out.write(buffer, 0, n);
            }
            bytes = out.toByteArray();
        }
        BitmapFactory.Options options = new BitmapFactory.Options();
        options.inJustDecodeBounds = true;
        BitmapFactory.decodeByteArray(bytes, 0, bytes.length, options);
        int edge = Math.max(options.outWidth, options.outHeight);
        if (!mime.equals(options.outMimeType) || options.outWidth < 1 || options.outHeight < 1 || edge > 16384)
            throw new IOException();
        options.inJustDecodeBounds = false;
        options.inSampleSize = 1;
        while (edge / options.inSampleSize > 1440) options.inSampleSize *= 2;
        Bitmap bitmap = BitmapFactory.decodeByteArray(bytes, 0, bytes.length, options);
        if (bitmap == null) throw new IOException();
        if (BuildConfig.INBOX_CHECK) verify(resolver, uri, intent, bytes, previous);
        return bitmap;
    }

    // Only the automated two-APK demo probes access restrictions. Never
    // request a write handle for an arbitrary Android user's provider.
    private static void verify(ContentResolver resolver, Uri uri, Intent intent, byte[] data, Uri previous)
            throws IOException {
        ClipData clip = intent.getClipData();
        if (clip == null || clip.getItemCount() != 1 || !uri.equals(clip.getItemAt(0).getUri())
                || !"org.bndroid.session.inbox".equals(uri.getAuthority())
                || (intent.getFlags() & (Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                    | Intent.FLAG_GRANT_READ_URI_PERMISSION)) != Intent.FLAG_GRANT_READ_URI_PERMISSION)
            throw new IOException("Invalid SEND grant");
        if (new java.io.File("/system/etc/bndroid-document.bin").exists())
            throw new IOException("Leaked source document");
        String[] projection = {OpenableColumns.SIZE, OpenableColumns.DISPLAY_NAME};
        try (Cursor cursor = resolver.query(uri, projection, null, null, null)) {
            if (cursor == null || !cursor.moveToFirst() || cursor.getLong(0) != data.length
                    || cursor.getString(1).isEmpty() || cursor.moveToNext()) throw new IOException();
        }
        try (ParcelFileDescriptor first = resolver.openFileDescriptor(uri, "r");
             ParcelFileDescriptor second = resolver.openFileDescriptor(uri, "r")) {
            if (first == null || second == null || first.getStatSize() != data.length
                    || (Os.fcntlInt(first.getFileDescriptor(), OsConstants.F_GETFL, 0) & 3) != OsConstants.O_RDONLY
                    || Os.lseek(first.getFileDescriptor(), 12, OsConstants.SEEK_SET) != 12
                    || Os.lseek(second.getFileDescriptor(), 0, OsConstants.SEEK_CUR) != 0)
                throw new IOException("Non-independent handles");
        } catch (android.system.ErrnoException failure) {
            throw new IOException(failure);
        }
        reject(resolver, uri, "rw");
        reject(resolver, Uri.withAppendedPath(uri, "wrong"), "r");
        if (previous != null) reject(resolver, previous, "r");
        try {
            byte[] hash = java.security.MessageDigest.getInstance("SHA-256").digest(data);
            StringBuilder text = new StringBuilder();
            for (byte b : hash) text.append(String.format(java.util.Locale.ROOT, "%02x", b & 255));
            Log.i("bndroid-notes", "NOTE_INBOX_DIGEST sha256=" + text);
        } catch (java.security.NoSuchAlgorithmException failure) { throw new IOException(failure); }
        Log.i("bndroid-notes", "NOTE_INBOX_CHECK size=" + data.length + " previous=" + (previous == null ? 0 : 1));
    }

    private static void reject(ContentResolver resolver, Uri uri, String mode) throws IOException {
        try (ParcelFileDescriptor file = resolver.openFileDescriptor(uri, mode)) {
            if (file != null) throw new IOException("Unexpected access");
        } catch (FileNotFoundException | SecurityException expected) {}
    }
}
