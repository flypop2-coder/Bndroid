package org.bndroid.transfer;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;

import org.json.JSONException;
import org.json.JSONObject;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;

/** The single read-only input lives in the temporary app’s private data directory. */
public final class LocalFile extends ContentProvider {
    static final String AUTHORITY = "org.bndroid.transfer.inbox";
    private static final int MAX_INPUT = 8 * 1024 * 1024;
    private Uri item;
    private String mime, name;
    private long length;

    static JSONObject config(Context owner) throws IOException, JSONException {
        try (InputStream input = new FileInputStream(new File(owner.getFilesDir(), "request.json"))) {
            return new JSONObject(new String(read(input, 65536), StandardCharsets.UTF_8));
        }
    }

    static byte[] read(InputStream input, int max) throws IOException {
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        byte[] buffer = new byte[16384];
        int count;
        while ((count = input.read(buffer)) > 0) {
            if (count > max - bytes.size()) throw new IOException("File too large");
            bytes.write(buffer, 0, count);
        }
        if (bytes.size() == 0) throw new IOException("Empty input");
        return bytes.toByteArray();
    }

    static Uri address(JSONObject input) throws JSONException {
        return new Uri.Builder().scheme("content").authority(AUTHORITY)
                .appendPath("file").appendPath(input.getString("name")).build();
    }

    @Override public boolean onCreate() { return true; }

    private synchronized boolean approved(Uri uri) {
        if (item != null) return item.equals(uri);
        try {
            JSONObject source = config(getContext());
            if (source.has("name")) {
                mime = source.getString("mime");
                name = source.getString("name");
                length = source.getLong("size");
                if (length > 0 && length <= MAX_INPUT) item = address(source);
            }
            return item != null && item.equals(uri);
        } catch (IOException | JSONException invalid) {
            return false;
        }
    }

    @Override public String getType(Uri uri) { return approved(uri) ? mime : null; }

    @Override public Cursor query(Uri uri, String[] fields, String selection, String[] args, String order) {
        if (!approved(uri)) return null;
        if (fields == null) fields = new String[]{OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE};
        if (fields.length > 128) throw new IllegalArgumentException("Projection too wide");
        MatrixCursor result = new MatrixCursor(fields, 1);
        MatrixCursor.RowBuilder row = result.newRow();
        for (String key : fields) {
            if (OpenableColumns.DISPLAY_NAME.equals(key)) row.add(name);
            else if (OpenableColumns.SIZE.equals(key)) row.add(length);
            else if ("mime_type".equals(key)) row.add(mime);
            else if ("flags".equals(key)) row.add(0);
            else if ("_id".equals(key)) row.add(1);
            else row.add(null);
        }
        return result;
    }

    @Override public synchronized ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        if (!approved(uri) || !"r".equals(mode)) throw new FileNotFoundException("No readable item");
        File input = new File(getContext().getFilesDir(), "input.dat");
        if (input.length() != length) throw new FileNotFoundException("Invalid input");
        return ParcelFileDescriptor.open(input, ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override public Uri insert(Uri uri, ContentValues values) { throw new UnsupportedOperationException(); }
    @Override public int delete(Uri uri, String where, String[] args) { throw new UnsupportedOperationException(); }
    @Override public int update(Uri uri, ContentValues values, String where, String[] args) {
        throw new UnsupportedOperationException();
    }
}
