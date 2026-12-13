package org.bndroid.bill;

import android.content.ComponentName;
import android.content.ContentProvider;
import android.content.ContentResolver;
import android.content.ContentValues;
import android.content.Context;
import android.content.pm.PackageManager;
import android.content.pm.ProviderInfo;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.Looper;
import android.util.Log;

/** One private draft. The process owns the snapshot, including any trailing decimal point. */
public final class DraftProvider extends ContentProvider {
    public static final Uri URI = Uri.parse("content://org.bndroid.bill.draft/current");
    private Amount draft;

    @Override public boolean onCreate() {
        Context context = getContext();
        if (context == null || context.getClassLoader() != Amount.class.getClassLoader()
                || getClass().getClassLoader() != Amount.class.getClassLoader()
                || Looper.myLooper() != Looper.getMainLooper())
            throw new IllegalStateException("Wrong draft provider context");
        try {
            ProviderInfo info = context.getPackageManager().getProviderInfo(
                    new ComponentName(context, DraftProvider.class), 0);
            if (info.exported || !"amount".equals(info.splitName) || !URI.getAuthority().equals(info.authority))
                throw new IllegalStateException("Invalid draft provider");
        } catch (PackageManager.NameNotFoundException error) {
            throw new IllegalStateException(error);
        }
        Log.i("bndroid-bill", "BILL_PROVIDER_OK split=amount");
        return true;
    }

    public static Amount load(ContentResolver resolver) {
        try (Cursor c = resolver.query(URI, null, null, null, null)) {
            if (c == null) throw new IllegalStateException("Missing draft provider");
            return c.moveToFirst() ? Amount.fromDraft(c.getString(0), c.getInt(1)) : null;
        }
    }

    @Override public synchronized Cursor query(Uri uri, String[] columns, String where,
                                                String[] args, String order) {
        if (!URI.equals(uri) || columns != null || where != null || args != null || order != null)
            throw new IllegalArgumentException("Unsupported draft query");
        MatrixCursor rows = new MatrixCursor(new String[]{"amount", "people"}, 1);
        if (draft != null) rows.addRow(new Object[]{draft.input(), draft.people()});
        return rows;
    }

    @Override public synchronized int update(Uri uri, ContentValues values, String where, String[] args) {
        if (!URI.equals(uri) || where != null || args != null || values == null || values.size() != 2
                || !(values.get("amount") instanceof String) || !(values.get("people") instanceof Integer))
            throw new IllegalArgumentException("Invalid draft update");
        draft = Amount.fromDraft(values.getAsString("amount"), values.getAsInteger("people"));
        return 1;
    }

    @Override public String getType(Uri uri) {
        return URI.equals(uri) ? "vnd.android.cursor.item/vnd.bndroid.bill.draft" : null;
    }

    @Override public Uri insert(Uri uri, ContentValues values) { throw new UnsupportedOperationException(); }
    @Override public int delete(Uri uri, String where, String[] args) { throw new UnsupportedOperationException(); }
}
