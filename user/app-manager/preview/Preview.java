package org.bndroid.preview;

import android.app.Activity;
import android.app.Application;
import android.app.Instrumentation;
import android.content.res.Resources;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.os.Bundle;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.Parcel;
import android.os.ParcelFileDescriptor;
import android.os.RemoteException;
import android.os.SharedMemory;
import android.os.SystemClock;
import android.util.Log;
import android.view.InputDevice;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;

import java.nio.ByteBuffer;

/**
 * Explicit software preview instrumentation. The target's own Activity,
 * layout inflater, graphics code and input listeners run on the main Looper.
 * The application never gets the display broker's device grants.
 */
public final class Preview extends Instrumentation implements Application.ActivityLifecycleCallbacks {
    private static final int STOP = -2;
    private static final String TAG = "bndroid-preview";
    private static final String SURFACE = "org.bndroid.preview.ISurface";
    private final Handler handler = new Handler(Looper.getMainLooper());
    private IBinder grant;
    private IBinder surface;
    private Activity current;
    private Bitmap bitmap;
    private SharedMemory storage;
    private ByteBuffer buffer;
    private int width, height, sequence;
    private long downTime;
    private View pressed;
    private final Runnable frame = this::tick;

    @Override public void onCreate(Bundle options) {
        super.onCreate(options);
        grant = options.getBinder("surface");
        if (grant == null) throw new IllegalStateException("Missing preview capability");
    }

    @Override public void callActivityOnCreate(Activity activity, Bundle saved) {
        activity.registerActivityLifecycleCallbacks(this);
        super.callActivityOnCreate(activity, saved);
    }

    @Override public void onActivityPostResumed(Activity activity) {
        // ActivityThread is responsible for the real resume transition.
        // The exclusive software display has no SurfaceFlinger window.
        activity.setVisible(false);
        current = activity;
        handler.post(frame);
    }

    private void attach() throws Exception {
        Parcel data = Parcel.obtain(grant), reply = Parcel.obtain();
        try {
            data.writeInterfaceToken("org.bndroid.preview.IGrant");
            if (!grant.transact(1, data, reply, 0)) throw new RemoteException("Preview lookup");
            reply.readException();
            surface = reply.readStrongBinder();
            if (surface == null || reply.dataAvail() != 0) throw new RemoteException("Preview broker");
        } finally {
            data.recycle();
            reply.recycle();
        }
        data = Parcel.obtain(surface);
        reply = Parcel.obtain();
        try {
            data.writeInterfaceToken(SURFACE);
            if (!surface.transact(1, data, reply, 0)) throw new RemoteException("Surface setup");
            reply.readException();
            width = reply.readInt();
            height = reply.readInt();
            ParcelFileDescriptor file = reply.readTypedObject(ParcelFileDescriptor.CREATOR);
            if (file == null || width != 720 || height != 1600 || reply.dataAvail() != 0)
                throw new RemoteException("Invalid surface");
            storage = SharedMemory.fromFileDescriptor(file);
            if (storage.getSize() != width * height * 4) throw new RemoteException("Invalid buffer");
            buffer = storage.mapReadWrite();
            bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
            bitmap.setDensity(current.getResources().getDisplayMetrics().densityDpi);
        } finally {
            data.recycle();
            reply.recycle();
        }
    }

    private void layout(View root) {
        root.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY));
        root.layout(0, 0, width, height);
    }

    // The decor itself stays invisible to WindowManager. Child visibility
    // and enabled state still determine hit testing on the bitmap.
    private void controls(View view, int x, int y) {
        x += view.getLeft();
        y += view.getTop();
        if (view.isClickable() && view.getId() != View.NO_ID) {
            try {
                String name = view.getResources().getResourceEntryName(view.getId());
                Log.i(TAG, "PREVIEW_CONTROL id=" + name + " x=" + (x + view.getWidth()/2)
                        + " y=" + (y + view.getHeight()/2));
            } catch (Resources.NotFoundException ignored) { /* dynamically assigned ID */ }
        }
        if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup)view;
            for (int i = 0; i < group.getChildCount(); ++i) {
                View child = group.getChildAt(i);
                if (child.getVisibility() == View.VISIBLE)
                    controls(child, x - view.getScrollX(), y - view.getScrollY());
            }
        }
    }

    private void draw(View root) throws RemoteException {
        layout(root);
        Canvas canvas = new Canvas(bitmap);
        canvas.drawColor(Color.WHITE);
        root.draw(canvas);
        canvas.setBitmap(null);
        if (sequence == 0) controls(root, 0, 0);
        buffer.clear();
        bitmap.copyPixelsToBuffer(buffer);
        Parcel data = Parcel.obtain(surface), reply = Parcel.obtain();
        try {
            data.writeInterfaceToken(SURFACE);
            data.writeInt(++sequence);
            if (!surface.transact(2, data, reply, 0)) throw new RemoteException("Present");
            reply.readException();
            if (reply.readInt() != sequence || reply.dataAvail() != 0)
                throw new RemoteException("Presentation acknowledgement");
        } finally {
            reply.recycle();
            data.recycle();
        }
    }

    private static View target(View view, int x, int y) {
        if (!view.isEnabled()
                || x < 0 || y < 0 || x >= view.getWidth() || y >= view.getHeight()) return null;
        if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup)view;
            for (int i = group.getChildCount() - 1; i >= 0; --i) {
                View child = group.getChildAt(i);
                if (child.getVisibility() != View.VISIBLE) continue;
                View hit = target(child, x + group.getScrollX() - child.getLeft(),
                        y + group.getScrollY() - child.getTop());
                if (hit != null) return hit;
            }
        }
        return view.isClickable() ? view : null;
    }

    private boolean input() throws RemoteException {
        Parcel data = Parcel.obtain(surface), reply = Parcel.obtain();
        try {
            data.writeInterfaceToken(SURFACE);
            if (!surface.transact(3, data, reply, 0)) throw new RemoteException("Input");
            reply.readException();
            int action = reply.readInt();
            if (action == STOP) {
                releaseSurface();
                return false;
            }
            if (action == -1) return false;
            if (action < 0 || action > MotionEvent.ACTION_MOVE) throw new RemoteException("Input action");
            int x = reply.readInt(), y = reply.readInt();
            if (reply.dataAvail() != 0 || x < 0 || y < 0 || x >= width || y >= height)
                throw new RemoteException("Invalid pointer");
            long now = SystemClock.uptimeMillis();
            View root = current.getWindow().getDecorView();
            // Unattached Views queue their normal click Runnable until a
            // ViewRoot attaches. Dispatch taps directly to the actual View
            // in software preview mode. Other gestures go to the Activity.
            if (action == MotionEvent.ACTION_DOWN) {
                downTime = now;
                pressed = target(root, x, y);
            }
            if (pressed != null) {
                boolean inside = target(root, x, y) == pressed;
                pressed.setPressed(inside && action != MotionEvent.ACTION_UP);
                if (action == MotionEvent.ACTION_UP) {
                    if (inside) pressed.performClick();
                    pressed = null;
                }
                return true;
            }
            MotionEvent e = MotionEvent.obtain(downTime, now, action, x, y, 0);
            e.setSource(InputDevice.SOURCE_TOUCHSCREEN);
            try {
                current.dispatchTouchEvent(e);
            } finally {
                e.recycle();
            }
            return true;
        } finally {
            reply.recycle();
            data.recycle();
        }
    }

    private void tick() {
        if (current == null) return;
        try {
            if (surface == null) attach();
            View root = current.getWindow().getDecorView();
            boolean changed = sequence > 0 && input();
            if (current == null) return;
            if (sequence == 0 || changed || root.isLayoutRequested() || root.isDirty()) draw(root);
            handler.postDelayed(frame, 16);
        } catch (Exception error) {
            throw new IllegalStateException("Software preview failed", error);
        }
    }

    private void releaseSurface() throws RemoteException {
        handler.removeCallbacks(frame);
        current = null;
        pressed = null;
        if (buffer != null) SharedMemory.unmap(buffer);
        if (storage != null) storage.close();
        if (bitmap != null) bitmap.recycle();
        buffer = null;
        storage = null;
        bitmap = null;
        if (surface == null) return;
        Parcel data = Parcel.obtain(surface), reply = Parcel.obtain();
        try {
            data.writeInterfaceToken(SURFACE);
            data.writeInt(sequence);
            if (!surface.transact(4, data, reply, 0)) throw new RemoteException("Surface close");
            reply.readException();
            surface = null;
        } finally {
            reply.recycle();
            data.recycle();
        }
    }

    @Override public void onActivityDestroyed(Activity activity) {
        if (current != activity) return;
        try {
            releaseSurface();
        } catch (RemoteException error) {
            throw new IllegalStateException("Software preview close failed", error);
        }
    }
    @Override public void onActivityPaused(Activity activity) { handler.removeCallbacks(frame); }
    @Override public void onActivityCreated(Activity activity, Bundle state) {}
    @Override public void onActivityStarted(Activity activity) {}
    @Override public void onActivityResumed(Activity activity) {}
    @Override public void onActivityStopped(Activity activity) {}
    @Override public void onActivitySaveInstanceState(Activity activity, Bundle state) {}
}
