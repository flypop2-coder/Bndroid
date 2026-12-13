package org.bndroid.counter;

import android.content.ComponentName;
import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.content.pm.PackageManager;
import android.content.pm.ProviderInfo;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.Looper;
import android.os.Process;
import android.os.ParcelFileDescriptor;
import java.io.FileNotFoundException;

/** Private, read-only provider initialized by ActivityThread before Application.onCreate. */
public final class StartupProvider extends ContentProvider {
    static final String AUTHORITY = "org.bndroid.counter.startup";
    static final Uri URI = Uri.parse("content://" + AUTHORITY + "/label");
    private String label;

    @Override public boolean onCreate() {
        Context context = getContext();
        if (context == null || Looper.myLooper() != Looper.getMainLooper())
            throw new IllegalStateException("Unexpected provider context");
        try {
            ProviderInfo info = context.getPackageManager().getProviderInfo(
                    new ComponentName(context, StartupProvider.class), PackageManager.GET_META_DATA);
            if (info.exported || !AUTHORITY.equals(info.authority) || info.applicationInfo.uid != Process.myUid()
                    || info.metaData == null || info.metaData.getInt("label") != R.string.label)
                throw new IllegalStateException("Provider metadata unavailable");
            label = context.getString(info.metaData.getInt("label"));
            return true;
        } catch (PackageManager.NameNotFoundException failure) {
            throw new IllegalStateException(failure);
        }
    }

    @Override public Cursor query(Uri uri, String[] projection, String selection,
                                  String[] args, String sortOrder) {
        if (!URI.equals(uri) || label == null || projection != null || selection != null
                || args != null || sortOrder != null) throw new IllegalArgumentException();
        MatrixCursor cursor = new MatrixCursor(new String[] {"label", "pid"}, 1);
        cursor.addRow(new Object[] {label, Process.myPid()});
        return cursor;
    }

    @Override public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        if (!"r".equals(mode) || !CountCard.matches(uri)) throw new FileNotFoundException();
        return openPipeHelper(uri, "image/png", null, uri.getLastPathSegment(),
                (out, selected, mime, options, number) -> CountCard.write(out, label, number));
    }

    @Override public String getType(Uri uri) {
        if (CountCard.matches(uri)) return "image/png";
        return URI.equals(uri) ? "vnd.android.cursor.item/vnd.bndroid.label" : null;
    }

    @Override public Uri insert(Uri uri, ContentValues values) {
        throw new UnsupportedOperationException();
    }

    @Override public int delete(Uri uri, String selection, String[] args) {
        throw new UnsupportedOperationException();
    }

    @Override public int update(Uri uri, ContentValues values, String selection, String[] args) {
        throw new UnsupportedOperationException();
    }
}
