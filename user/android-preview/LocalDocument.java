package org.bndroid.preview;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.content.pm.ProviderInfo;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.Bundle;
import android.os.ParcelFileDescriptor;
import android.os.Process;
import android.provider.MediaStore;
import android.content.pm.PackageManager;
import android.provider.OpenableColumns;
import android.util.Log;
import java.io.File;
import java.io.FileNotFoundException;
import java.util.concurrent.atomic.AtomicBoolean;

/** A single, seekable read-only file. A URI or projection never selects a path. */
public final class LocalDocument extends ContentProvider {
    private static final String TAG = "bndroid-preview";
    private static final String AUTHORITY = "org.bndroid.session.files";
    private static final File SNAPSHOT = new File("/system/etc/bndroid-document.bin");
    private final AtomicBoolean opened = new AtomicBoolean();
    private final String label, mime, digest;
    private final Uri item;
    private final long size;
    private final int mediaGrants;
    private final boolean image;
    private final AtomicBoolean queried = new AtomicBoolean();

    private LocalDocument(Bundle options) {
        label = options.getString("documentName");
        mime = options.getString("documentType");
        digest = options.getString("documentDigest");
        item = Uri.parse(options.getString("documentUri"));
        size = options.getLong("documentSize");
        mediaGrants = options.getInt("mediaGrants");
        image = mime.startsWith("image/");
        if (!AUTHORITY.equals(item.getAuthority()) || !"content".equals(item.getScheme())
                || size <= 0 || size != SNAPSHOT.length() || !digest.matches("[0-9a-f]{64}"))
            throw new IllegalStateException("Invalid document snapshot");
    }

    static void install(Context context, Bundle options) {
        ProviderInfo info = options.getParcelable("document", ProviderInfo.class);
        int grants = options.getInt("mediaGrants");
        String authorities = grants == 0 ? AUTHORITY : AUTHORITY + ";media";
        if (info == null || !LocalDocument.class.getName().equals(info.name) || info.exported
                || !authorities.equals(info.authority) || info.applicationInfo.uid != Process.myUid()
                || !context.getPackageName().equals(info.packageName))
            throw new IllegalStateException("Invalid document provider");
        LocalDocument local = new LocalDocument(options);
        if (grants != 0) {
            String[] permissions = {android.Manifest.permission.READ_MEDIA_IMAGES, android.Manifest.permission.READ_MEDIA_VIDEO};
            for (int i = 0; i < permissions.length; ++i) {
                boolean granted = context.checkSelfPermission(permissions[i]) == PackageManager.PERMISSION_GRANTED;
                if (granted != ((grants & (1 << i)) != 0))
                    throw new IllegalStateException("Inconsistent media read grants");
            }
        }
        local.attachInfo(context, info);
        LocalProvider.publish(local, context, info);
        Log.i(TAG, "PREVIEW_DOCUMENT_READY bytes=" + local.size + " sha256=" + local.digest
                + " name_sha256=" + Flow.digest(local.label) + " mime=" + local.mime
                + (grants == 0 ? "" : " media=" + grants));
    }

    @Override public boolean onCreate() { return true; }

    private boolean media(Uri uri) {
        return mediaGrants != 0 && "content".equals(uri.getScheme()) && "media".equals(uri.getAuthority())
                && uri.getFragment() == null;
    }

    private String collection(Uri uri) {
        if (!media(uri)) return null;
        String path = uri.getEncodedPath();
        if (path == null || !path.matches("/(external|external_primary)/(images/media|video/media|file)(/[0-9]+)?"))
            return null;
        return path;
    }

    private boolean member(Uri uri) {
        String path = collection(uri);
        return path != null && (path.contains("/file") || path.contains(image ? "/images/" : "/video/"))
                && (!path.matches(".*/[0-9]+") || path.endsWith("/1"));
    }

    private boolean readable(Uri uri) {
        return item.equals(uri) || (member(uri) && uri.getPath().endsWith("/1"));
    }

    @Override public String getType(Uri uri) {
        if (readable(uri)) return mime;
        String path = collection(uri);
        if (path == null || path.matches(".*/[0-9]+")) return null;
        if (path.contains("/images/")) return MediaStore.Images.Media.CONTENT_TYPE;
        if (path.contains("/video/")) return MediaStore.Video.Media.CONTENT_TYPE;
        return "vnd.android.cursor.dir/file";
    }

    private boolean matches(String selection, String[] args) {
        if (selection == null || selection.trim().isEmpty()) return args == null || args.length == 0;
        if (selection.length() > 512) return false;
        String clause = selection.trim().replace(" ", "").toLowerCase(java.util.Locale.ROOT);
        if ("_id=1".equals(clause)) return args == null || args.length == 0;
        if (args == null || args.length != 1) return false;
        if ("_id=?".equals(clause)) return "1".equals(args[0]);
        if ("_display_name=?".equals(clause)) return label.equals(args[0]);
        if ("mime_type=?".equals(clause)) return mime.equals(args[0]);
        if ("media_type=?".equals(clause)) return (image ? "1" : "3").equals(args[0]);
        return false;
    }

    @Override public Cursor query(Uri uri, String[] projection, String selection, String[] args, String order) {
        boolean direct = item.equals(uri);
        if (!direct && !media(uri)) throw new IllegalArgumentException("Unknown document");
        if (projection == null) projection = direct ? new String[]{OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE}
                : new String[]{"_id", "_display_name", "_size", "mime_type", "media_type", "relative_path"};
        if (projection.length > 128) throw new IllegalArgumentException("Projection too wide");
        MatrixCursor cursor = new MatrixCursor(projection, 1);
        if ((!direct && !member(uri)) || !matches(selection, args)) return cursor;
        if (!direct && queried.compareAndSet(false, true))
            Log.i(TAG, "PREVIEW_MEDIA_ROW id=1 type=" + (image ? "image" : "video"));
        MatrixCursor.RowBuilder row = cursor.newRow();
        for (String column : projection) {
            switch (column) {
                case OpenableColumns.DISPLAY_NAME: case "title": row.add(label); break;
                case OpenableColumns.SIZE: row.add(size); break;
                case "mime_type": row.add(mime); break;
                case "_id": row.add(1L); break;
                case "media_type": row.add(image ? 1 : 3); break;
                case "relative_path": row.add(image ? "Pictures/" : "Movies/"); break;
                case "bucket_display_name": row.add(image ? "Pictures" : "Movies"); break;
                case "volume_name": row.add("external_primary"); break;
                case "is_pending": case "is_trashed": case "is_favorite": row.add(0); break;
                default: row.add(null); break;
            }
        }
        return cursor;
    }

    @Override public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        if (!readable(uri) || !"r".equals(mode))
            throw new FileNotFoundException("Only the selected document can be opened for reading");
        ParcelFileDescriptor fd = ParcelFileDescriptor.open(SNAPSHOT, ParcelFileDescriptor.MODE_READ_ONLY);
        if (opened.compareAndSet(false, true))
            Log.i(TAG, "PREVIEW_DOCUMENT_OPEN mode=r sha256=" + digest);
        return fd;
    }

    @Override public Uri insert(Uri uri, ContentValues values) {
        throw new UnsupportedOperationException("Read-only document");
    }
    @Override public int update(Uri uri, ContentValues values, String where, String[] args) {
        throw new UnsupportedOperationException("Read-only document");
    }
    @Override public int delete(Uri uri, String where, String[] args) {
        throw new UnsupportedOperationException("Read-only document");
    }
}
