package org.bndroid.preview;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.content.pm.ProviderInfo;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.Bundle;
import android.os.IBinder;
import android.os.Parcel;
import android.os.ParcelFileDescriptor;
import android.os.Process;
import android.os.RemoteException;
import android.provider.OpenableColumns;

import java.io.FileNotFoundException;
import java.util.Locale;

/** A private ContentResolver endpoint for this task's most recent attachment.
 * The manager checks the generation again when opening, so metadata lookup
 * racing a replacement can never open the new file under an older name. */
public final class ShareInbox extends ContentProvider {
    private final IBinder grant;
    private final String prefix;
    private final String[] types, extensions;

    private ShareInbox(Bundle options) {
        grant = options.getBinder("surface");
        prefix = options.getString("inboxPrefix");
        types = options.getStringArray("shareTypes");
        extensions = options.getStringArray("shareExtensions");
    }

    static void install(Context context, Bundle options) {
        ProviderInfo info = options.getParcelable("inbox", ProviderInfo.class);
        if (info == null || !ShareInbox.class.getName().equals(info.name) || info.exported
                || !"org.bndroid.session.inbox".equals(info.authority)
                || info.applicationInfo.uid != Process.myUid() || !context.getPackageName().equals(info.packageName))
            throw new IllegalStateException("Invalid attachment provider");
        ShareInbox inbox = new ShareInbox(options);
        inbox.attachInfo(context, info);
        LocalProvider.publish(inbox, context, info);
    }

    private static final class Item {
        final int generation, size;
        final String mime, name;
        Item(int generation, int size, String mime, String extension) {
            this.generation = generation;
            this.size = size;
            this.mime = mime;
            this.name = "Shared-" + generation + "." + extension;
        }
    }

    private Item find(Uri uri) {
        if (uri == null || !uri.toString().startsWith(prefix)) return null;
        Parcel in = Parcel.obtain(grant), out = Parcel.obtain();
        try {
            in.writeInterfaceToken(ToastOverlay.GRANT);
            if (!grant.transact(12, in, out, 0)) return null;
            out.readException();
            int generation = out.readInt(), kind = out.readInt(), size = out.readInt();
            int index = Integer.numberOfTrailingZeros(kind);
            if (out.dataAvail() != 0 || generation < 1 || size < 1 || kind < 2
                    || Integer.bitCount(kind) != 1 || index >= types.length) return null;
            String path = prefix + String.format(Locale.ROOT, "%08x.", generation) + extensions[index];
            return path.equals(uri.toString()) ? new Item(generation, size, types[index], extensions[index]) : null;
        } catch (RemoteException | RuntimeException unavailable) {
            return null;
        } finally {
            in.recycle();
            out.recycle();
        }
    }

    @Override public boolean onCreate() { return true; }

    @Override public String getType(Uri uri) {
        Item item = find(uri);
        return item == null ? null : item.mime;
    }

    @Override public Cursor query(Uri uri, String[] projection, String selection, String[] args, String sort) {
        Item item = find(uri);
        if (item == null || selection != null || args != null || sort != null) return null;
        String[] columns = projection == null
                ? new String[]{OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE} : projection;
        MatrixCursor cursor = new MatrixCursor(columns, 1);
        MatrixCursor.RowBuilder row = cursor.newRow();
        for (String column : columns) {
            if (OpenableColumns.DISPLAY_NAME.equals(column)) row.add(item.name);
            else if (OpenableColumns.SIZE.equals(column)) row.add(item.size);
            else if ("mime_type".equals(column)) row.add(item.mime);
            else row.add(null);
        }
        return cursor;
    }

    @Override public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        Item item = "r".equals(mode) ? find(uri) : null;
        if (item == null) throw new FileNotFoundException("No readable attachment");
        Parcel in = Parcel.obtain(grant), out = Parcel.obtain();
        try {
            in.writeInterfaceToken(ToastOverlay.GRANT);
            in.writeInt(item.generation);
            if (!grant.transact(13, in, out, 0)) throw new FileNotFoundException();
            out.readException();
            ParcelFileDescriptor file = out.readTypedObject(ParcelFileDescriptor.CREATOR);
            if (file == null) throw new FileNotFoundException();
            return file;
        } catch (RemoteException | RuntimeException unavailable) {
            throw new FileNotFoundException("Attachment expired");
        } finally {
            in.recycle();
            out.recycle();
        }
    }

    @Override public Uri insert(Uri uri, ContentValues values) { throw new UnsupportedOperationException(); }
    @Override public int update(Uri uri, ContentValues values, String where, String[] args) {
        throw new UnsupportedOperationException();
    }
    @Override public int delete(Uri uri, String where, String[] args) { throw new UnsupportedOperationException(); }
}
