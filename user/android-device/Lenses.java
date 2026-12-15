package org.bndroid.device;

import android.graphics.ImageFormat;
import android.graphics.Rect;
import android.graphics.SurfaceTexture;
import android.hardware.camera2.CameraAccessException;
import android.hardware.camera2.CameraCharacteristics;
import android.hardware.camera2.CameraManager;
import android.hardware.camera2.CaptureRequest;
import android.hardware.camera2.params.StreamConfigurationMap;
import android.util.Range;
import android.util.Size;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;

/** Camera IDs may be sparse or symbolic. Use the public stream map of
 * each logical camera, never a device name, assumed ID or hidden physical ID. */
final class Lenses {
    final String id;
    final int facing,orientation,normalFocus;
    final boolean front,canFocus,focusRegion,exposeRegion,flash;
    final Rect sensor;
    final Size[] photos,previews;
    final Range<Float> zoom;
    final float maxDigitalZoom;
    private final int[] modes;

    private Lenses(String id,CameraCharacteristics c,Size[] photos,Size[] previews) {
        this.id=id;this.photos=photos;this.previews=previews;
        facing=or(c.get(CameraCharacteristics.LENS_FACING),CameraCharacteristics.LENS_FACING_EXTERNAL);
        front=facing==CameraCharacteristics.LENS_FACING_FRONT;
        orientation=or(c.get(CameraCharacteristics.SENSOR_ORIENTATION),0);
        sensor=c.get(CameraCharacteristics.SENSOR_INFO_ACTIVE_ARRAY_SIZE);
        flash=Boolean.TRUE.equals(c.get(CameraCharacteristics.FLASH_INFO_AVAILABLE));
        zoom=c.get(CameraCharacteristics.CONTROL_ZOOM_RATIO_RANGE);
        Float max=c.get(CameraCharacteristics.SCALER_AVAILABLE_MAX_DIGITAL_ZOOM);
        maxDigitalZoom=max!=null && sensor!=null?max:1;
        modes=c.get(CameraCharacteristics.CONTROL_AF_AVAILABLE_MODES);
        canFocus=has(CaptureRequest.CONTROL_AF_MODE_AUTO);
        focusRegion=sensor!=null && or(c.get(CameraCharacteristics.CONTROL_MAX_REGIONS_AF),0)>0;
        exposeRegion=sensor!=null && or(c.get(CameraCharacteristics.CONTROL_MAX_REGIONS_AE),0)>0;
        normalFocus=has(CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE)
                ?CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE
                :canFocus?CaptureRequest.CONTROL_AF_MODE_AUTO:CaptureRequest.CONTROL_AF_MODE_OFF;
    }

    private static int or(Integer value,int fallback) { return value==null?fallback:value; }
    private boolean has(int mode) {
        if (modes!=null) for (int k:modes) if (k==mode) return true;
        return false;
    }

    static List<Lenses> discover(CameraManager manager) throws CameraAccessException {
        List<Lenses> found=new ArrayList<>();
        for (String id:manager.getCameraIdList()) {
            try {
                CameraCharacteristics c=manager.getCameraCharacteristics(id);
                StreamConfigurationMap outputs=c.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP);
                if (outputs==null) continue;
                Size[] photos=outputs.getOutputSizes(ImageFormat.JPEG);
                Size[] preview=outputs.getOutputSizes(SurfaceTexture.class);
                if (photos!=null && photos.length>0 && preview!=null && preview.length>0) {
                    found.add(new Lenses(id,c,photos,preview));
                }
            } catch (CameraAccessException | IllegalArgumentException lost) {
                // A removable camera may have gone away during discovery.
            }
        }
        found.sort(Comparator.comparingInt(l->l.facing==CameraCharacteristics.LENS_FACING_BACK?0:l.front?1:2));
        return found;
    }

    static Size choose(Size[] sizes,int a,int b,int pixels) {
        Size best=sizes[0];
        long score=Long.MAX_VALUE;
        for (Size size:sizes) {
            long point=Hardware.stream(size.getWidth(),size.getHeight(),a,b,pixels);
            if (point<score) {score=point;best=size;}
        }
        return best;
    }

    Size picture(int attempt) {
        return choose(photos,4,3,attempt==0?12_600_000:attempt==1?5_000_000:1_920_000);
    }
    Size preview(Size picture,int attempt) {
        return choose(previews,picture.getWidth(),picture.getHeight(),
                attempt==0?1_600_000:attempt==1?921_600:384_000);
    }
    Rect frame(float ratio) {
        if (sensor==null || zoom!=null || ratio<=1) return sensor;
        int x=Hardware.inset(sensor.width(),ratio), y=Hardware.inset(sensor.height(),ratio);
        return new Rect(sensor.left+x,sensor.top+y,sensor.right-x,sensor.bottom-y);
    }
    float scale(float target) {
        return zoom==null?Hardware.zoom(1,maxDigitalZoom,target):Hardware.zoom(zoom.getLower(),zoom.getUpper(),target);
    }
}
