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
import android.view.SurfaceHolder.Callback;
import android.view.SurfaceHolder.Callback2;
import android.view.ViewTreeObserver;
import java.util.concurrent.locks.ReentrantLock;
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
    static { System.loadLibrary("bndrdesk"); }
    private static native boolean resizeWindow(Surface surface, int width, int height);
    private static final int PIXEL_LIMIT = 3 * 1024 * 1024;
    private final IdentityHashMap<SurfaceView, Layer> live = new IdentityHashMap<>();
    private final ArrayList<SurfaceView> visible = new ArrayList<>();
    private final View root;
    private Boolean unsupportedApi;
    private volatile boolean changed;
    private HandlerThread consumer;
    private int allocatedPixels;

    private synchronized boolean resizeBudget(int previous, int pixels) {
        if (pixels - previous > PIXEL_LIMIT - allocatedPixels) return false;
        allocatedPixels += pixels - previous;
        return true;
    }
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

    // The guest EGL driver supports ES 2 window producers through the
    // software BufferQueue. Higher versions and Vulkan need another driver.
    private boolean unsupportedGraphics() {
        if (unsupportedApi != null) return unsupportedApi;
        unsupportedApi = false;
        final String android = "http://schemas.android.com/apk/res/android";
        try (XmlResourceParser xml = root.getContext().getAssets().openXmlResourceParser("AndroidManifest.xml")) {
            while (xml.next() != XmlResourceParser.END_DOCUMENT) {
                if (xml.getEventType() != XmlResourceParser.START_TAG || !"uses-feature".equals(xml.getName())
                        || !xml.getAttributeBooleanValue(android, "required", true)) continue;
                String name = xml.getAttributeValue(android, "name");
                int es = xml.getAttributeIntValue(android, "glEsVersion", 0);
                if ((es != 0 && es != 0x00020000)
                        || (name != null && name.startsWith("android.hardware.vulkan"))) {
                    unsupportedApi = true;
                    break;
                }
            }
        } catch (Exception ignored) {
            unsupportedApi = true;
        }
        return unsupportedApi;
    }

    private static boolean supportedContext(SurfaceView view) {
        if (!(view instanceof GLSurfaceView)) return true;
        try {
            Field version = GLSurfaceView.class.getDeclaredField("mEGLContextClientVersion");
            Field thread = GLSurfaceView.class.getDeclaredField("mGLThread");
            version.setAccessible(true);
            thread.setAccessible(true);
            return version.getInt(view) == 2 && thread.get(view) != null;
        } catch (ReflectiveOperationException | SecurityException unavailable) {
            return false;
        }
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
            // GLSurfaceView uses a 32-bit native visual. Ordinary
            // SurfaceView producers can also target a 16-bit reader.
            if (view instanceof GLSurfaceView || format == PixelFormat.RGBX_8888)
                format = PixelFormat.RGBA_8888;
            long pixels = (long)w * h;
            boolean supported = (field("mSurfaceFlags").getInt(view) & PROTECTED) == 0
                    && supportedContext(view) && !unsupportedGraphics()
                    && w <= 4096 && h <= 4096 && pixels <= available
                    && (format == PixelFormat.RGBA_8888 || format == PixelFormat.RGB_565);
            // Resizing must not tear down the EGL context or decoder. Only
            // replace the queue when its format changes or resizing fails.
            if (layer != null && (!supported || format != layer.format || !layer.resize(w, h))) {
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

    private final class Layer implements ImageReader.OnImageAvailableListener {
        private final SurfaceView view;
        private final SurfaceHolder original;
        private final ImageReader reader;
        private final Surface surface;
        private int width, height, pixels, posted;
        private int resizeFrame;
        private long resizeAfter;
        private final int format;
        private boolean rejected;
        private final Rect bounds;
        private final Paint paint = new Paint(Paint.FILTER_BITMAP_FLAG);
        private final boolean skipped;
        private Surface frameworkSurface;
        private Rect frameworkFrame;
        private ViewTreeObserver.OnPreDrawListener preDraw;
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
            Log.i(TAG, "PREVIEW_LAYER_OPEN width=" + width + " height=" + height + " format=" + format);
            // An app may post several frames from surfaceChanged on the
            // UI thread. Drain independently so the queue cannot block it.
            reader.setOnImageAvailableListener(this, readerHandler());
            // Native video clients retain the SurfaceHolder returned before
            // layout, including its identity. Route that holder to the local
            // BufferQueue instead of publishing a second holder. The stock
            // pre-draw would destroy it because there is no compositor parent.
            preDraw = (ViewTreeObserver.OnPreDrawListener)field("mDrawListener").get(view);
            view.getViewTreeObserver().removeOnPreDrawListener(preDraw);
            field("mHaveFrame").setBoolean(view, false);
            frameworkSurface = original.getSurface();
            frameworkFrame = new Rect(original.getSurfaceFrame());
            field("mSurface").set(view, surface);
            original.getSurfaceFrame().set(bounds);
            view.setWillNotDraw(false);
            view.getOverlay().add(content);
            notifyChanged(true);
        }

        boolean resize(int w, int h) throws ReflectiveOperationException {
            if (w == width && h == height) {
                // A producer that received a parcelled Surface in a different
                // process has its own size override. Give old in-flight frames
                // time to drain, then replace the queue if it still uses the
                // original defaults. Respect explicit padding and crops.
                synchronized (this) {
                    if (resizeAfter == 0 || android.os.SystemClock.uptimeMillis() < resizeAfter
                            || bitmap == null || posted == resizeFrame) return true;
                    resizeAfter = 0;
                    return bitmap.getWidth() != reader.getWidth()
                            || bitmap.getHeight() != reader.getHeight();
                }
            }
            if (!resizeWindow(surface, w, h)) return false;
            width = w;
            height = h;
            synchronized (this) {
                resizeAfter = 0;
                if (w != reader.getWidth() || h != reader.getHeight()) {
                    resizeFrame = posted;
                    resizeAfter = android.os.SystemClock.uptimeMillis() + 180;
                    view.postInvalidateDelayed(192);
                }
            }
            original.getSurfaceFrame().set(0, 0, w, h);
            notifyChanged(false);
            return true;
        }

        private void notifyChanged(boolean creating) throws ReflectiveOperationException {
            Callback[] listeners = callbacks();
            field("mIsCreating").setBoolean(view, creating);
            // SurfaceHolder.lockCanvas checks for a non-null parent while
            // callbacks are drawing. An empty control has no native handle,
            // cannot submit transactions and must never survive detachment.
            Field control = field("mSurfaceControl");
            Object previous = control.get(view);
            if (previous == null) {
                java.lang.reflect.Constructor<?> constructor = control.getType().getDeclaredConstructor();
                constructor.setAccessible(true);
                control.set(view, constructor.newInstance());
            }
            field("mDrawingStopped").setBoolean(view, false);
            try {
                if (creating) for (Callback callback : listeners) callback.surfaceCreated(original);
                for (Callback callback : listeners) callback.surfaceChanged(original, format, width, height);
                for (Callback callback : listeners)
                    if (callback instanceof Callback2) ((Callback2)callback).surfaceRedrawNeededAsync(original,
                            () -> view.postInvalidate());
            } finally {
                field("mIsCreating").setBoolean(view, false);
                control.set(view, previous);
            }
        }

        @Override public synchronized void onImageAvailable(ImageReader source) {
            if (closed || reader != source) return;
            try (Image frame = reader.acquireLatestImage()) {
                if (frame == null) return;
                // Native decoders can select a padded buffer geometry and
                // independently crop its visible rectangle.
                int actual = frame.getFormat();
                Rect crop = frame.getCropRect();
                if ((actual != PixelFormat.RGB_565 && actual != PixelFormat.RGBA_8888
                        && actual != PixelFormat.RGBX_8888)
                        || frame.getWidth() > 4096 || frame.getHeight() > 4096
                        || crop.isEmpty() || crop.left < 0 || crop.top < 0
                        || crop.right > frame.getWidth() || crop.bottom > frame.getHeight()) {
                    reject("geometry or format " + actual);
                    return;
                }
                Image.Plane[] planes = frame.getPlanes();
                if (planes.length != 1) { reject("plane count"); return; }
                int width = crop.width(), height = crop.height();
                Image.Plane plane = planes[0];
                ByteBuffer bytes = plane.getBuffer().duplicate();
                int stride = plane.getRowStride();
                int bpp = actual == PixelFormat.RGB_565 ? 2 : 4;
                int row = width * bpp;
                if (plane.getPixelStride() != bpp || stride < crop.right * bpp
                        || bytes.remaining() < (long)(crop.bottom - 1) * stride + crop.right * bpp) {
                    reject("stride " + stride);
                    return;
                }
                bytes.position(bytes.position() + crop.top * stride + crop.left * bpp);
                Bitmap.Config config = bpp == 2 ? Bitmap.Config.RGB_565 : Bitmap.Config.ARGB_8888;
                boolean first = bitmap == null || bitmap.getWidth() != width
                        || bitmap.getHeight() != height || bitmap.getConfig() != config;
                if (first) {
                    if (!resizeBudget(pixels, width * height)) { reject("pixel budget"); return; }
                    pixels = width * height;
                    if (bitmap != null) bitmap.recycle();
                    bitmap = Bitmap.createBitmap(width, height, config);
                    packed = null;
                }
                bitmap.setHasAlpha(actual == PixelFormat.RGBA_8888);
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
                if (first) Log.i(TAG, "PREVIEW_CPU_LAYER width=" + width + " height=" + height + " format=" + actual);
                if (++posted == 2 || posted == 24) Log.i(TAG, "PREVIEW_CPU_PRESENT frames=" + posted);
                changed = true;
                view.postInvalidate();
            } catch (UnsupportedOperationException error) {
                reject(error.getMessage());
            }
        }

        private void reject(String reason) {
            if (!rejected) Log.w(TAG, "PREVIEW_CPU_FORMAT " + reason);
            rejected = true;
        }

        void close() throws ReflectiveOperationException {
            if (closed) return;
            try {
                // Keep draining while the producer finishes its last draw.
                for (Callback callback : callbacks()) callback.surfaceDestroyed(original);
            } finally {
                ReentrantLock lock = (ReentrantLock)field("mSurfaceLock").get(view);
                lock.lock();
                try {
                    field("mDrawingStopped").setBoolean(view, true);
                    field("mSurface").set(view, frameworkSurface);
                    original.getSurfaceFrame().set(frameworkFrame);
                    if (view.isAttachedToWindow()) {
                        view.getViewTreeObserver().addOnPreDrawListener(preDraw);
                    }
                } finally {
                    lock.unlock();
                }
                synchronized (this) {
                    closed = true;
                    reader.setOnImageAvailableListener(null, null);
                    surface.release();
                    reader.close();
                    if (bitmap != null) bitmap.recycle();
                    bitmap = null;
                    packed = null;
                    resizeBudget(pixels, 0);
                    Log.i(TAG, "PREVIEW_LAYER_CLOSE frames=" + posted);
                }
                view.getOverlay().remove(content);
                view.setWillNotDraw(skipped);
            }
        }
    }
}
