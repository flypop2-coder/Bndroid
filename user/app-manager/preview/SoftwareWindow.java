package org.bndroid.preview;

import android.app.Activity;
import android.content.Context;
import android.graphics.Insets;
import android.graphics.Rect;
import android.os.IBinder;
import android.os.SystemClock;
import android.view.Display;
import android.view.View;
import android.view.ViewParent;
import android.view.ViewTreeObserver;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.view.WindowMetrics;

import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Method;

/**
 * Android 16 software window host. The Framework owns attachment, display
 * identity, event dispatch, focus and the View message queue. The broker
 * replaces system composition, so this root is never added to WindowManager
 * and never receives a SurfaceControl or an input-channel grant.
 */
final class SoftwareWindow {
    private final View decor;
    private final Object root;
    private final Object info;
    private final Rect dirty;
    private final Field drawingTime;
    private final Field needsLayout;
    private final Field needsInsets;
    private final Method dispatchInsets, changeTouchMode;
    private final Object manager;
    private final Method readTouchMode;

    private static Field field(Object owner, String name) throws ReflectiveOperationException {
        Field value = owner.getClass().getDeclaredField(name);
        value.setAccessible(true);
        return value;
    }

    private static void dispatch(View view, String name, Class<?>[] params, Object... args)
            throws ReflectiveOperationException {
        Method method = View.class.getDeclaredMethod(name, params);
        method.setAccessible(true);
        method.invoke(view, args);
    }

    SoftwareWindow(Activity activity, int width, int height) throws ReflectiveOperationException {
        decor = activity.getWindow().getDecorView();
        Display display = activity.getDisplay();
        if (display == null || display.getDisplayId() != Display.DEFAULT_DISPLAY
                || decor.isAttachedToWindow() || decor.getParent() != null)
            throw new IllegalStateException("Expected one unowned decor on display 0");
        Class<?> type = Class.forName("android.view.ViewRootImpl");
        Class<?> session = Class.forName("android.view.IWindowSession");
        Class<?> layout = Class.forName("android.view.WindowLayout");
        Constructor<?> ctor = type.getDeclaredConstructor(Context.class, Display.class, session, layout);
        ctor.setAccessible(true);
        // Android 16 otherwise starts a gralloc worker even for a software
        // window. This process uses only the broker's shared Bitmap. Suppress
        // that optional prewarm during construction, restoring the prior value.
        Field prewarmed = type.getDeclaredField("sPreInitializedBufferAllocator");
        prewarmed.setAccessible(true);
        boolean previous = prewarmed.getBoolean(null);
        prewarmed.setBoolean(null, true);
        try {
            root = ctor.newInstance(activity, display,
                    Class.forName("android.view.IWindowSession$Default").getConstructor().newInstance(),
                    layout.getConstructor().newInstance());
        } finally {
            prewarmed.setBoolean(null, previous);
        }
        info = field(root, "mAttachInfo").get(root);
        dirty = (Rect)field(root, "mDirty").get(root);
        needsLayout = field(root, "mLayoutRequested");
        needsInsets = field(root, "mApplyInsetsRequested");
        dispatchInsets = type.getMethod("dispatchApplyInsets", View.class);
        changeTouchMode = type.getDeclaredMethod("ensureTouchMode", boolean.class);
        changeTouchMode.setAccessible(true);
        Class<?> wm = Class.forName("android.view.IWindowManager");
        manager = Class.forName("android.view.WindowManagerGlobal")
                .getMethod("getWindowManagerService").invoke(null);
        readTouchMode = wm.getMethod("isInTouchMode", int.class);
        drawingTime = field(info, "mDrawingTime");
        field(root, "mView").set(root, decor);
        field(root, "mWidth").setInt(root, width);
        field(root, "mHeight").setInt(root, height);
        Rect frame = new Rect(0, 0, width, height);
        // Use the same display state for WindowMetrics and the attached
        // View tree. There is no compositor relayout in this software root.
        Object controller = type.getMethod("getInsetsController").invoke(root);
        Object state = controller.getClass().getMethod("getState").invoke(controller);
        IBinder token = (IBinder)Activity.class.getMethod("getActivityToken").invoke(activity);
        wm.getMethod("getWindowInsets", int.class, IBinder.class, state.getClass())
                .invoke(manager, display.getDisplayId(), token, state);
        Method setFrame = type.getDeclaredMethod("setFrame", Rect.class, boolean.class);
        setFrame.setAccessible(true);
        setFrame.invoke(root, frame, true);
        WindowManager.LayoutParams params = (WindowManager.LayoutParams)field(root, "mWindowAttributes").get(root);
        params.copyFrom(activity.getWindow().getAttributes());
        params.flags &= ~WindowManager.LayoutParams.FLAG_HARDWARE_ACCELERATED;
        field(info, "mRootView").set(info, decor);
        field(info, "mDisplayState").setInt(info, display.getState());
        field(info, "mInTouchMode").setBoolean(info, inTouchMode());
        field(info, "mWindowVisibility").setInt(info, View.VISIBLE);
        // ActivityThread initially hides the decor pending a system window.
        // Make the hierarchy visible on our own display, leaving the Activity
        // itself out of WindowManager. Editors rely on View.isShown().
        decor.setVisibility(View.VISIBLE);
        dispatch(decor, "assignParent", new Class<?>[]{ViewParent.class}, root);
        dispatch(decor, "dispatchAttachedToWindow", new Class<?>[]{info.getClass(), int.class},
                info, View.VISIBLE);
        if (!decor.isAttachedToWindow() || !decor.isShown() || decor.getDisplay() != display
                || decor.getWindowToken() == null)
            throw new IllegalStateException("Incomplete decor attachment");
        focus(true);
        dispatchInsets.invoke(root, decor);
        WindowManager windows = activity.getWindowManager();
        verifyMetrics(windows.getCurrentWindowMetrics(), frame, decor.getRootWindowInsets());
        verifyMetrics(windows.getMaximumWindowMetrics(), frame, decor.getRootWindowInsets());
    }

    private static void verifyMetrics(WindowMetrics metrics, Rect frame, WindowInsets attached) {
        int controls = WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout()
                | WindowInsets.Type.ime();
        WindowInsets reported = metrics.getWindowInsets();
        if (!metrics.getBounds().equals(frame) || metrics.getDensity() != 2f || attached == null
                || reported.getFrame().getWidth() != frame.width() || reported.getFrame().getHeight() != frame.height()
                || !reported.getFrame().equals(attached.getFrame())
                || !reported.getInsets(controls).equals(Insets.NONE)
                || !attached.getInsets(controls).equals(Insets.NONE))
            throw new IllegalStateException("Inconsistent Android software window metrics");
    }

    private boolean inTouchMode() throws ReflectiveOperationException {
        return (boolean)readTouchMode.invoke(manager, Display.DEFAULT_DISPLAY);
    }

    boolean touchMode(boolean enabled) throws ReflectiveOperationException {
        return (boolean)changeTouchMode.invoke(root, enabled);
    }

    void resumeClient(Activity activity) {
        // performResume checks client visibility before onPostResume. By
        // this point handleStartActivity has already made the server side
        // visible, so setVisible(true) would register a second system
        // window. Restore only the bit suppressed by the previous resume.
        if (activity.getWindow().getDecorView() != decor || !decor.isAttachedToWindow())
            throw new IllegalStateException("Lost stopped Activity window");
        try {
            Field client = Activity.class.getDeclaredField("mVisibleFromClient");
            client.setAccessible(true);
            client.setBoolean(activity, true);
        } catch (ReflectiveOperationException error) {
            throw new IllegalStateException("Cannot restore software window visibility", error);
        }
    }

    void focus(boolean active) throws ReflectiveOperationException {
        field(info, "mHasWindowFocus").setBoolean(info, active);
        Field visibility = field(info, "mWindowVisibility");
        int state = active ? View.VISIBLE : View.INVISIBLE;
        boolean changed = visibility.getInt(info) != state;
        visibility.setInt(info, state);
        if (active) {
            decor.setVisibility(View.VISIBLE);
            touchMode(inTouchMode());
            if (!decor.isInTouchMode() && !decor.hasFocus()) decor.restoreDefaultFocus();
        }
        decor.dispatchWindowFocusChanged(active);
        if (changed) {
            decor.dispatchWindowVisibilityChanged(state);
            dispatch(decor, "dispatchVisibilityAggregated", new Class<?>[]{boolean.class}, active);
        }
    }

    boolean invalidated() throws IllegalAccessException {
        return !dirty.isEmpty() || needsLayout.getBoolean(root) || needsInsets.getBoolean(root)
                || decor.isLayoutRequested() || decor.isDirty();
    }

    boolean prepare(int width, int height) throws ReflectiveOperationException {
        drawingTime.setLong(info, SystemClock.uptimeMillis());
        if (needsInsets.getBoolean(root)) dispatchInsets.invoke(root, decor);
        boolean layout = needsLayout.getBoolean(root) || decor.isLayoutRequested() || !decor.isLaidOut();
        needsLayout.setBoolean(root, false);
        dirty.setEmpty();
        if (layout) {
            decor.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY));
            decor.layout(0, 0, width, height);
            decor.getViewTreeObserver().dispatchOnGlobalLayout();
        }
        ViewTreeObserver observer = decor.getViewTreeObserver();
        if (observer.dispatchOnPreDraw()) {
            dirty.set(0, 0, width, height);
            return false;
        }
        observer.dispatchOnDraw();
        return true;
    }

    void close() throws ReflectiveOperationException {
        focus(false);
        dispatch(decor, "dispatchDetachedFromWindow", new Class<?>[0]);
        dispatch(decor, "assignParent", new Class<?>[]{ViewParent.class}, (Object)null);
        field(info, "mRootView").set(info, null);
        field(root, "mView").set(root, null);
        if (decor.isAttachedToWindow() || decor.getParent() != null)
            throw new IllegalStateException("Decor still attached");
    }
}
