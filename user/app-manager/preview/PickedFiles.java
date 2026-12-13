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
import android.util.Log;
import java.io.FileNotFoundException;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.util.Arrays;
import java.util.ArrayList;
import android.os.Handler;
import android.os.Looper;
import java.util.UUID;

/** Session-local URIs. No caller-supplied path is ever used for file I/O. */
public final class PickedFiles extends ContentProvider {
    private static final String AUTHORITY = "org.bndroid.session.picker";
    private final IBinder grant;
    private final String[] names, types;
    private final long[] sizes;
    private final Uri[] issued;
    private final File[] documents;
    private final int[] grants, held;
    private final long[] times;
    final boolean createEnabled, export, editCopy;
    private final boolean verify;
    private int count;
    private final int inputs;
    private boolean wrote;
    private static final int READ = 1, WRITE = 2;

    private PickedFiles(Bundle options) {
        grant = options.getBinder("surface");
        createEnabled = options.getBoolean("createDocument");
        export = options.getBoolean("saveTo");
        editCopy = options.getBoolean("editCopy");
        verify = options.getBoolean("verifyWrites");
        String[] labels = options.getStringArray("pickLabels");
        inputs = count = labels.length;
        int maximum = createEnabled ? Math.min(8, count + (export ? 1 : 8)) : count;
        names = Arrays.copyOf(labels, maximum);
        types = Arrays.copyOf(options.getStringArray("pickTypes"), maximum);
        sizes = Arrays.copyOf(options.getLongArray("pickSizes"), maximum);
        issued = new Uri[maximum];
        grants = new int[maximum];
        held = new int[maximum];
        times = new long[maximum];
        documents = new File[maximum];
    }

    static PickedFiles install(Context context, Bundle options) {
        ProviderInfo info = options.getParcelable("picker", ProviderInfo.class);
        if (info == null) return null;
        if (!PickedFiles.class.getName().equals(info.name) || !AUTHORITY.equals(info.authority)
                || info.exported || !context.getPackageName().equals(info.packageName)
                || info.applicationInfo.uid != Process.myUid())
            throw new IllegalStateException("Invalid picker provider");
        PickedFiles files = new PickedFiles(options);
        files.attachInfo(context, info);
        LocalProvider.publish(files, context, info);
        Log.i("bndroid-preview", "PREVIEW_PICKER_READY count=" + files.count());
        return files;
    }

    synchronized int count() { return count; }
    synchronized boolean space() { return !editCopy && count < documents.length; }
    synchronized boolean writable(int i) { return documents[i] != null; }

    synchronized Uri create(String label, String mime) {
        if (!createEnabled || !space()) return null;
        File path = export ? new File(getContext().getDataDir(), "bndroid-share-out.bin")
                : new File(getContext().getCacheDir(), "bndroid-" + UUID.randomUUID() + ".tmp");
        try {
            if (!path.createNewFile()) return null;
        } catch (IOException failure) { return null; }
        int slot = count++;
        names[slot] = label;
        types[slot] = mime;
        documents[slot] = path;
        Log.i("bndroid-preview", "PREVIEW_LOCAL_CREATED export=" + (export ? 1 : 0));
        return allow(slot, true);
    }
    // A copy is made only after a single OPEN_DOCUMENT confirmation.
    // Keep the original rootfs and read-only descriptor independent of all writes.
    synchronized boolean copyForEdit(int slot) {
        if (!editCopy || slot != 0 || inputs != 1) return false;
        if (writable(slot)) return true;
        File path = export ? new File(getContext().getDataDir(), "bndroid-share-out.bin")
                : new File(getContext().getCacheDir(), "bndroid-" + UUID.randomUUID() + ".tmp");
        boolean created = false;
        try {
            if (!path.createNewFile()) return false;
            created = true;
            long size = sizes[slot];
            try (java.io.InputStream in = new ParcelFileDescriptor.AutoCloseInputStream(snapshot(slot));
                 java.io.OutputStream out = new java.io.FileOutputStream(path)) {
                byte[] buffer = new byte[16384];
                long total = 0;
                int n;
                while ((n = in.read(buffer)) > 0) {
                    total += n;
                    if (total > size) throw new IOException("Changed snapshot");
                    out.write(buffer, 0, n);
                }
                if (total != size) throw new IOException("Truncated snapshot");
            }
            if (path.length() != size) throw new IOException("Incomplete temporary document");
            if (verify) verifyFile(path);
            documents[slot] = path;
            Log.i("bndroid-preview", "PREVIEW_LOCAL_COPIED export=" + (export ? 1 : 0)
                    + " bytes=" + size);
            return true;
        } catch (IOException | RuntimeException failure) {
            if (created) path.delete();
            Log.w("bndroid-preview", "PREVIEW_LOCAL_COPY_ERROR");
            return false;
        }
    }

    String name(int slot) { return names[slot]; }
    String type(int slot) { return types[slot]; }
    synchronized long size(int slot) { return writable(slot) ? documents[slot].length() : sizes[slot]; }

    synchronized Uri allow(int slot, boolean persistable) {
        if (persistable) grants[slot] |= writable(slot) ? READ | WRITE : READ;
        if (issued[slot] == null)
            issued[slot] = new Uri.Builder().scheme("content").authority(AUTHORITY)
                    .appendPath("document").appendPath(UUID.randomUUID().toString()).build();
        return issued[slot];
    }

    synchronized int index(Uri uri) {
        if (uri != null) for (int i = 0; i < issued.length; i++) if (uri.equals(issued[i])) return i;
        return -1;
    }

    synchronized void persist(Uri uri, int mode, boolean take) {
        int i = index(uri);
        if (i < 0 || mode == 0 || (mode & ~grants[i]) != 0) throw new SecurityException("Missing document grant");
        if (take) {
            held[i] |= mode;
            times[i] = System.currentTimeMillis();
        } else held[i] &= ~mode;
        Log.i("bndroid-preview", "PREVIEW_LOCAL_" + (take ? "TAKE" : "RELEASE") + " mode=" + mode);
    }

    synchronized Object permissions(boolean persisted) throws ReflectiveOperationException {
        Class<?> permission = Class.forName("android.content.UriPermission");
        java.lang.reflect.Constructor<?> create = permission.getConstructor(Uri.class, int.class, long.class);
        ArrayList<Object> values = new ArrayList<>();
        for (int i = 0; i < count; i++) {
            int mask = persisted ? held[i] : grants[i];
            if (mask != 0) values.add(create.newInstance(issued[i], mask, held[i] != 0 ? times[i] : Long.MIN_VALUE));
        }
        return Class.forName("android.content.pm.ParceledListSlice").getConstructor(java.util.List.class)
                .newInstance(values);
    }

    synchronized void closeSession() {
        int slot = editCopy ? 0 : inputs;
        if ((!export && !verify) || !wrote || count != slot+1 || !writable(slot)) return;
        // A fixed private leaf only. The host rechecks both length and digest
        // against the checkpoint after normal app exit, without using its name.
        File file = documents[slot];
        long bytes = file.length();
        if (bytes < 1 || bytes > 6 * 1024 * 1024) {
            Log.w("bndroid-preview", "PREVIEW_LOCAL_INCOMPLETE");
            return;
        }
        try (FileInputStream in = new FileInputStream(file)) {
            byte[] data = new byte[(int)bytes];
            new java.io.DataInputStream(in).readFully(data);
            if (in.read() != -1) throw new IOException("Changed document");
            boolean text = types[slot].equals("text/plain") && validText(data);
            Log.i("bndroid-preview", "PREVIEW_LOCAL_OUTPUT kind=" + (text ? "text" : "stream")
                    + " bytes=" + bytes + " sha256=" + Flow.digest(data));
        } catch (IOException failure) {
            Log.w("bndroid-preview", "PREVIEW_LOCAL_INCOMPLETE");
        }
    }

    private static boolean validText(byte[] data) {
        try {
            for (byte b : data) if (b == 0) return false;
            java.nio.charset.StandardCharsets.UTF_8.newDecoder().decode(java.nio.ByteBuffer.wrap(data));
            return true;
        } catch (java.nio.charset.CharacterCodingException invalid) { return false; }
    }

    @Override public boolean onCreate() { return true; }

    @Override public String getType(Uri uri) {
        int slot = index(uri);
        return slot < 0 ? null : types[slot];
    }

    @Override public Cursor query(Uri uri, String[] projection, String selection, String[] args, String order) {
        int slot = index(uri);
        if (slot < 0 || selection != null || args != null || order != null) return null;
        if (projection == null) projection = new String[]{OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE};
        if (projection.length > 128) throw new IllegalArgumentException("Projection too wide");
        MatrixCursor cursor = new MatrixCursor(projection, 1);
        MatrixCursor.RowBuilder row = cursor.newRow();
        for (String column : projection) {
            switch (column) {
                case OpenableColumns.DISPLAY_NAME: row.add(names[slot]); break;
                case OpenableColumns.SIZE: row.add(size(slot)); break;
                case "mime_type": row.add(types[slot]); break;
                case "document_id": row.add(uri.getLastPathSegment()); break;
                case "_id": row.add(slot + 1); break;
                case "flags": row.add(writable(slot) ? android.provider.DocumentsContract.Document.FLAG_SUPPORTS_WRITE : 0); break;
                case "last_modified": row.add(writable(slot) ? documents[slot].lastModified() : null); break;
                default: row.add(null);
            }
        }
        return cursor;
    }

    @Override public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        int slot = index(uri);
        if (slot >= 0 && writable(slot)) return openPrivate(slot, mode);
        if (slot < 0 || !"r".equals(mode)) throw new FileNotFoundException("No readable document");
        return snapshot(slot);
    }

    private ParcelFileDescriptor snapshot(int slot) throws FileNotFoundException {
        Parcel request = Parcel.obtain(grant), reply = Parcel.obtain();
        try {
            request.writeInterfaceToken(ToastOverlay.GRANT);
            request.writeInt(slot);
            if (!grant.transact(14, request, reply, 0)) throw new FileNotFoundException();
            reply.readException();
            ParcelFileDescriptor file = reply.readTypedObject(ParcelFileDescriptor.CREATOR);
            if (file == null) throw new FileNotFoundException();
            return file;
        } catch (RemoteException | RuntimeException failure) {
            throw new FileNotFoundException("Document unavailable");
        } finally {
            request.recycle();
            reply.recycle();
        }
    }

    // The automated workflow only writes two short public strings.
    private static void verifyFile(File file) {
        if (file.length() > 128) return;
        try (FileInputStream in = new FileInputStream(file)) {
            byte[] bytes = new byte[(int)file.length()];
            new java.io.DataInputStream(in).readFully(bytes);
            if (in.read() == -1) Log.i("bndroid-preview", "PREVIEW_LOCAL_CHECK sha256=" + Flow.digest(bytes));
        } catch (IOException failure) {
            Log.w("bndroid-preview", "PREVIEW_LOCAL_WRITE_ERROR");
        }
    }

    private synchronized ParcelFileDescriptor openPrivate(int slot, String mode) throws FileNotFoundException {
        File file = documents[slot];
        if ("r".equals(mode)) {
            Log.i("bndroid-preview", "PREVIEW_LOCAL_READ size=" + file.length());
            return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY);
        }
        if (!("w".equals(mode) || "wt".equals(mode) || "wa".equals(mode)
                || "rw".equals(mode) || "rwt".equals(mode))) throw new FileNotFoundException("Invalid mode");
        try {
            ParcelFileDescriptor fd = ParcelFileDescriptor.open(file, ParcelFileDescriptor.parseMode(mode),
                    new Handler(Looper.getMainLooper()), error -> {
                        if (error != null) Log.w("bndroid-preview", "PREVIEW_LOCAL_WRITE_ERROR");
                        else {
                            Log.i("bndroid-preview", "PREVIEW_LOCAL_CLOSED bytes=" + file.length());
                            if (verify) verifyFile(file);
                        }
                    });
            wrote = true;
            Log.i("bndroid-preview", "PREVIEW_LOCAL_WRITE mode=" + mode);
            return fd;
        } catch (IOException failure) {
            throw new FileNotFoundException("Cannot open temporary document");
        }
    }

    @Override public Uri insert(Uri uri, ContentValues values) { throw new UnsupportedOperationException(); }
    @Override public int delete(Uri uri, String where, String[] args) { throw new UnsupportedOperationException(); }
    @Override public int update(Uri uri, ContentValues values, String where, String[] args) {
        throw new UnsupportedOperationException();
    }
}
