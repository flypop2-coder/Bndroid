package org.bndroid.device;

import android.content.Context;
import android.media.MediaExtractor;
import android.media.MediaFormat;
import android.net.Uri;
import java.io.File;
import java.io.FileInputStream;
import java.io.OutputStream;
import java.io.IOException;
import java.util.Arrays;

/** Final files are immutable, validated AAC/MPEG-4 recordings. Only a
 * successful stop publishes a clip to the private library. */
final class VoiceStore {
    private final File folder;
    private final Context app;
    VoiceStore(Context context) {
        app=context.getApplicationContext();
        folder=new File(app.getNoBackupFilesDir(),"recordings");
    }
    File begin() throws IOException {
        if (!folder.isDirectory() && !folder.mkdirs()) throw new IOException();
        return File.createTempFile("capture-",".part",folder);
    }
    File commit(File next,long started) throws IOException {
        if (!Hardware.audio(duration(next),next.length())) throw new IOException();
        File out=new File(folder,"Memo-"+started+".m4a");
        if (out.exists() || !next.renameTo(out)) throw new IOException();
        return out;
    }
    File[] clips() {
        File[] files=folder.listFiles(f->f.getName().matches("Memo-[0-9]+\\.m4a") && f.isFile());
        if (files==null) return new File[0];
        Arrays.sort(files,(a,b)->b.getName().compareTo(a.getName()));
        return files;
    }
    void clearAbandoned() {
        // Never race a capture owned by another window.
        File[] old=folder.listFiles(f->f.getName().endsWith(".part")
                && System.currentTimeMillis()-f.lastModified()>24L*60*60*1000);
        if (old!=null) for (File f:old) f.delete();
    }
    private long duration(File file) throws IOException {
        MediaExtractor decoder=new MediaExtractor();
        try {
            decoder.setDataSource(file.getAbsolutePath());
            if (decoder.getTrackCount()!=1) throw new IOException();
            MediaFormat audio=decoder.getTrackFormat(0);
            if (!"audio/mp4a-latm".equals(audio.getString(MediaFormat.KEY_MIME))) throw new IOException();
            decoder.selectTrack(0);
            if (decoder.getSampleSize()<=0 || decoder.getSampleTime()<0) throw new IOException();
            return audio.getLong(MediaFormat.KEY_DURATION)/1000;
        } finally {decoder.release();}
    }
    void export(File file, Uri uri) throws IOException {
        if (!"content".equals(uri.getScheme()) || !file.isFile() || !file.getParentFile().equals(folder))
            throw new IOException();
        try (FileInputStream input=new FileInputStream(file);
             OutputStream out=app.getContentResolver().openOutputStream(uri,"wt")) {
            if (out==null) throw new IOException();
            byte[] buffer=new byte[32768];
            long written=0;
            int n;
            while ((n=input.read(buffer))>0) {out.write(buffer,0,n);written+=n;}
            out.flush();
            if (written==0 || written!=file.length()) throw new IOException();
        }
    }
}
