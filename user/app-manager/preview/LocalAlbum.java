package org.bndroid.preview;

import android.content.ContentProvider;
import android.content.ContentResolver;
import android.content.ContentValues;
import android.content.Context;
import android.content.pm.PackageManager;
import android.content.pm.ProviderInfo;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.graphics.BitmapFactory;
import android.net.Uri;
import android.os.Bundle;
import android.os.CancellationSignal;
import android.os.ParcelFileDescriptor;
import android.os.Process;
import android.provider.MediaStore;
import android.util.Log;
import java.io.File;
import java.io.FileNotFoundException;
import java.util.ArrayList;
import java.util.Locale;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/** The only album in this volume consists of explicitly staged, read-only snapshots. */
public final class LocalAlbum extends ContentProvider {
    private static final String TAG = "bndroid-preview";
    private static final Pattern PATH = Pattern.compile(
            "/(?:external|external_primary)/(images/media|file|video/media|audio/media)(?:/([1-9][0-9]{0,8}))?");
    private static final Pattern ORDER = Pattern.compile(
            "(_id|_display_name|_size|date_modified|date_added|datetaken|_data)\\s*(asc|desc)?(?:\\s+limit\\s+([0-9]{1,6}))?");
    private static final String[] COLUMNS = {"_id", "_display_name", "_size", "_data", "mime_type", "media_type",
            "width", "height", "bucket_id", "bucket_display_name", "relative_path", "volume_name",
            "date_added", "date_modified", "datetaken"};
    private final AtomicBoolean queried = new AtomicBoolean();
    private final long imported = System.currentTimeMillis();
    private final File[] files;
    private final String[] types;
    private final int[] widths, heights;

    private LocalAlbum(Bundle options) {
        types = options.getStringArray("photoTypes");
        String[] paths = options.getStringArray("photoPaths");
        long[] lengths = options.getLongArray("photoSizes");
        if (types == null || paths == null || lengths == null || types.length < 1 || types.length > 8
                || types.length != paths.length || types.length != lengths.length)
            throw new IllegalStateException("Invalid temporary album");
        widths = new int[types.length];
        heights = new int[types.length];
        files = new File[types.length];
        for (int i = 0; i < types.length; i++) {
            if (!paths[i].matches("/storage/emulated/0/Pictures/Bndroid/Photo_0[1-8]\\.(jpg|png|webp|gif)"))
                throw new IllegalStateException("Invalid image path");
            File file = files[i] = new File(paths[i]);
            if (!file.isFile() || file.length() != lengths[i] || file.canWrite())
                throw new IllegalStateException("Image mount must be read only");
            BitmapFactory.Options bounds = new BitmapFactory.Options();
            bounds.inJustDecodeBounds = true;
            BitmapFactory.decodeFile(file.getPath(), bounds);
            if (bounds.outWidth <= 0 || bounds.outHeight <= 0 || !types[i].equals(bounds.outMimeType))
                throw new IllegalStateException("Unreadable photo at slot " + i);
            widths[i] = bounds.outWidth;
            heights[i] = bounds.outHeight;
        }
    }

    static void install(Context context, Bundle options) {
        ProviderInfo info = options.getParcelable("album", ProviderInfo.class);
        int grants = options.getInt("mediaGrants");
        if (info == null || !LocalAlbum.class.getName().equals(info.name) || info.exported
                || !"media".equals(info.authority) || info.applicationInfo.uid != Process.myUid()
                || !context.getPackageName().equals(info.packageName) || ((grants & ~7) != 0 || (grants & 1) == 0)
                || context.checkSelfPermission(android.Manifest.permission.READ_MEDIA_IMAGES) != PackageManager.PERMISSION_GRANTED
                || (context.checkSelfPermission(android.Manifest.permission.READ_MEDIA_VIDEO)
                    == PackageManager.PERMISSION_GRANTED) != ((grants & 2) != 0)
                || (context.checkSelfPermission(android.Manifest.permission.ACCESS_MEDIA_LOCATION)
                    == PackageManager.PERMISSION_GRANTED) != ((grants & 4) != 0))
            throw new IllegalStateException("Invalid album permission");
        LocalAlbum local = new LocalAlbum(options);
        local.attachInfo(context, info);
        LocalProvider.publish(local, context, info);
        Log.i(TAG, "PREVIEW_ALBUM_READY count=" + local.files.length + " grants=" + grants);
    }

    @Override public boolean onCreate() { return true; }

    private Matcher resolve(Uri uri) {
        if (!"content".equals(uri.getScheme()) || !"media".equals(uri.getEncodedAuthority())
                || uri.getFragment() != null || uri.getEncodedPath() == null) return null;
        Matcher matcher = PATH.matcher(uri.getEncodedPath());
        return matcher.matches() ? matcher : null;
    }

    private int index(Matcher m) {
        if (m == null || m.group(1).startsWith("video") || m.group(1).startsWith("audio")) return -2;
        if (m.group(2) == null) return -1;
        int id = Integer.parseInt(m.group(2));
        return id <= files.length ? id - 1 : -2;
    }

    @Override public String getType(Uri uri) {
        Matcher m = resolve(uri);
        int i = index(m);
        if (i == -2) return null;
        if (i >= 0) return types[i];
        return "file".equals(m.group(1)) ? "vnd.android.cursor.dir/file" : MediaStore.Images.Media.CONTENT_TYPE;
    }

    @Override public Cursor query(Uri uri, String[] cols, String where, String[] args, String order) {
        return select(uri, cols, where, args, order, 0, files.length);
    }

    @Override public Cursor query(Uri uri, String[] cols, Bundle b, CancellationSignal cancel) {
        if (cancel != null) cancel.throwIfCanceled();
        if (b == null) b = Bundle.EMPTY;
        String sort = b.getString(ContentResolver.QUERY_ARG_SQL_SORT_ORDER);
        String[] keys = b.getStringArray(ContentResolver.QUERY_ARG_SORT_COLUMNS);
        if (sort == null && keys != null && keys.length > 0) {
            sort = keys[0] + (b.getInt(ContentResolver.QUERY_ARG_SORT_DIRECTION)
                    == ContentResolver.QUERY_SORT_DIRECTION_DESCENDING ? " desc" : " asc");
        }
        int limit = b.getInt(ContentResolver.QUERY_ARG_LIMIT, files.length);
        String sqlLimit = b.getString(ContentResolver.QUERY_ARG_SQL_LIMIT);
        if (sqlLimit != null) limit = sqlLimit.matches("[0-9]{1,6}") ? Integer.parseInt(sqlLimit) : 0;
        return select(uri, cols, b.getString(ContentResolver.QUERY_ARG_SQL_SELECTION),
                b.getStringArray(ContentResolver.QUERY_ARG_SQL_SELECTION_ARGS), sort,
                b.getInt(ContentResolver.QUERY_ARG_OFFSET), limit);
    }

    private Cursor select(Uri uri, String[] cols, String where, String[] args, String order, int skip, int limit) {
        if (cols == null) cols = COLUMNS.clone();
        if (cols.length > 128) throw new IllegalArgumentException("Projection too wide");
        MatrixCursor cursor = new MatrixCursor(cols, files.length);
        int item = index(resolve(uri));
        if (item == -2 || skip < 0 || skip >= files.length || limit <= 0) return cursor;
        ArrayList<Integer> ids = new ArrayList<>();
        for (int i = 0; i < files.length; i++)
            if ((item < 0 || item == i) && AlbumFilter.matches(where, args, i + 1, files[i].getPath(), types[i]))
                ids.add(i);
        if (order != null && order.length() <= 128) {
            Matcher m = ORDER.matcher(order.trim().toLowerCase(Locale.ROOT));
            if (m.matches()) {
                if ("_size".equals(m.group(1))) ids.sort((a,b) -> Long.compare(files[a].length(), files[b].length()));
                if ("desc".equals(m.group(2))) java.util.Collections.reverse(ids);
                if (m.group(3) != null) limit = Math.min(limit, Integer.parseInt(m.group(3)));
            }
        }
        for (int pos = skip; pos < ids.size() && cursor.getCount() < limit; pos++) {
            int i = ids.get(pos);
            MatrixCursor.RowBuilder row = cursor.newRow();
            for (String key : cols) row.add(value(key, i));
        }
        if (cursor.getCount() > 0 && queried.compareAndSet(false, true))
            Log.i(TAG, "PREVIEW_ALBUM_QUERY rows=" + cursor.getCount());
        return cursor;
    }

    private Object value(String key, int i) {
        File file = files[i];
        if (key == null) return null;
        switch (key) {
            case "_id": return (long)i + 1;
            case "_data": return file.getPath();
            case "mime_type": return types[i];
            case "_display_name": return file.getName();
            case "title": return file.getName().split("\\.")[0];
            case "_size": return file.length();
            case "media_type": return 1;
            case "width": return widths[i];
            case "height": return heights[i];
            case "bucket_display_name": return "Bndroid";
            case "bucket_id": return AlbumFilter.bucket(file.getPath());
            case "relative_path": return "Pictures/Bndroid/";
            case "volume_name": return "external_primary";
            case "datetaken": return null;
            case "date_added": case "date_modified": return imported / 1000;
            case "is_trashed": case "is_pending": case "is_favorite": case "orientation": return 0;
            default: return null;
        }
    }

    @Override public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        int i = index(resolve(uri));
        if (i < 0 || !"r".equals(mode)) throw new FileNotFoundException("Read-only photo item required");
        ParcelFileDescriptor fd = ParcelFileDescriptor.open(files[i], ParcelFileDescriptor.MODE_READ_ONLY);
        Log.i(TAG, "PREVIEW_ALBUM_OPEN id=" + (i + 1));
        return fd;
    }

    @Override public Uri insert(Uri uri, ContentValues values) { throw new UnsupportedOperationException("Read only"); }
    @Override public int update(Uri uri, ContentValues values, String where, String[] args) { return 0; }
    @Override public int delete(Uri uri, String where, String[] args) { return 0; }
}
