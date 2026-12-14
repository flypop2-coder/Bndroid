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
import java.util.List;

/** Each grant opens exactly the staged item named by the original Android URI. */
public final class LocalFile extends ContentProvider {
    static final String AUTHORITY = "org.bndroid.transfer.inbox";
    static final int MAX_INPUT = 1024 * 1024 * 1024;
    static final class Item {
        final File input;
        final String mime, name;
        final long length;
        Item(File input, JSONObject manifest) throws JSONException {
            this.input = input;
            mime = manifest.getString("mime");
            name = manifest.getString("name");
            length = manifest.getLong("size");
        }
    }

    static File path(Context owner, String slot, boolean content) {
        if (slot == null || !slot.matches("[a-f0-9]{32}"))
            throw new IllegalArgumentException("Missing transfer slot");
        return new File(owner.getFilesDir(), (content ? "file-" : "request-") + slot);
    }

    static JSONObject config(Context owner, String slot) throws IOException, JSONException {
        try (InputStream input = new FileInputStream(path(owner, slot, false))) {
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

    static Uri address(JSONObject input, String slot) throws JSONException {
        return new Uri.Builder().scheme("content").authority(AUTHORITY)
                .appendPath("file").appendPath(slot).appendPath(input.getString("name")).build();
    }

    @Override public boolean onCreate() { return true; }

    private Item approved(Uri uri) {
        List<String> parts = uri.getPathSegments();
        if (parts.size() != 3 || !"file".equals(parts.get(0))) return null;
        try {
            String slot = parts.get(1);
            JSONObject source = config(getContext(), slot);
            if (!"file".equals(source.getString("kind")) || !uri.equals(address(source, slot))) return null;
            Item item = new Item(path(getContext(), slot, true), source);
            if (item.length <= 0 || item.length > MAX_INPUT || item.input.length() != item.length) return null;
            return item;
        } catch (IOException | JSONException | IllegalArgumentException invalid) {
            return null;
        }
    }

    @Override public String getType(Uri uri) {
        Item item = approved(uri);
        return item == null ? null : item.mime;
    }

    @Override public Cursor query(Uri uri, String[] fields, String selection, String[] args, String order) {
        Item item = approved(uri);
        if (item == null) return null;
        if (fields == null) fields = new String[]{OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE};
        if (fields.length > 128) throw new IllegalArgumentException("Projection too wide");
        MatrixCursor result = new MatrixCursor(fields, 1);
        MatrixCursor.RowBuilder row = result.newRow();
        for (String key : fields) {
            if (OpenableColumns.DISPLAY_NAME.equals(key)) row.add(item.name);
            else if (OpenableColumns.SIZE.equals(key)) row.add(item.length);
            else if ("mime_type".equals(key)) row.add(item.mime);
            else if ("flags".equals(key)) row.add(0);
            else if ("_id".equals(key)) row.add(1);
            else row.add(null);
        }
        return result;
    }

    @Override public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        Item item = approved(uri);
        if (item == null || !"r".equals(mode)) throw new FileNotFoundException("No readable item");
        return ParcelFileDescriptor.open(item.input, ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override public Uri insert(Uri uri, ContentValues values) { throw new UnsupportedOperationException(); }
    @Override public int delete(Uri uri, String where, String[] args) { throw new UnsupportedOperationException(); }
    @Override public int update(Uri uri, ContentValues values, String where, String[] args) {
        throw new UnsupportedOperationException();
    }
}
