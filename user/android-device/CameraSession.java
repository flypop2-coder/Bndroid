package org.bndroid.device;

import android.graphics.ImageFormat;
import android.graphics.Rect;
import android.graphics.SurfaceTexture;
import android.hardware.camera2.CameraAccessException;
import android.hardware.camera2.CameraCaptureSession;
import android.hardware.camera2.CameraDevice;
import android.hardware.camera2.CameraManager;
import android.hardware.camera2.CaptureFailure;
import android.hardware.camera2.CaptureRequest;
import android.hardware.camera2.TotalCaptureResult;
import android.hardware.camera2.params.MeteringRectangle;
import android.hardware.camera2.params.OutputConfiguration;
import android.hardware.camera2.params.SessionConfiguration;
import android.media.Image;
import android.media.ImageReader;
import android.os.Handler;
import android.os.Looper;
import android.util.Size;
import android.view.Surface;
import java.nio.ByteBuffer;
import java.util.Arrays;
import java.util.List;

/**
 * All session state belongs to the main Looper. Camera2 produces frames
 * asynchronously. Each open/configure attempt has its own generation.
 * Invalidated callbacks may close their own resources, never a new lens.
 */
final class CameraSession {
    final CameraActivity owner;
    private final CameraManager manager;
    private final Handler queue=new Handler(Looper.getMainLooper());
    private CameraDevice device;
    private CameraCaptureSession session;
    private ImageReader reader;
    private Surface surface;
    private CaptureRequest.Builder live;
    private int generation,attempt;
    private boolean shooting,ready,light;
    private MeteringRectangle[] regions;
    private float zoom=1;
    private Lenses lens;
    private Size preview;
    private final Runnable deadline=()->{if(!ready) fail();};
    private final Runnable expired=()->{if(shooting) failPhoto();};
    private final Runnable reset=()->{
        if (shooting || session==null) return;
        try {
            regions=null;
            live=device.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW);
            live.addTarget(surface);
            repeat();
        } catch (CameraAccessException | RuntimeException failure) {fail();}
    };

    CameraSession(CameraActivity page) {
        owner=page;manager=page.getSystemService(CameraManager.class);
    }

    private boolean valid(int token) {return token==generation && owner.live;}
    boolean busy() {return shooting;}
    boolean ready() {return ready && !shooting && session!=null;}
    boolean opening() {return device!=null || lens!=null;}

    void open(String preferred) {
        close();
        if (!owner.live || !owner.preview.isAvailable()) return;
        final int token=generation;
        owner.opening();
        try {
            List<Lenses> all=Lenses.discover(manager);
            if (all.isEmpty()) {fail();return;}
            lens=all.get(0);
            for (Lenses item:all) if (item.id.equals(preferred)) lens=item;
            owner.selected(lens,all);
            queue.postDelayed(deadline,9000);
            manager.openCamera(lens.id,owner.getMainExecutor(),new CameraDevice.StateCallback() {
                @Override public void onOpened(CameraDevice camera) {
                    if (!valid(token)) {camera.close();return;}
                    device=camera;
                    configure(token);
                }
                @Override public void onDisconnected(CameraDevice camera) {lost(camera);}
                @Override public void onError(CameraDevice camera,int code) {lost(camera);}
                private void lost(CameraDevice camera) {
                    camera.close();
                    if (valid(token)) fail();
                }
            });
        } catch (CameraAccessException | RuntimeException failure) {fail();}
    }

    private void configure(int token) {
        if (!valid(token)) return;
        try {
            Size jpeg=lens.picture(attempt);
            preview=lens.preview(jpeg,attempt);
            SurfaceTexture texture=owner.preview.getSurfaceTexture();
            if (texture==null) {fail();return;}
            texture.setDefaultBufferSize(preview.getWidth(),preview.getHeight());
            owner.frame(lens,preview);
            surface=new Surface(texture);
            ImageReader images=ImageReader.newInstance(jpeg.getWidth(),jpeg.getHeight(),ImageFormat.JPEG,2);
            reader=images;
            images.setOnImageAvailableListener(source->{
                if (!valid(token) || source!=reader) return;
                byte[] jpegData;
                try (Image image=source.acquireNextImage()) {
                    if (image==null || !shooting) return;
                    ByteBuffer input=image.getPlanes()[0].getBuffer();
                    if (input.remaining()<4 || input.remaining()>48*1024*1024) {failPhoto();return;}
                    jpegData=new byte[input.remaining()];
                    input.get(jpegData);
                } catch (RuntimeException failure) {failPhoto();return;}
                queue.removeCallbacks(expired);
                shooting=false;
                owner.save(jpegData);
                restore();
            },queue);
            CameraCaptureSession.StateCallback state=new CameraCaptureSession.StateCallback(){
                @Override public void onConfigured(CameraCaptureSession next) {
                    if (!valid(token) || images!=reader) {next.close();return;}
                    session=next;
                    try {
                        live=device.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW);
                        live.addTarget(surface);
                        repeat();
                    } catch (CameraAccessException | RuntimeException failure) {retry(token);}
                }
                @Override public void onConfigureFailed(CameraCaptureSession broken) {
                    broken.close();
                    if(valid(token) && images==reader) retry(token);
                }
            };
            device.createCaptureSession(new SessionConfiguration(SessionConfiguration.SESSION_REGULAR,
                    Arrays.asList(new OutputConfiguration(surface),new OutputConfiguration(images.getSurface())),
                    owner.getMainExecutor(),state));
        } catch (CameraAccessException | RuntimeException failure) {retry(token);}
    }

    private void retry(int token) {
        if (!valid(token)) return;
        dropSession();
        if (++attempt>2) fail();
        else queue.post(()->configure(token));
    }

    private void tune(CaptureRequest.Builder request) {
        request.set(CaptureRequest.CONTROL_AF_MODE,regions!=null && lens.canFocus
                ?CaptureRequest.CONTROL_AF_MODE_AUTO:lens.normalFocus);
        if (lens.zoom!=null) request.set(CaptureRequest.CONTROL_ZOOM_RATIO,zoom);
        else if (lens.sensor!=null && lens.maxDigitalZoom>1)
            request.set(CaptureRequest.SCALER_CROP_REGION,lens.frame(zoom));
        if (regions!=null && lens.focusRegion) request.set(CaptureRequest.CONTROL_AF_REGIONS,regions);
        if (regions!=null && lens.exposeRegion) request.set(CaptureRequest.CONTROL_AE_REGIONS,regions);
        if (lens.flash) request.set(CaptureRequest.FLASH_MODE,light?CaptureRequest.FLASH_MODE_TORCH:CaptureRequest.FLASH_MODE_OFF);
    }

    private void repeat() throws CameraAccessException {
        tune(live);
        live.set(CaptureRequest.CONTROL_AF_TRIGGER,CaptureRequest.CONTROL_AF_TRIGGER_IDLE);
        session.setRepeatingRequest(live.build(),new CameraCaptureSession.CaptureCallback(){
            @Override public void onCaptureCompleted(CameraCaptureSession active,CaptureRequest request,TotalCaptureResult result) {
                if (session==active && !ready && owner.live) {
                    queue.removeCallbacks(deadline);ready=true;
                    owner.started();
                }
            }
        },queue);
    }

    void flash(boolean enabled) {
        if (!ready() || !lens.flash) return;
        light=enabled;
        try {repeat();owner.flash(light);}
        catch (CameraAccessException | RuntimeException failure) {light=false;reset.run();owner.flash(false);}
    }
    float zoom(float value) {
        if (!ready()) return zoom;
        float next=lens.scale(value);
        if (next==zoom) return zoom;
        zoom=next;
        if (regions!=null) {
            queue.removeCallbacks(reset);
            reset.run();
        } else try { repeat(); }
        catch (CameraAccessException | RuntimeException error) {zoom=1;reset.run();}
        return zoom;
    }
    void focus(float x,float y,int rotation) {
        if (!ready() || lens.sensor==null || !(lens.canFocus || lens.exposeRegion)) return;
        Rect r=lens.frame(zoom);
        if (r.width()<4 || r.height()<4) return;
        int half=Math.max(1,Math.min(r.width(),r.height())/12);
        float u=Hardware.point(x,y,rotation,lens.front,false);
        float v=Hardware.point(x,y,rotation,lens.front,true);
        int a=preview.getWidth(),b=preview.getHeight();
        int cx=r.left+Hardware.meter(u,r.width(),r.height(),a,b,half);
        int cy=r.top+Hardware.meter(v,r.height(),r.width(),b,a,half);
        regions=new MeteringRectangle[]{new MeteringRectangle(cx-half,cy-half,2*half,2*half,
                MeteringRectangle.METERING_WEIGHT_MAX)};
        try {
            queue.removeCallbacks(reset);
            repeat();
            if (lens.canFocus) {
                live.set(CaptureRequest.CONTROL_AF_TRIGGER,CaptureRequest.CONTROL_AF_TRIGGER_START);
                session.capture(live.build(),null,queue);
                live.set(CaptureRequest.CONTROL_AF_TRIGGER,CaptureRequest.CONTROL_AF_TRIGGER_IDLE);
            }
            queue.postDelayed(reset,3500);
            owner.focused(x,y);
        } catch (CameraAccessException | RuntimeException failure) {reset.run();}
    }

    void take(int degrees) {
        if (!ready()) return;
        shooting=true;
        owner.capturing();
        try {
            CaptureRequest.Builder still=device.createCaptureRequest(CameraDevice.TEMPLATE_STILL_CAPTURE);
            still.addTarget(reader.getSurface());
            tune(still);
            still.set(CaptureRequest.JPEG_ORIENTATION,degrees);
            still.set(CaptureRequest.JPEG_QUALITY,(byte)94);
            session.capture(still.build(),new CameraCaptureSession.CaptureCallback(){
                @Override public void onCaptureFailed(CameraCaptureSession source,CaptureRequest req,CaptureFailure error) {
                    if (source==session && shooting) failPhoto();
                }
            },queue);
            queue.postDelayed(expired,9500);
        } catch (CameraAccessException | RuntimeException error) {failPhoto();}
    }

    private void restore() {
        queue.removeCallbacks(reset);queue.postDelayed(reset,240);
    }
    private void failPhoto() {
        if (!shooting) return;
        // A timed-out JPEG must not be attributed to a subsequent shutter.
        close();
        owner.failure(R.string.capture_error);
    }
    private void fail() {close();owner.failure(R.string.camera_busy);}
    private void dropSession() {
        ready=false;shooting=false;
        if (session!=null) {session.close();session=null;}
        if (reader!=null) {reader.close();reader=null;}
        if (surface!=null) {surface.release();surface=null;}
        live=null;
    }
    void close() {
        generation++;
        queue.removeCallbacksAndMessages(null);
        dropSession();
        if (device!=null) {device.close();device=null;}
        lens=null;light=false;regions=null;zoom=1;attempt=0;
    }
}
