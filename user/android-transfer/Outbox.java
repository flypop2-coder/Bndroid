package org.bndroid.transfer;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.ComponentName;
import android.content.pm.PackageManager;
import android.content.Context;
import android.database.Cursor;
import android.net.Uri;
import android.os.Binder;
import android.os.Bundle;
import android.os.ParcelFileDescriptor;
import android.os.Process;
import android.util.AtomicFile;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;
import java.io.IOException;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.Locale;

/** Android shell transport. Exactly one explicitly approved outgoing item is allowed. */
public final class Outbox extends ContentProvider {
    static final int MAX_BYTES = 6 * 1024 * 1024;
    private static final String TRANSFER = "transfer";
    private static final String AUTHORITY = "org.bndroid.transfer.outbox";
    private static final Uri COPY = Uri.parse("content://org.bndroid.transfer.outbox/copy");

    @Override public boolean onCreate() { return true; }

    private static void checkOwner() {
        if (Binder.getCallingUid() != Process.SHELL_UID) throw new SecurityException("Android shell only");
    }

    private static MessageDigest sha256() {
        try { return MessageDigest.getInstance("SHA-256"); }
        catch (NoSuchAlgorithmException impossible) { throw new AssertionError(impossible); }
    }

    private static String hex(byte[] hash) {
        StringBuilder result = new StringBuilder();
        for (byte value : hash) result.append(String.format(Locale.ROOT, "%02x", value & 255));
        return result.toString();
    }

    private static String digest(FileInputStream input, int limit) throws IOException {
        MessageDigest hash = sha256();
        byte[] buffer = new byte[65536];
        int total = 0;
        for (int n; (n = input.read(buffer)) != -1; ) {
            if (n > limit - total) throw new IOException("Input too large");
            total += n;
            hash.update(buffer, 0, n);
        }
        if (total == 0) throw new IOException("Empty input");
        return hex(hash.digest());
    }

    static String offer(Context owner) {
        return owner.getSharedPreferences(TRANSFER, 0).getString("offer", "empty");
    }

    static synchronized void confirm(Context owner, byte[] data, boolean text) throws IOException {
        if (data.length < 1 || data.length > MAX_BYTES || !offer(owner).equals("empty"))
            throw new IOException("Outbox unavailable");
        AtomicFile copy = new AtomicFile(new File(owner.getFilesDir(), "copy.dat"));
        FileOutputStream out = copy.startWrite();
        try {
            out.write(data);
            copy.finishWrite(out);
        } catch (IOException error) {
            copy.failWrite(out);
            throw error;
        }
        String record = (text ? "text" : "stream") + "-" + data.length + "-" + hex(sha256().digest(data));
        if (!owner.getSharedPreferences(TRANSFER, 0).edit().putString("offer", record).commit())
            throw new IOException("Transfer failed");
    }

    @Override public synchronized ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        checkOwner();
        java.util.List<String> parts = uri.getPathSegments();
        if ("w".equals(mode) && AUTHORITY.equals(uri.getAuthority()) && parts.size() == 2
                && ("input".equals(parts.get(0)) || "config".equals(parts.get(0)))) {
            File target = LocalFile.path(getContext(), parts.get(1), "input".equals(parts.get(0)));
            try {
                if (!target.createNewFile()) throw new IOException("Duplicate input");
                return ParcelFileDescriptor.open(target, ParcelFileDescriptor.MODE_WRITE_ONLY);
            } catch (IOException error) {
                throw new FileNotFoundException("Cannot write input");
            }
        }
        if (COPY.equals(uri) && "r".equals(mode) && offer(getContext()).matches("(text|stream)-[0-9]+-[a-f0-9]{64}"))
            return ParcelFileDescriptor.open(new File(getContext().getFilesDir(), "copy.dat"),
                    ParcelFileDescriptor.MODE_READ_ONLY);
        throw new FileNotFoundException("Invalid transfer");
    }

    static void dispatched(Context owner, String slot, boolean opened) {
        if (slot != null && slot.matches("[a-f0-9]{32}"))
            owner.getSharedPreferences(TRANSFER, 0).edit().putString("in-" + slot, opened ? "opened" : "failed").commit();
    }

    @Override public Bundle call(String method, String arg, Bundle extras) {
        checkOwner();
        String status = offer(getContext());
        switch (method) {
            case "saved":
                if (!status.equals(arg) || status.equals("empty") || status.equals("saved")
                        || !getContext().getSharedPreferences(TRANSFER, 0).edit().putString("offer", "saved").commit())
                    throw new IllegalArgumentException("Invalid receipt");
                status = "saved";
                break;
            case "enable":
                if (!"empty".equals(status)) throw new IllegalStateException("Outbox already used");
                getContext().getPackageManager().setComponentEnabledSetting(
                        new ComponentName(getContext(), ExportSheet.class),
                        PackageManager.COMPONENT_ENABLED_STATE_ENABLED, PackageManager.DONT_KILL_APP);
                status = "enabled";
                break;
            case "poll":
                break;
            case "status":
                LocalFile.path(getContext(), arg, false);
                status = getContext().getSharedPreferences(TRANSFER, 0).getString("in-" + arg, "pending");
                break;
            case "input":
            case "config":
                boolean file = "input".equals(method);
                File path = LocalFile.path(getContext(), arg, file);
                try (FileInputStream input = new FileInputStream(path)) {
                    status = digest(input, file ? LocalFile.MAX_INPUT : 65536);
                } catch (IOException error) { status = "invalid"; }
                break;
            default:
                throw new IllegalArgumentException("Unknown operation");
        }
        Bundle receipt = new Bundle();
        receipt.putString("receipt", status);
        return receipt;
    }

    @Override public String getType(Uri uri) { return null; }
    @Override public Cursor query(Uri uri, String[] projection, String where, String[] args, String order) {
        throw new UnsupportedOperationException();
    }
    @Override public Uri insert(Uri uri, ContentValues values) { throw new UnsupportedOperationException(); }
    @Override public int delete(Uri uri, String where, String[] args) { throw new UnsupportedOperationException(); }
    @Override public int update(Uri uri, ContentValues values, String where, String[] args) {
        throw new UnsupportedOperationException();
    }
}
