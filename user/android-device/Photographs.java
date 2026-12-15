package org.bndroid.device;

import android.content.ContentResolver;
import android.content.ContentValues;
import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.ImageDecoder;
import android.net.Uri;
import android.provider.MediaStore;
import java.nio.ByteBuffer;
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
        return decode(ImageDecoder.createSource(resolver,image),limit);
    }

    static Bitmap preview(byte[] jpeg,int limit) throws IOException {
        return decode(ImageDecoder.createSource(ByteBuffer.wrap(jpeg)),limit);
    }

    private static Bitmap decode(ImageDecoder.Source source,int limit) throws IOException {
        return ImageDecoder.decodeBitmap(source,(decoder,info,input)->{
            int w=info.getSize().getWidth(),h=info.getSize().getHeight();
            if (w<=0 || h<=0 || !"image/jpeg".equals(info.getMimeType()))
                throw new IllegalArgumentException();
            double scale=Math.min(1d,(double)limit/Math.max(w,h));
            decoder.setAllocator(ImageDecoder.ALLOCATOR_SOFTWARE);
            decoder.setTargetSize(Math.max(1,(int)(w*scale)),Math.max(1,(int)(h*scale)));
        });
    }
}
