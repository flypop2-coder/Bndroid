package org.bndroid.device;

import android.content.ContentResolver;
import android.content.ContentValues;
import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Matrix;
import android.media.ExifInterface;
import android.net.Uri;
import android.provider.MediaStore;
import java.io.InputStream;
import java.io.OutputStream;
import java.io.IOException;

/** Scoped storage. Publish only after closing the complete JPEG. No
 * external gallery scans, location tags or broad media permissions. */
final class Photographs {
    private final ContentResolver resolver;
    Photographs(Context app) {resolver=app.getContentResolver();}

    Uri save(byte[] jpeg) throws IOException {
        BitmapFactory.Options bounds=new BitmapFactory.Options();
        bounds.inJustDecodeBounds=true;
        BitmapFactory.decodeByteArray(jpeg,0,jpeg.length,bounds);
        if (!"image/jpeg".equals(bounds.outMimeType) || bounds.outWidth<=0 || bounds.outHeight<=0)
            throw new IOException();
        ContentValues meta=new ContentValues();
        meta.put(MediaStore.Images.Media.DISPLAY_NAME,"Bndroid-"+System.currentTimeMillis()+".jpg");
        meta.put(MediaStore.Images.Media.MIME_TYPE,"image/jpeg");
        meta.put(MediaStore.Images.Media.RELATIVE_PATH,"DCIM/Bndroid");
        meta.put(MediaStore.Images.Media.IS_PENDING,1);
        Uri image=resolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI,meta);
        if (image==null) throw new IOException();
        boolean ready=false;
        try {
            try (OutputStream out=resolver.openOutputStream(image,"w")) {
                if(out==null) throw new IOException();
                out.write(jpeg);
                out.flush();
            }
            meta.clear();
            meta.put(MediaStore.Images.Media.IS_PENDING,0);
            if (resolver.update(image,meta,null,null)!=1) throw new IOException();
            ready=true;
            return image;
        } finally {
            if (!ready) try { resolver.delete(image,null,null); } catch (RuntimeException ignored) {}
        }
    }

    Bitmap preview(Uri image,int limit) throws IOException {
        int degrees=0;
        try (InputStream in=resolver.openInputStream(image)) {
            if (in==null) throw new IOException();
            int orientation=new ExifInterface(in).getAttributeInt(ExifInterface.TAG_ORIENTATION,0);
            if (orientation==ExifInterface.ORIENTATION_ROTATE_90) degrees=90;
            if (orientation==ExifInterface.ORIENTATION_ROTATE_180) degrees=180;
            if (orientation==ExifInterface.ORIENTATION_ROTATE_270) degrees=270;
        }
        BitmapFactory.Options opts=new BitmapFactory.Options();
        opts.inJustDecodeBounds=true;
        try (InputStream in=resolver.openInputStream(image)) {BitmapFactory.decodeStream(in,null,opts);}
        opts.inJustDecodeBounds=false;
        opts.inSampleSize=1;
        while (Math.max(opts.outWidth,opts.outHeight)/opts.inSampleSize>limit) opts.inSampleSize*=2;
        Bitmap result;
        try (InputStream in=resolver.openInputStream(image)) {result=BitmapFactory.decodeStream(in,null,opts);}
        if (result==null) throw new IOException();
        if (degrees==0) return result;
        Matrix matrix=new Matrix();
        matrix.setRotate(degrees);
        return Bitmap.createBitmap(result,0,0,result.getWidth(),result.getHeight(),matrix,true);
    }
}
