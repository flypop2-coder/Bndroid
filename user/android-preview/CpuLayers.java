package org.bndroid.preview;

import android.content.res.XmlResourceParser;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.Paint;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.drawable.Drawable;
import android.media.Image;
import android.media.ImageReader;
import android.opengl.GLSurfaceView;
import android.os.Handler;
import android.os.HandlerThread;
import android.util.Log;
import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.View;
import android.view.ViewGroup;

import java.lang.reflect.Field;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.IdentityHashMap;

/** Adapter for the software window. ImageReader owns the BufferQueue and
 * native Surface. The app never receives the broker's scanout image. */
final class CpuLayers {
    private static final String TAG = "bndroid-preview";
    private static final int PIXEL_LIMIT = 3 * 1024 * 1024;
    private final IdentityHashMap<SurfaceView, Layer> live = new IdentityHashMap<>();
    private final ArrayList<SurfaceView> visible = new ArrayList<>();
    private final View root;
    private Boolean needsGpu;
    private volatile boolean changed;
    private HandlerThread consumer;
    // SurfaceControl flags on the same SDK as the SurfaceView internals.
    private static final int PROTECTED = 0x40 | 0x80 | 0x800;

    private Handler readerHandler() {
        if (consumer == null) {
            consumer = new HandlerThread("BndroidLayers");
            consumer.start();
        }
        return new Handler(consumer.getLooper());
    }

    private void releaseIdleConsumer() {
        if (live.isEmpty() && consumer != null) {
            consumer.quitSafely();
            consumer = null;
        }
    }

    CpuLayers(View root) { this.root = root; }

    private static Field field(String name) throws ReflectiveOperationException {
        Field field = SurfaceView.class.getDeclaredField(name);
        field.setAccessible(true);
        return field;
    }

    private static int requested(SurfaceView view, String key, int fallback)
            throws ReflectiveOperationException {
        int value = field(key).getInt(view);
        return value > 0 ? value : fallback;
    }

    // A GLSurfaceView creates an EGL thread on its first surfaceCreated.
    // Do not advertise accelerated surfaces without the corresponding driver.
    private boolean gpuRequired() {
        if (needsGpu != null) return needsGpu;
        needsGpu = false;
        final String android = "http://schemas.android.com/apk/res/android";
        try (XmlResourceParser xml = root.getContext().getAssets().openXmlResourceParser("AndroidManifest.xml")) {
            while (xml.next() != XmlResourceParser.END_DOCUMENT) {
                if (xml.getEventType() != XmlResourceParser.START_TAG || !"uses-feature".equals(xml.getName())
                        || !xml.getAttributeBooleanValue(android, "required", true)) continue;
                String name = xml.getAttributeValue(android, "name");
                if (xml.getAttributeIntValue(android, "glEsVersion", 0) != 0
                        || (name != null && name.startsWith("android.hardware.vulkan"))) {
                    needsGpu = true;
                    break;
                }
            }
        } catch (Exception ignored) {
            needsGpu = true;
        }
        return needsGpu;
    }

    private void collect(View view) {
        if (view.getVisibility() != View.VISIBLE || view.getAlpha() <= 0) return;
        if (view instanceof SurfaceView && view.isShown() && view.getWidth() > 0 && view.getHeight() > 0)
            visible.add((SurfaceView)view);
        if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup)view;
            for (int i = 0; i < group.getChildCount(); ++i) collect(group.getChildAt(i));
        }
    }

    boolean invalidated() { return changed; }

    boolean prepare(int width, int height) throws ReflectiveOperationException {
        changed = false;
        visible.clear();
        collect(root);
        if (visible.isEmpty() && live.isEmpty()) return false;
        for (SurfaceView stale : new ArrayList<>(live.keySet()))
            if (!visible.contains(stale)) live.remove(stale).close();
        long available = PIXEL_LIMIT;
        boolean missing = false;
        for (SurfaceView view : visible) {
            if (!view.isAttachedToWindow()) continue;
            Layer layer = live.get(view);
            int w = requested(view, "mRequestedWidth", view.getWidth());
            int h = requested(view, "mRequestedHeight", view.getHeight());
            int format = requested(view, "mRequestedFormat", PixelFormat.RGBA_8888);
            if (format == PixelFormat.RGBX_8888) format = PixelFormat.RGBA_8888;
            long pixels = (long)w * h;
            boolean supported = (field("mSurfaceFlags").getInt(view) & PROTECTED) == 0
                    && !(view instanceof GLSurfaceView) && !gpuRequired()
                    && w <= 4096 && h <= 4096 && pixels <= available
                    && (format == PixelFormat.RGBA_8888 || format == PixelFormat.RGB_565);
            if (layer != null && (!supported || w != layer.width || h != layer.height || format != layer.format)) {
                live.remove(view).close();
                layer = null;
            }
            if (supported && layer == null && live.size() < 4 && !view.getHolder().getSurface().isValid()) {
                layer = new Layer(view, w, h, format);
                live.put(view, layer);
                layer.start();
            }
            if (layer != null) {
                available -= pixels;
                layer.content.setBounds(0, 0, view.getWidth(), view.getHeight());
            }
            if (layer == null ? !view.getHolder().getSurface().isValid() : layer.bitmap == null) {
                Rect area = new Rect();
                missing |= view.getGlobalVisibleRect(area)
                        && (long)area.width() * area.height() >= (long)width * height / 4;
            }
        }
        releaseIdleConsumer();
        return missing;
    }

    void close() throws ReflectiveOperationException {
        for (Layer layer : new ArrayList<>(live.values())) layer.close();
        live.clear();
        releaseIdleConsumer();
        visible.clear();
        changed = false;
    }

    private final class Layer implements SurfaceHolder, ImageReader.OnImageAvailableListener {
        private final SurfaceView view;
        private final SurfaceHolder original;
        private final ImageReader reader;
        private final Surface surface;
        private final int width, height, format;
        private final Rect bounds;
        private final Paint paint = new Paint(Paint.FILTER_BITMAP_FLAG);
        private final boolean skipped;
        private boolean creating;
        private volatile boolean closed;
        private volatile Bitmap bitmap;
        private ByteBuffer packed;
        final Drawable content = new Drawable() {
            @Override public void draw(Canvas canvas) {
                synchronized (Layer.this) {
                    if (!closed && bitmap != null) canvas.drawBitmap(bitmap, null, getBounds(), paint);
                }
            }
            @Override public void setAlpha(int alpha) { paint.setAlpha(alpha); }
            @Override public void setColorFilter(ColorFilter filter) { paint.setColorFilter(filter); }
            @Override public int getOpacity() { return PixelFormat.TRANSLUCENT; }
        };

        Layer(SurfaceView view, int width, int height, int format) {
            this.view = view;
            this.width = width;
            this.height = height;
            this.format = format;
            original = view.getHolder();
            skipped = view.willNotDraw();
            bounds = new Rect(0, 0, width, height);
            reader = ImageReader.newInstance(width, height, format, 2);
            surface = reader.getSurface();
        }

        private Callback[] callbacks() throws ReflectiveOperationException {
            ArrayList<?> list = (ArrayList<?>)field("mCallbacks").get(view);
            synchronized (list) { return list.toArray(new Callback[0]); }
        }

        void start() throws ReflectiveOperationException {
            Callback[] listeners = callbacks();
            // An app may post several frames from surfaceChanged on the
            // UI thread. Drain independently so the queue cannot block it.
            reader.setOnImageAvailableListener(this, readerHandler());
            // Keep ViewRootImpl's inactive native surface separate. Framework
            // pre-draw releases it when there is no SurfaceControl parent.
            field("mSurfaceHolder").set(view, this);
            view.setWillNotDraw(false);
            view.getOverlay().add(content);
            creating = true;
            try {
                for (Callback callback : listeners) callback.surfaceCreated(this);
                for (Callback callback : listeners) callback.surfaceChanged(this, format, width, height);
            } finally {
                creating = false;
            }
            for (Callback callback : listeners)
                if (callback instanceof Callback2) ((Callback2)callback).surfaceRedrawNeededAsync(this,
                        () -> view.postInvalidate());
        }

        @Override public synchronized void onImageAvailable(ImageReader source) {
            if (closed || reader != source) return;
            try (Image frame = reader.acquireLatestImage()) {
                if (frame == null) return;
                Image.Plane[] planes = frame.getPlanes();
                if (planes.length != 1 || frame.getWidth() != width || frame.getHeight() != height
                        || frame.getFormat() != format) return;
                Image.Plane plane = planes[0];
                ByteBuffer bytes = plane.getBuffer().duplicate();
                int stride = plane.getRowStride();
                int bpp = format == PixelFormat.RGB_565 ? 2 : 4;
                int row = width * bpp;
                if (plane.getPixelStride() != bpp || stride < row
                        || bytes.remaining() < (long)(height - 1) * stride + row) return;
                boolean first = bitmap == null;
                if (first) bitmap = Bitmap.createBitmap(width, height,
                        bpp == 2 ? Bitmap.Config.RGB_565 : Bitmap.Config.ARGB_8888);
                if (stride == bitmap.getRowBytes() && bytes.remaining() >= bitmap.getByteCount()) {
                    bitmap.copyPixelsFromBuffer(bytes);
                } else {
                    if (packed == null) packed = ByteBuffer.allocateDirect(bitmap.getByteCount());
                    packed.clear();
                    int start = bytes.position();
                    for (int y = 0; y < height; ++y) {
                        int offset = start + y * stride;
                        bytes.limit(offset + row);
                        bytes.position(offset);
                        packed.position(y * bitmap.getRowBytes());
                        packed.put(bytes);
                    }
                    packed.rewind();
                    bitmap.copyPixelsFromBuffer(packed);
                }
                if (first) Log.i(TAG, "PREVIEW_CPU_LAYER width=" + width + " height=" + height + " format=" + format);
                changed = true;
                view.postInvalidate();
            }
        }

        void close() throws ReflectiveOperationException {
            if (closed) return;
            try {
                // Keep draining while the producer finishes its last draw.
                for (Callback callback : callbacks()) callback.surfaceDestroyed(this);
            } finally {
                synchronized (this) {
                    closed = true;
                    reader.setOnImageAvailableListener(null, null);
                    surface.release();
                    reader.close();
                    if (bitmap != null) bitmap.recycle();
                    bitmap = null;
                    packed = null;
                }
                view.getOverlay().remove(content);
                view.setWillNotDraw(skipped);
                field("mSurfaceHolder").set(view, original);
            }
        }

        @Override public void addCallback(Callback callback) { original.addCallback(callback); }
        @Override public void removeCallback(Callback callback) { original.removeCallback(callback); }
        @Override public boolean isCreating() { return creating; }
        @Override public Surface getSurface() { return surface; }
        @Override public Rect getSurfaceFrame() { return new Rect(bounds); }
        @Override public void setFixedSize(int w, int h) { original.setFixedSize(w, h); }
        @Override public void setSizeFromLayout() { original.setSizeFromLayout(); }
        @Override public void setKeepScreenOn(boolean on) { original.setKeepScreenOn(on); }
        @Override public void setType(int type) { original.setType(type); }
        @Override public void setFormat(int next) {
            original.setFormat(next);
            view.postInvalidate();
        }
        @Override public Canvas lockCanvas() { return lockCanvas(null); }
        @Override public Canvas lockCanvas(Rect dirty) {
            if (closed) return null;
            try { return surface.lockCanvas(dirty); }
            catch (Surface.OutOfResourcesException | IllegalArgumentException unavailable) { return null; }
        }
        @Override public Canvas lockHardwareCanvas() {
            throw new UnsupportedOperationException("Hardware Canvas unavailable");
        }
        @Override public void unlockCanvasAndPost(Canvas canvas) { surface.unlockCanvasAndPost(canvas); }
    }
}
