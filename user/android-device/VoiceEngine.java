package org.bndroid.device;

import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.media.AudioRecordingConfiguration;
import android.media.MediaPlayer;
import java.util.List;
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
    private long started,mark,pausedAt,pausedMs;
    private AudioFocusRequest focus;
    private AudioManager.AudioRecordingCallback captureState;
    private final AudioManager sound;
    private final AudioAttributes speech=new AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build();

    VoiceEngine(VoiceActivity page) {
        owner=page;
        store=new VoiceStore(page);
        sound=page.getSystemService(AudioManager.class);
    }

    boolean recording() {return recorder!=null;}
    boolean playing() {return player!=null;}
    boolean paused() {return recording() && pausedAt!=0;}
    void pauseOrResume() {
        if (!owner.live || !recording()) return;
        try {
            if (paused()) {
                if (sound==null || sound.isMicrophoneMute()) {owner.toast(R.string.mic_blocked);return;}
                recorder.resume();
                pausedMs+=SystemClock.elapsedRealtime()-pausedAt;
                pausedAt=0;
            } else {
                recorder.pause();
                pausedAt=SystemClock.elapsedRealtime();
            }
            owner.refresh();
        } catch (RuntimeException unavailable) {owner.stopRecording();}
    }
    long elapsed() {
        if (recording()) return Hardware.duration(mark,SystemClock.elapsedRealtime(),pausedAt,pausedMs);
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
            if (sound==null || sound.isMicrophoneMute()) {owner.error(R.string.mic_blocked);return;}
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
            captureState=new AudioManager.AudioRecordingCallback(){
                @Override public void onRecordingConfigChanged(List<AudioRecordingConfiguration> configs) {
                    if (recorder!=mic || paused()) return;
                    // Only this recorder's configurations are delivered.
                    for (AudioRecordingConfiguration config:configs) {
                        if (config.isClientSilenced()) {
                            owner.stopRecording();
                            owner.toast(R.string.mic_blocked);
                            break;
                        }
                    }
                }
            };
            mic.registerAudioRecordingCallback(owner.getMainExecutor(),captureState);
            pausedAt=pausedMs=0;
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
        if (r!=null) {
            if (captureState!=null) try {r.unregisterAudioRecordingCallback(captureState);}
            catch (RuntimeException released) {}
            try {r.release();} catch (RuntimeException released) {}
        }
        captureState=null;
        if (pending!=null) pending.delete();
        pending=null;
    }

    void silence() {
        MediaPlayer p=player;player=null;
        if (p!=null) p.release();
        AudioFocusRequest request=focus;
        focus=null;
        if (request!=null && sound!=null) try {sound.abandonAudioFocusRequest(request);}
        catch (RuntimeException unavailable) {}
    }
    void play(File clip) {
        if (!owner.live || recording()) return;
        silence();
        try {
            MediaPlayer p=new MediaPlayer();player=p;
            p.setAudioAttributes(speech);
            p.setDataSource(clip.getAbsolutePath());
            p.setOnPreparedListener(ready->{
                if (player!=ready || !owner.live) return;
                try {
                    focus=new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
                            .setAudioAttributes(speech)
                            .setWillPauseWhenDucked(true)
                            .setOnAudioFocusChangeListener(change->{
                                if (change<0 && player==ready) {silence();owner.refresh();}
                            }).build();
                    if (sound==null || sound.requestAudioFocus(focus)!=AudioManager.AUDIOFOCUS_REQUEST_GRANTED) {
                        silence();owner.error(R.string.audio_error);return;
                    }
                    ready.start();owner.refresh();
                }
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
