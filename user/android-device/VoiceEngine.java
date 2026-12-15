package org.bndroid.device;

import android.media.MediaPlayer;
import android.media.MediaRecorder;
import android.os.SystemClock;
import java.io.File;
import java.io.IOException;

/** Owns audio resources only while the Activity is in the foreground. */
final class VoiceEngine {
    final VoiceActivity owner;
    final VoiceStore store;
    private MediaRecorder recorder;
    private MediaPlayer player;
    private File pending;
    private long started,mark;

    VoiceEngine(VoiceActivity page) {owner=page;store=new VoiceStore(page);}

    boolean recording() {return recorder!=null;}
    boolean playing() {return player!=null;}
    long elapsed() {
        if (recording()) return SystemClock.elapsedRealtime()-mark;
        try {return playing()?player.getCurrentPosition():0;}
        catch (RuntimeException stopped) {return 0;}
    }
    int level() {
        try {return recording()?recorder.getMaxAmplitude():0;}
        catch (RuntimeException stopped) {return 0;}
    }
    void start() {
        if (!owner.live || recording()) return;
        silence();
        try {
            pending=store.begin();
            MediaRecorder mic=new MediaRecorder(owner);
            recorder=mic;
            mic.setAudioSource(MediaRecorder.AudioSource.MIC);
            mic.setOutputFormat(MediaRecorder.OutputFormat.MPEG_4);
            mic.setAudioEncoder(MediaRecorder.AudioEncoder.AAC);
            mic.setAudioSamplingRate(44100);
            mic.setAudioEncodingBitRate(128000);
            mic.setAudioChannels(1);
            mic.setMaxDuration(Hardware.limit());
            mic.setMaxFileSize(Hardware.bytes());
            mic.setOutputFile(pending);
            mic.setOnInfoListener((r,what,extra)->{
                if (r==recorder && (what==MediaRecorder.MEDIA_RECORDER_INFO_MAX_DURATION_REACHED
                        || what==MediaRecorder.MEDIA_RECORDER_INFO_MAX_FILESIZE_REACHED)) owner.stopRecording();
            });
            mic.setOnErrorListener((r,what,extra)->{
                if (r==recorder) {discard();owner.error(R.string.mic_error);}
            });
            mic.prepare();
            mic.start();
            started=System.currentTimeMillis();
            mark=SystemClock.elapsedRealtime();
        } catch (RuntimeException | IOException failure) {discard();owner.error(R.string.mic_error);}
    }

    File stop() {
        if (!recording()) return null;
        boolean brief=elapsed()<1000;
        try {
            recorder.stop();
            return store.commit(pending,started);
        } catch (RuntimeException | IOException invalid) {
            owner.toast(brief?R.string.short_audio:R.string.mic_error);
            return null;
        } finally {discard();}
    }

    private void discard() {
        MediaRecorder r=recorder;recorder=null;
        if (r!=null) r.release();
        if (pending!=null) pending.delete();
        pending=null;
    }

    void silence() {
        MediaPlayer p=player;player=null;
        if (p!=null) p.release();
    }
    void play(File clip) {
        if (!owner.live || recording()) return;
        silence();
        try {
            MediaPlayer p=new MediaPlayer();player=p;
            p.setDataSource(clip.getAbsolutePath());
            p.setOnPreparedListener(ready->{
                if (player!=ready || !owner.live) return;
                try {ready.start();owner.refresh();}
                catch (RuntimeException error) {silence();owner.error(R.string.audio_error);}
            });
            p.setOnCompletionListener(done->{if (player==done) {silence();owner.refresh();}});
            p.setOnErrorListener((engine,what,extra)->{
                if (player==engine) {silence();owner.error(R.string.audio_error);}
                return true;
            });
            p.prepareAsync();
        } catch (RuntimeException | IOException error) {silence();owner.error(R.string.audio_error);}
    }
}
