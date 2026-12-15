package org.bndroid.device;

import android.content.ClipData;
import android.content.ContentResolver;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.graphics.Bitmap;
import android.net.Uri;
import android.os.Process;
import android.provider.MediaStore;
import java.io.IOException;
import java.io.OutputStream;

/** One explicit capture for a calling activity. The confirmation UI always
 * shows the framework's calling package, never a caller-supplied label. */
final class PhotoRequest {
    final String caller;
    private final Uri output;
    private static final int WRITE=Intent.FLAG_GRANT_WRITE_URI_PERMISSION;

    private PhotoRequest(String name,Uri location) {
        caller=name;
        output=location;
    }
    static PhotoRequest parse(CameraActivity camera) {
        Intent intent=camera.getIntent();
        if (!MediaStore.ACTION_IMAGE_CAPTURE.equals(intent.getAction())) return null;
        String caller=camera.getCallingPackage();
        if (caller==null || caller.isEmpty()) throw new IllegalArgumentException();
        Uri location=null;
        if (intent.hasExtra(MediaStore.EXTRA_OUTPUT)) {
            Object value=intent.getParcelableExtra(MediaStore.EXTRA_OUTPUT);
            if (!(value instanceof Uri)) throw new IllegalArgumentException();
            location=(Uri)value;
        }
        ClipData clip=intent.getClipData();
        if (clip!=null) {
            if (clip.getItemCount()!=1 || clip.getItemAt(0).getUri()==null)
                throw new IllegalArgumentException();
            Uri fromClip=clip.getItemAt(0).getUri();
            if (location!=null && !location.equals(fromClip)) throw new IllegalArgumentException();
            location=fromClip;
        }
        if (location!=null && ((intent.getFlags()&WRITE)==0 || !writable(camera,location)))
            throw new SecurityException();
        return new PhotoRequest(caller,location);
    }
    private static boolean writable(Context context,Uri uri) {
        return ContentResolver.SCHEME_CONTENT.equals(uri.getScheme()) &&
                uri.getAuthority()!=null && !uri.getAuthority().isEmpty() &&
                context.checkUriPermission(uri,Process.myPid(),Process.myUid(),WRITE)
                        ==PackageManager.PERMISSION_GRANTED;
    }
    Intent deliver(Context context,byte[] jpeg) throws IOException {
        if (output==null) {
            Bitmap thumbnail=Photographs.preview(jpeg,192);
            return new Intent().putExtra("data",thumbnail);
        }
        if (!writable(context,output)) throw new SecurityException();
        try (OutputStream stream=context.getContentResolver().openOutputStream(output,"wt")) {
            if (stream==null) throw new IOException();
            stream.write(jpeg);
            stream.flush();
        }
        return new Intent();
    }
}
