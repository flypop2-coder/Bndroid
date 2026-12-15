package org.bndroid.preview;

import android.content.ClipData;
import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.MediaStore;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.util.UUID;

/** A write-only, request-specific destination. No gallery entry or
 * permission to read previous wallpaper photographs. */
public final class CameraOutput extends ContentProvider {
    static final int CAPTURE=106;
    private static final String CAMERA="org.bndroid.device";
    private static final String AUTHORITY="org.bndroid.home.viewfinder";
    private static final int GRANT=Intent.FLAG_GRANT_WRITE_URI_PERMISSION;

    static boolean available(Context home) {
        PackageManager manager=home.getPackageManager();
        return manager.checkSignatures(home.getPackageName(),CAMERA)==PackageManager.SIGNATURE_MATCH
                && new Intent(MediaStore.ACTION_IMAGE_CAPTURE).setPackage(CAMERA)
                .resolveActivity(manager)!=null;
    }
    static Uri prepare(Context home) throws IOException {
        if (!available(home)) throw new IOException("Camera unavailable");
        File dir=new File(home.getCacheDir(),"viewfinder");
        if (!dir.isDirectory() && !dir.mkdirs()) throw new IOException("Cannot prepare destination");
        File[] stale=dir.listFiles();
        if (stale!=null) for (File item:stale) {
            if (item.getName().matches("[a-f0-9-]{36}\\.jpg")) item.delete();
        }
        String name=UUID.randomUUID()+".jpg";
        File file=new File(dir,name);
        if (!file.createNewFile()) throw new IOException("Cannot create destination");
        return new Uri.Builder().scheme("content").authority(AUTHORITY).appendPath(name).build();
    }
    static Intent intent(Uri output) {
        Intent launch=new Intent(MediaStore.ACTION_IMAGE_CAPTURE)
                .setClassName(CAMERA,CAMERA+".CameraActivity")
                .putExtra(MediaStore.EXTRA_OUTPUT,output).addFlags(GRANT);
        launch.setClipData(ClipData.newRawUri(null,output));
        return launch;
    }
    private static File file(Context home,Uri uri) throws FileNotFoundException {
        if (uri==null || !"content".equals(uri.getScheme()) || !AUTHORITY.equals(uri.getAuthority())
                || uri.getQuery()!=null || uri.getFragment()!=null || uri.getPathSegments().size()!=1
                || !uri.getLastPathSegment().matches("[a-f0-9-]{36}\\.jpg"))
            throw new FileNotFoundException();
        File path=new File(new File(home.getCacheDir(),"viewfinder"),uri.getLastPathSegment());
        if (!path.isFile()) throw new FileNotFoundException();
        return path;
    }
    static void discard(Context home,Uri output) {
        if (output==null) return;
        try {home.revokeUriPermission(output,GRANT);} catch (RuntimeException ignored) {}
        try {file(home,output).delete();} catch (FileNotFoundException ignored) {}
    }
    static java.io.InputStream read(Context home,Uri output) throws IOException {
        return new java.io.FileInputStream(file(home,output));
    }
    @Override public boolean onCreate() { return true; }
    @Override public String getType(Uri uri) {return "image/jpeg";}
    @Override public ParcelFileDescriptor openFile(Uri uri,String mode) throws FileNotFoundException {
        if (!"wt".equals(mode) || !CAMERA.equals(getCallingPackage())) throw new FileNotFoundException();
        return ParcelFileDescriptor.open(file(getContext(),uri),
                ParcelFileDescriptor.MODE_WRITE_ONLY|ParcelFileDescriptor.MODE_TRUNCATE);
    }
    @Override public Cursor query(Uri uri,String[] projection,String where,String[] args,String order) {return null;}
    @Override public Uri insert(Uri uri,ContentValues values) {throw new UnsupportedOperationException();}
    @Override public int update(Uri uri,ContentValues values,String where,String[] args) {return 0;}
    @Override public int delete(Uri uri,String where,String[] args) {return 0;}
}
