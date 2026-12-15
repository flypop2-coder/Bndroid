package org.bndroid.device;

import android.Manifest;
import android.app.Dialog;
import android.content.ClipData;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.Matrix;
import android.graphics.SurfaceTexture;
import android.graphics.drawable.GradientDrawable;
import android.hardware.display.DisplayManager;
import android.net.Uri;
import android.os.Bundle;
import android.util.Size;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.ScaleGestureDetector;
import android.view.TextureView;
import android.view.View;
import android.view.WindowInsets;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;
import java.io.IOException;
import java.util.List;
import java.util.Locale;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** Camera2 viewfinder. Caller requests use a separate, explicit confirmation
 * before sending the photo. Standalone captures go to local MediaStore. */
public final class CameraActivity extends Page implements TextureView.SurfaceTextureListener,
        DisplayManager.DisplayListener {
    TextureView preview;
    private final ExecutorService files=Executors.newSingleThreadExecutor();
    private Photographs gallery;
    private CameraSession camera;
    private PhotoRequest request;
    private FrameLayout confirmation;
    private FrameLayout viewfinder;
    private View focus,shade,shutter;
    private TextView message,torch,swap,zoom,again;
    private ImageView last;
    private DisplayManager displays;
    private Lenses lens;
    private Size stream;
    private int degrees;
    private String preferred,next;
    private boolean asking,saving,illuminated,reviewing;
    private Uri recent;
    private float ratio=1;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        camera=new CameraSession(this);
        try {request=PhotoRequest.parse(this);}
        catch (RuntimeException invalidRequest) {finish();return;}
        gallery=new Photographs(getApplicationContext());
        displays=getSystemService(DisplayManager.class);
        if (state!=null && request==null) {
            preferred=state.getString("lens");
            String current=state.getString("saved");
            if (current!=null) recent=Uri.parse(current);
        }
        LinearLayout root=column();
        root.setBackgroundColor(Color.BLACK);
        root.setGravity(Gravity.CENTER_HORIZONTAL);
        root.setOnApplyWindowInsetsListener((v,w)->{
            android.graphics.Insets i=w.getInsets(WindowInsets.Type.systemBars()|WindowInsets.Type.displayCutout());
            root.setPadding(i.left,i.top,i.right,i.bottom);return w;
        });
        LinearLayout top=row();
        top.setPadding(dp(14),0,dp(14),0);
        top.addView(symbol(R.id.back,"×",R.string.back,v->finish()),dp(48),dp(48));
        message=label("",14,0xffffd459,600);
        message.setGravity(Gravity.CENTER);
        message.setId(R.id.camera_status);
        message.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        top.addView(message,new LinearLayout.LayoutParams(0,FIT,1));
        torch=symbol(R.id.camera_flash,"ϟ",R.string.flash,v->camera.flash(!illuminated));
        top.addView(torch,dp(48),dp(48));
        root.addView(top,ROW,dp(59));

        viewfinder=new FrameLayout(this);
        viewfinder.setClipChildren(true);
        preview=new TextureView(this);
        preview.setId(R.id.camera_preview);
        preview.setSurfaceTextureListener(this);
        viewfinder.addView(preview,new FrameLayout.LayoutParams(ROW,ROW,Gravity.CENTER));
        viewfinder.addOnLayoutChangeListener((v,l,t,r,b,ol,ot,or,ob)->{
            if (r-l!=or-ol || b-t!=ob-ot) layoutPreview();
        });
        gestures();

        focus=new View(this);
        GradientDrawable rect=shape(0,3);
        rect.setStroke(dp(1.5f),0xffffd246);
        focus.setBackground(rect);
        focus.setAlpha(0f);
        viewfinder.addView(focus,dp(63),dp(63));
        shade=new View(this);
        shade.setBackgroundColor(Color.BLACK);
        shade.setAlpha(0);
        viewfinder.addView(shade,ROW,ROW);
        zoom=symbol(R.id.camera_zoom,"1×",R.string.zoom,v->{
            if(lens==null) return;
            float max=lens.scale(2f);
            scale(ratio<.95f?1f:ratio<max-.05f?max:lens.scale(.5f));
        });
        zoom.setTextSize(15);
        zoom.setTextColor(0xffffdb48);
        zoom.setBackground(shape(0xa927272a,32));
        FrameLayout.LayoutParams z=new FrameLayout.LayoutParams(dp(54),dp(47),Gravity.BOTTOM|Gravity.CENTER_HORIZONTAL);
        z.bottomMargin=dp(10);
        viewfinder.addView(zoom,z);
        again=button(R.id.camera_retry,R.string.retry,Color.BLACK,WHITE,v->{
            if (!has(Manifest.permission.CAMERA)) permissionNeeded(R.string.open_camera);
            else start();
        });
        viewfinder.addView(again,new FrameLayout.LayoutParams(FIT,FIT,Gravity.CENTER));
        root.addView(viewfinder,new LinearLayout.LayoutParams(ROW,0,1));

        TextView mode=label(s(R.string.photo),14,0xffffda50,600);
        mode.setGravity(Gravity.CENTER);
        root.addView(mode,ROW,dp(31));
        LinearLayout bottom=row();
        bottom.setGravity(Gravity.CENTER);
        last=new ImageView(this);
        last.setId(R.id.camera_review);
        last.setContentDescription(s(R.string.view_photo));
        last.setScaleType(ImageView.ScaleType.CENTER_CROP);
        last.setBackground(shape(0xff222227,11));
        last.setClipToOutline(true);
        last.setOnClickListener(v->review());
        last.setVisibility(View.INVISIBLE);
        bottom.addView(last,dp(49),dp(49));
        bottom.addView(new View(this),dp(50),1);
        shutter=new View(this);
        shutter.setId(R.id.camera_shutter);
        shutter.setContentDescription(s(R.string.shutter));
        GradientDrawable circle=shape(WHITE,48);
        circle.setStroke(dp(3),WHITE);
        GradientDrawable core=shape(WHITE,48);
        core.setStroke(dp(3),Color.BLACK);
        android.graphics.drawable.LayerDrawable ring=new android.graphics.drawable.LayerDrawable(
                new android.graphics.drawable.Drawable[]{circle,core});
        int margin=dp(4);
        ring.setLayerInset(1,margin,margin,margin,margin);
        shutter.setBackground(ring);
        shutter.setFilterTouchesWhenObscured(true);
        shutter.setOnClickListener(v->{ if (live && !saving && !reviewing) camera.take(degrees); });
        bottom.addView(shutter,dp(78),dp(78));
        bottom.addView(new View(this),dp(50),1);
        swap=symbol(R.id.camera_lens,"⟳",R.string.switch_lens,v->{
            if (!camera.busy() && !saving && next!=null) camera.open(next);
        });
        bottom.addView(swap,dp(49),dp(49));
        root.addView(bottom,ROW,dp(91));
        space(root,8);
        if (request==null) setContentView(root);
        else {
            FrameLayout stack=new FrameLayout(this);
            stack.addView(root,ROW,ROW);
            confirmation=new FrameLayout(this);
            confirmation.setClickable(true);
            confirmation.setVisibility(View.GONE);
            confirmation.setBackgroundColor(Color.BLACK);
            stack.addView(confirmation,ROW,ROW);
            setContentView(stack);
        }
        opening();
        if (recent!=null) thumbnail(recent);
    }

    private TextView symbol(int id,String icon,int description,View.OnClickListener action) {
        TextView v=label(icon,29,WHITE,400);
        v.setId(id);v.setContentDescription(s(description));v.setGravity(Gravity.CENTER);
        v.setBackground(shape(0xff242426,35));v.setOnClickListener(action);return v;
    }
    @Override protected void onSaveInstanceState(Bundle state) {
        super.onSaveInstanceState(state);
        state.putString("lens",preferred);
        if (recent!=null) state.putString("saved",recent.toString());
    }
    @Override protected void onResume() {
        super.onResume();
        if (isFinishing()) return;
        displays.registerDisplayListener(this,null);
        lightScreen(true);
        if (reviewing) return;
        if (!has(Manifest.permission.CAMERA)) {
            if (!asking) {asking=true;requestPermissions(new String[]{Manifest.permission.CAMERA},1);}
            else failure(R.string.open_camera);
        } else start();
    }
    @Override protected void onPause() {
        if (displays!=null) displays.unregisterDisplayListener(this);
        camera.close();
        lightScreen(false);
        super.onPause();
    }
    @Override protected void onDestroy() {files.shutdown();super.onDestroy();}
    @Override public void onRequestPermissionsResult(int id,String[] p,int[] result) {
        super.onRequestPermissionsResult(id,p,result);
        if (id==1 && !has(Manifest.permission.CAMERA)) failure(R.string.open_camera);
        else if (id==1) start();
    }

    private void start() {
        if (live && !isFinishing() && !isDestroyed() && !reviewing && !camera.opening() && has(Manifest.permission.CAMERA) && preview.isAvailable()) camera.open(preferred);
    }
    @Override public void onSurfaceTextureAvailable(SurfaceTexture t,int w,int h) {start();}
    @Override public void onSurfaceTextureSizeChanged(SurfaceTexture t,int w,int h) {layoutPreview();}
    @Override public boolean onSurfaceTextureDestroyed(SurfaceTexture t) {camera.close();return true;}
    @Override public void onSurfaceTextureUpdated(SurfaceTexture t) {}
    @Override public void onDisplayAdded(int id) {}
    @Override public void onDisplayRemoved(int id) {}
    @Override public void onDisplayChanged(int id) {layoutPreview();}

    void selected(Lenses chosen,List<Lenses> options) {
        lens=chosen;
        preferred=chosen.id;
        next=null;
        if (options.size()>1) {
            for (Lenses candidate:options) if (candidate.front!=chosen.front) {
                next=candidate.id; break;
            }
            if (next==null) next=options.get((options.indexOf(chosen)+1)%options.size()).id;
        }
        ratio=1;zoom.setText("1×");
        flash(false);
    }
    void frame(Lenses choice,Size size) {lens=choice;stream=size;layoutPreview();}
    private void layoutPreview() {
        if (stream==null || lens==null || getDisplay()==null) return;
        int rotation=getDisplay().getRotation()*90;
        degrees=Hardware.rotation(lens.orientation,rotation,lens.front);
        int w=viewfinder.getWidth(),h=viewfinder.getHeight();
        if (w<=0||h<=0) return;
        float a=stream.getWidth(),b=stream.getHeight();
        float aspect=degrees%180==0?a/b:b/a;
        int width=Math.round(Math.min(w,h*aspect)),height=Math.round(Math.min(h,w/aspect));
        if (width<=0 || height<=0) return;
        if (width!=preview.getLayoutParams().width || height!=preview.getLayoutParams().height)
            preview.setLayoutParams(new FrameLayout.LayoutParams(width,height,Gravity.CENTER));
        // TextureView applies the sensor orientation. Undo only the current
        // display rotation, correcting the pre-rotation aspect if necessary.
        Matrix m=new Matrix();
        if (rotation%180!=0) m.setScale((float)height/width,(float)width/height,width*.5f,height*.5f);
        m.postRotate(-rotation,width*.5f,height*.5f);
        preview.setTransform(m);
    }

    private void gestures() {
        ScaleGestureDetector detector=new ScaleGestureDetector(this,new ScaleGestureDetector.SimpleOnScaleGestureListener(){
            @Override public boolean onScale(ScaleGestureDetector d) {
                scale(ratio*d.getScaleFactor());return true;
            }
        });
        preview.setOnTouchListener(new View.OnTouchListener(){
            boolean tap;
            float x,y;
            @Override public boolean onTouch(View v,MotionEvent e) {
                detector.onTouchEvent(e);
                if (e.getActionMasked()==MotionEvent.ACTION_DOWN) {x=e.getX();y=e.getY();tap=true;}
                if (e.getPointerCount()>1 || Math.hypot(e.getX()-x,e.getY()-y)>dp(14)) tap=false;
                if (tap && e.getActionMasked()==MotionEvent.ACTION_UP && camera.ready()) {
                    v.performClick();camera.focus(x/v.getWidth(),y/v.getHeight(),degrees);
                }
                return true;
            }
        });
    }
    void focused(float x,float y) {
        focus.animate().cancel();
        focus.setTranslationX(preview.getLeft()+x*preview.getWidth()-focus.getWidth()*.5f);
        focus.setTranslationY(preview.getTop()+y*preview.getHeight()-focus.getHeight()*.5f);
        focus.setAlpha(1f);focus.setScaleX(1.4f);focus.setScaleY(1.4f);
        focus.animate().scaleX(1f).scaleY(1f).setDuration(230).setInterpolator(Hardware::ease)
                .withEndAction(()->focus.animate().alpha(0).setDuration(920).start()).start();
    }
    private void scale(float value) {
        ratio=camera.zoom(value);
        zoom.setText(String.format(Locale.ROOT,ratio==(int)ratio?"%.0f×":"%.1f×",ratio));
    }
    void flash(boolean on) {
        illuminated=on;
        torch.setTextColor(on?Color.BLACK:WHITE);
        torch.setSelected(on);
        torch.setBackground(shape(on?0xffffcf3e:0xff242426,32));
    }

    void opening() {
        again.setVisibility(View.GONE);
        message.setText(R.string.opening);
        focus.animate().cancel();
        focus.setAlpha(0);
        controls(false);
    }
    void failure(int error) {
        controls(false);
        message.setText(error);
        again.setText(has(Manifest.permission.CAMERA)?R.string.retry:R.string.settings);
        again.setVisibility(View.VISIBLE);
    }
    void started() {
        message.setText("");
        controls(!saving);
    }
    private void controls(boolean active) {
        shutter.setEnabled(active);shutter.setAlpha(active?1:.48f);
        swap.setVisibility(active && next!=null?View.VISIBLE:View.INVISIBLE);
        torch.setVisibility(active && lens!=null && lens.flash?View.VISIBLE:View.INVISIBLE);
        zoom.setVisibility(active && lens!=null && (lens.scale(.5f)<1f || lens.scale(2f)>1f)
                ?View.VISIBLE:View.INVISIBLE);
    }
    void capturing() {
        controls(false);
        shutter.setScaleX(.83f);shutter.setScaleY(.83f);
        shutter.animate().scaleX(1).scaleY(1).setDuration(190).start();
        shade.setAlpha(.9f);
        shade.animate().alpha(0).setDuration(240).start();
        message.setText("");
    }

    void save(byte[] data) {
        if (request!=null) {
            confirm(data);
            return;
        }
        saving=true;
        files.execute(()->{
            Uri result=null;
            try {result=gallery.save(data);} catch (RuntimeException | IOException failed) {}
            final Uri image=result;
            runOnUiThread(()->{
                if (isDestroyed() || isFinishing()) return;
                saving=false;
                controls(camera.ready());
                if (image==null) {message.setText(R.string.save_error);return;}
                message.setText(R.string.saved);
                recent=image;thumbnail(image);
            });
        });
    }
    private void confirm(byte[] jpeg) {
        camera.close();
        reviewing=true;
        files.execute(()->{
            try {
                Bitmap bitmap=Photographs.preview(jpeg,1920);
                runOnUiThread(()->{
                    if (isDestroyed() || isFinishing()) return;
                    confirmation.removeAllViews();
                    ImageView image=new ImageView(this);
                    image.setImageBitmap(bitmap);
                    image.setId(R.id.camera_saved);
                    image.setContentDescription(s(R.string.view_photo));
                    confirmation.addView(image,ROW,ROW);
                    LinearLayout actions=column();
                    actions.setBackgroundColor(0xc0080809);
                    TextView recipient=label(getString(R.string.send_photo,request.caller),14,WHITE,500);
                    recipient.setGravity(Gravity.CENTER);
                    actions.addView(recipient,ROW,FIT);
                    space(actions,12);
                    LinearLayout buttons=row();
                    TextView retry=button(R.id.camera_retake,R.string.retake,WHITE,0xff272728,v->retake());
                    TextView send=button(R.id.camera_send,R.string.use_photo,Color.BLACK,0xffffd246,
                            v->deliver(jpeg));
                    send.setFilterTouchesWhenObscured(true);
                    buttons.addView(retry,new LinearLayout.LayoutParams(0,FIT,1));
                    buttons.addView(new View(this),dp(12),1);
                    buttons.addView(send,new LinearLayout.LayoutParams(0,FIT,1));
                    actions.addView(buttons,ROW,FIT);
                    confirmation.addView(actions,new FrameLayout.LayoutParams(ROW,FIT,Gravity.BOTTOM));
                    actions.setOnApplyWindowInsetsListener((v,w)->{
                        android.graphics.Insets i=w.getInsets(WindowInsets.Type.systemBars()|WindowInsets.Type.displayCutout());
                        v.setPadding(i.left+dp(18),dp(18),i.right+dp(18),i.bottom+dp(18));
                        return w;
                    });
                    confirmation.setVisibility(View.VISIBLE);
                    actions.requestApplyInsets();
                    recipient.announceForAccessibility(recipient.getText());
                });
            } catch (RuntimeException | IOException invalid) {
                runOnUiThread(()->{
                    if (isDestroyed() || isFinishing()) return;
                    reviewing=false;
                    toast(R.string.capture_error);
                    start();
                });
            }
        });
    }
    private void retake() {
        if (!reviewing || !live || saving) return;
        confirmation.setVisibility(View.GONE);
        confirmation.removeAllViews();
        reviewing=false;
        start();
    }
    private void deliver(byte[] jpeg) {
        if (!reviewing || !live || saving || isFinishing() || !hasWindowFocus()) return;
        saving=true;
        confirmation.findViewById(R.id.camera_retake).setEnabled(false);
        confirmation.findViewById(R.id.camera_send).setEnabled(false);
        files.execute(()->{
            Intent result=null;
            try {result=request.deliver(getApplicationContext(),jpeg);}
            catch (RuntimeException | IOException failure) {}
            Intent response=result;
            runOnUiThread(()->{
                if (isDestroyed() || isFinishing()) return;
                if (response==null) toast(R.string.save_error);
                else setResult(RESULT_OK,response);
                finish();
            });
        });
    }
    private void thumbnail(Uri image) {
        files.execute(()->{
            try {
                Bitmap bitmap=gallery.preview(image,350);
                runOnUiThread(()->{
                    if (!isDestroyed() && image.equals(recent)) {
                        last.setImageBitmap(bitmap);
                        last.setVisibility(View.VISIBLE);
                    }
                });
            } catch (RuntimeException | IOException lost) {}
        });
    }
    private void sharePhoto(Uri image) {
        if(!live || !reviewing || !image.equals(recent)) return;
        Intent share=new Intent(Intent.ACTION_SEND).setType("image/jpeg")
                .putExtra(Intent.EXTRA_STREAM,image).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        share.setClipData(ClipData.newRawUri(null,image));
        try {startActivity(Intent.createChooser(share,null));}
        catch (RuntimeException unavailable) {toast(R.string.unavailable);}
    }

    private void review() {
        if (!live || reviewing || recent==null || camera.busy() || saving) return;
        final Uri image=recent;
        files.execute(()->{
            try {
                Bitmap photo=gallery.preview(image,2048);
                runOnUiThread(()->{
                    if (!live || isDestroyed() || reviewing || !image.equals(recent)) return;
                    reviewing=true;
                    Dialog dialog=new Dialog(this,android.R.style.Theme_Material_NoActionBar_Fullscreen);
                    FrameLayout frame=new FrameLayout(this);
                    ImageView view=new ImageView(this);
                    view.setImageBitmap(photo);view.setId(R.id.camera_saved);
                    frame.addView(view,ROW,ROW);
                    TextView close=symbol(R.id.close,"×",R.string.close,v->dialog.dismiss());
                    FrameLayout.LayoutParams p=new FrameLayout.LayoutParams(dp(48),dp(48),Gravity.TOP|Gravity.END);
                    p.topMargin=dp(44);p.rightMargin=dp(18);frame.addView(close,p);
                    camera.close();
                    dialog.setContentView(frame);
                    TextView share=button(R.id.camera_share,R.string.share_photo,WHITE,0xff252528,v->sharePhoto(image));
                    FrameLayout.LayoutParams bar=new FrameLayout.LayoutParams(FIT,FIT,Gravity.BOTTOM|Gravity.CENTER_HORIZONTAL);
                    bar.bottomMargin=dp(46);
                    frame.addView(share,bar);
                    dialog.setOnDismissListener(d->{reviewing=false; start();});
                    dialog.show();
                });
            } catch (RuntimeException | IOException gone) {runOnUiThread(()->toast(R.string.unavailable));}
        });
    }
}
