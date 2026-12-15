package org.bndroid.device;

import android.Manifest;
import android.app.AlertDialog;
import android.content.Intent;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.net.Uri;
import android.os.Bundle;
import android.view.Gravity;
import android.view.View;
import android.widget.LinearLayout;
import android.widget.TextView;
import java.io.File;
import java.util.Date;
import java.util.Locale;
import java.text.DateFormat;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

public final class VoiceActivity extends Page {
    private final ExecutorService disk=Executors.newSingleThreadExecutor();
    private VoiceEngine audio;
    private TextView toggle,clock,status,play,export,delete,pause;
    private LinearLayout clips,actions;
    private Wave wave;
    private File selected,writing;
    private boolean awaiting,copying;

    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        page(R.string.voice,true);
        audio=new VoiceEngine(this);
        disk.execute(audio.store::clearAbandoned);
        LinearLayout box=panel();
        box.setGravity(Gravity.CENTER_HORIZONTAL);
        space(box,23);
        status=label(s(R.string.voice_sub),15,muted,500);
        status.setId(R.id.voice_status);
        status.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        status.setGravity(Gravity.CENTER);
        box.addView(status,ROW,FIT);
        space(box,5);
        clock=label("00:00.0",43,ink,450);
        clock.setFontFeatureSettings("tnum");
        box.addView(clock,FIT,FIT);
        wave=new Wave();
        box.addView(wave,ROW,dp(100));
        toggle=button(R.id.voice_record,R.string.record,WHITE,0xffe22734,v->{
            if (audio.recording()) stopRecording();
            else if (has(Manifest.permission.RECORD_AUDIO)) begin();
            else requestPermissions(new String[]{Manifest.permission.RECORD_AUDIO},1);
        });
        box.addView(toggle,dp(168),FIT);
        pause=button(R.id.voice_pause,R.string.pause,tint,card,v->audio.pauseOrResume());
        box.addView(pause,dp(168),FIT);
        space(box,21);
        body.addView(box,ROW,FIT);
        body.addView(note(R.string.record_tip),ROW,FIT);

        actions=row();
        play=button(R.id.voice_play,R.string.play,tint,card,v->{
            if (audio.playing()) audio.silence(); else if(selected!=null)audio.play(selected);
            refresh();
        });
        export=button(R.id.voice_export,R.string.export,tint,card,v->export());
        delete=button(R.id.voice_delete,R.string.delete,RED,card,v->delete());
        actions.addView(play,new LinearLayout.LayoutParams(0,FIT,1));
        actions.addView(export,new LinearLayout.LayoutParams(0,FIT,1));
        actions.addView(delete,new LinearLayout.LayoutParams(0,FIT,1));
        body.addView(actions,ROW,FIT);
        space(body,14);
        clips=panel();
        body.addView(clips,ROW,FIT);
        library();
    }

    private void library() {
        File[] list=audio.store.clips();
        if (selected==null || !selected.exists()) selected=list.length==0?null:list[0];
        clips.removeAllViews();
        for (File file:list) {
            if (clips.getChildCount()>0) divider(clips,18);
            TextView entry=label(name(file),16,file.equals(selected)?tint:ink,500);
            entry.setPadding(dp(17),dp(15),dp(17),dp(15));
            if (file.equals(selected)) {entry.setId(R.id.voice_saved);entry.setSelected(true);}
            entry.setOnClickListener(v->{audio.silence();selected=file;library();});
            clips.addView(entry,ROW,FIT);
        }
        refresh();
    }
    private String name(File file) {
        return DateFormat.getDateTimeInstance(DateFormat.MEDIUM,DateFormat.MEDIUM).format(new Date(file.lastModified()));
    }

    private void delete() {
        if (selected==null || copying || audio.recording()) return;
        final File f=selected;
        new AlertDialog.Builder(this).setTitle(R.string.delete_confirm).setMessage(name(f))
                .setNegativeButton(R.string.cancel,null)
                .setPositiveButton(R.string.delete,(d,id)->{
                    audio.silence();
                    if (!f.delete()) toast(R.string.save_error);
                    library();
                }).show();
    }
    private void export() {
        if (selected==null || audio.recording() || copying) return;
        writing=selected;
        try {
            startActivityForResult(new Intent(Intent.ACTION_CREATE_DOCUMENT)
                    .addCategory(Intent.CATEGORY_OPENABLE).setType("audio/mp4")
                    .putExtra(Intent.EXTRA_TITLE,selected.getName()),2);
        } catch (RuntimeException missing) {writing=null;toast(R.string.unavailable);}
    }
    @Override protected void onSaveInstanceState(Bundle state) {
        super.onSaveInstanceState(state);
        if (writing!=null) state.putString("writing",writing.getName());
        if (selected!=null) state.putString("selected",selected.getName());
    }
    @Override protected void onRestoreInstanceState(Bundle state) {
        super.onRestoreInstanceState(state);
        for (File clip:audio.store.clips()) {
            if (clip.getName().equals(state.getString("writing"))) writing=clip;
            if (clip.getName().equals(state.getString("selected"))) selected=clip;
        }
        library();
    }
    @Override protected void onActivityResult(int request,int code,Intent data) {
        super.onActivityResult(request,code,data);
        if (request!=2) return;
        File f=writing;writing=null;
        Uri destination=data==null?null:data.getData();
        if (code!=RESULT_OK || f==null || destination==null) return;
        copying=true;refresh();
        disk.execute(()->{
            int message;
            try {audio.store.export(f,destination);message=R.string.exported;}
            catch (Exception failed) {message=R.string.save_error;}
            final int result=message;
            runOnUiThread(()->{
                if(isDestroyed())return;
                copying=false;toast(result);refresh();
            });
        });
    }

    private void begin() {
        if (!live || audio.recording()) return;
        wave.reset();
        audio.start();
        refresh();
    }
    void stopRecording() {
        File saved=audio.stop();
        if (saved!=null) selected=saved;
        library();
    }
    void error(int failure) {refresh();toast(failure);}

    void refresh() {
        boolean rec=audio.recording(),playing=audio.playing();
        boolean paused=audio.paused();
        status.setText(rec?s(paused?R.string.paused:R.string.recording):selected==null?s(R.string.voice_sub):name(selected));
        pause.setVisibility(rec?View.VISIBLE:View.GONE);
        pause.setText(paused?R.string.resume:R.string.pause);
        status.setTextColor(rec?RED:muted);
        toggle.setId(rec?R.id.voice_stop:R.id.voice_record);
        toggle.setText(rec?R.string.stop:R.string.record);
        lightScreen(rec);
        play.setText(playing?R.string.stop:R.string.play);
        actions.setVisibility(selected!=null && !rec?View.VISIBLE:View.GONE);
        clips.setVisibility(rec?View.GONE:View.VISIBLE);
        export.setEnabled(!copying);delete.setEnabled(!copying);
        clock.removeCallbacks(tick);
        tick.run();
    }

    private final Runnable tick=new Runnable() {
        @Override public void run() {
            long ms=audio.elapsed();
            clock.setText(String.format(Locale.ROOT,"%02d:%02d.%d",ms/60_000,(ms/1000)%60,(ms/100)%10));
            if (audio.recording() && !audio.paused()) wave.push(audio.level());
            if (live && !audio.paused() && (audio.recording() || audio.playing())) clock.postDelayed(this,80);
        }
    };

    @Override public void onRequestPermissionsResult(int request,String[] keys,int[] grants) {
        super.onRequestPermissionsResult(request,keys,grants);
        if (request!=1) return;
        if (has(Manifest.permission.RECORD_AUDIO)) {
            if (live) begin(); else awaiting=true;
        } else permissionNeeded(R.string.record_tip);
    }
    @Override protected void onResume() {
        super.onResume();
        if (awaiting) {awaiting=false;begin();}
        else refresh();
    }
    @Override protected void onPause() {
        super.onPause();
        if (audio.recording()) stopRecording();
        audio.silence();
        clock.removeCallbacks(tick);
    }
    @Override protected void onDestroy() {
        disk.shutdown();
        super.onDestroy();
    }

    private final class Wave extends View {
        final Paint paint=new Paint(Paint.ANTI_ALIAS_FLAG);
        final float[] points=new float[62];
        Wave() {super(VoiceActivity.this);paint.setStrokeCap(Paint.Cap.ROUND);}
        void reset(){java.util.Arrays.fill(points,0f);invalidate();}
        void push(int amplitude) {
            System.arraycopy(points,1,points,0,points.length-1);
            points[points.length-1]=(float)Math.sqrt(Math.max(0,amplitude)/32767.);
            invalidate();
        }
        @Override protected void onDraw(Canvas canvas) {
            float step=(getWidth()-dp(32))/(float)points.length;
            paint.setStrokeWidth(Math.max(1f,step*.55f));
            float y=getHeight()*.5f;
            for (int i=0;i<points.length;i++) {
                float x=dp(16)+step*(.5f+i),dy=Math.max(dp(1),points[i]*y*.8f);
                paint.setColor(points[i]>0?RED:dark?0xff414148:0xffd9dce4);
                canvas.drawLine(x,y-dy,x,y+dy,paint);
            }
        }
    }
}
