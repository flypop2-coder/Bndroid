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
import android.view.Gravity;
import android.view.KeyEvent;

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
    final View decor;
    final WindowInput input;
    private final Method setFrame;
    private final WindowManager.LayoutParams params;
    final Rect bounds = new Rect();
    private final boolean panel;
    private final Object root;
    private final Object info;
    private final Object insetState;
    private boolean surfaceMissing;
    private int keyboardHeight;
    private Insets barInsets = Insets.NONE;
    Insets barInsets() { return barInsets; }
    private boolean keyboardVisible;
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
        this(activity, activity.getWindow().getDecorView(), null, width, height);
    }

    SoftwareWindow(Activity activity, View view, WindowManager.LayoutParams attributes, int width, int height)
            throws ReflectiveOperationException {
        decor = view;
        panel = attributes != null;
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
        insetState = state;
        input = new WindowInput(root, controller, decor);
        IBinder token = (IBinder)Activity.class.getMethod("getActivityToken").invoke(activity);
        wm.getMethod("getWindowInsets", int.class, IBinder.class, state.getClass())
                .invoke(manager, display.getDisplayId(), token, state);
        setFrame = type.getDeclaredMethod("setFrame", Rect.class, boolean.class);
        setFrame.setAccessible(true);
        // setFrame updates the window, not ClientWindowFrames.displayFrame.
        // PopupWindow and ListPopupWindow consult that second rectangle when
        // measuring anchored lists, before the panel gets its own ViewRoot.
        Object frames = field(root, "mTmpFrames").get(root);
        ((Rect)field(frames, "displayFrame").get(frames)).set(frame);
        ((Rect)field(frames, "parentFrame").get(frames)).set(frame);
        bounds.set(frame);
        setFrame.invoke(root, bounds, true);
        params = (WindowManager.LayoutParams)field(root, "mWindowAttributes").get(root);
        params.copyFrom(panel ? attributes : activity.getWindow().getAttributes());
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
        if (!panel) focus(true);
        dispatchInsets.invoke(root, decor);
        if (panel) return;
        WindowManager windows = activity.getWindowManager();
        WindowInsets applied = decor.getRootWindowInsets();
        barInsets = applied.getInsets(WindowInsets.Type.systemBars());
        verifyMetrics(windows.getCurrentWindowMetrics(), frame, applied);
        verifyMetrics(windows.getMaximumWindowMetrics(), frame, decor.getRootWindowInsets());
        Rect displayArea = new Rect();
        decor.getWindowVisibleDisplayFrame(displayArea);
        if (displayArea.isEmpty() || !frame.contains(displayArea))
            throw new IllegalStateException("Invalid visible display bounds " + displayArea);
    }

    private static void verifyMetrics(WindowMetrics metrics, Rect frame, WindowInsets attached) {
        int controls = WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout()
                | WindowInsets.Type.ime();
        WindowInsets reported = metrics.getWindowInsets();
        if (!metrics.getBounds().equals(frame) || metrics.getDensity() != 2f || attached == null
                || reported.getFrame().getWidth() != frame.width() || reported.getFrame().getHeight() != frame.height()
                || !reported.getFrame().equals(attached.getFrame())
                || !reported.getInsets(controls).equals(attached.getInsets(controls))
                || !reported.getInsets(WindowInsets.Type.statusBars()).equals(attached.getInsets(WindowInsets.Type.statusBars()))
                || !reported.getInsets(WindowInsets.Type.navigationBars()).equals(attached.getInsets(WindowInsets.Type.navigationBars()))
                || !reported.getInsets(WindowInsets.Type.displayCutout() | WindowInsets.Type.ime()).equals(Insets.NONE))
            throw new IllegalStateException("Inconsistent Android software window metrics");
    }

    // Publish on the real ViewRootImpl. A listener on an attached descendant
    // and getRootWindowInsets() must see the same result on each change.
    void keyboardInset(boolean visible, int height, int screenWidth, int screenHeight)
            throws ReflectiveOperationException {
        if (height == keyboardHeight && visible == keyboardVisible) return;
        Class<?> source = Class.forName("android.view.InsetsSource");
        int id = source.getField("ID_IME").getInt(null);
        if (!visible) {
            insetState.getClass().getMethod("removeSource", int.class).invoke(insetState, id);
        } else {
            Object ime = insetState.getClass().getMethod("getOrCreateSource", int.class, int.class)
                    .invoke(insetState, id, WindowInsets.Type.ime());
            Rect frame = new Rect(0, screenHeight - height, screenWidth, screenHeight);
            source.getMethod("setFrame", Rect.class).invoke(ime, frame);
            source.getMethod("setVisible", boolean.class).invoke(ime, true);
        }
        keyboardHeight = height;
        keyboardVisible = visible;
        needsInsets.setBoolean(root, true);
        needsLayout.setBoolean(root, true);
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
        visibility(active);
        keyFocus(active);
    }

    void visibility(boolean active) throws ReflectiveOperationException {
        Field visibility = field(info, "mWindowVisibility");
        int state = active ? View.VISIBLE : View.INVISIBLE;
        boolean changed = visibility.getInt(info) != state;
        visibility.setInt(info, state);
        if (active && !panel) decor.setVisibility(View.VISIBLE);
        if (changed) {
            decor.dispatchWindowVisibilityChanged(state);
            dispatch(decor, "dispatchVisibilityAggregated", new Class<?>[]{boolean.class}, active);
        }
    }

    void keyFocus(boolean active) throws ReflectiveOperationException {
        Field focus = field(info, "mHasWindowFocus");
        if (focus.getBoolean(info) == active) return;
        input.beforeFocus(active, params);
        focus.setBoolean(info, active);
        if (active) {
            touchMode(inTouchMode());
            if (!decor.isInTouchMode() && !decor.hasFocus()) decor.restoreDefaultFocus();
        }
        decor.dispatchWindowFocusChanged(active);
        input.afterFocus(decor.findFocus(), active, params);
    }

    View focused(Activity activity) {
        return panel ? decor.findFocus() : activity.getCurrentFocus();
    }

    boolean dispatchKey(Activity activity, KeyEvent event) {
        return panel ? decor.dispatchKeyEvent(event) : activity.dispatchKeyEvent(event);
    }

    void update(WindowManager.LayoutParams next) throws IllegalAccessException {
        params.copyFrom(next);
        params.flags &= ~WindowManager.LayoutParams.FLAG_HARDWARE_ACCELERATED;
        needsLayout.setBoolean(root, true);
    }

    private static int spec(int extent, int requested) {
        if (requested == WindowManager.LayoutParams.WRAP_CONTENT)
            return View.MeasureSpec.makeMeasureSpec(extent, View.MeasureSpec.AT_MOST);
        return View.MeasureSpec.makeMeasureSpec(requested < 0 ? extent : Math.min(extent, requested),
                View.MeasureSpec.EXACTLY);
    }

    private void measurePanel(int width, int height) throws ReflectiveOperationException {
        decor.measure(spec(width, params.width), spec(height, params.height));
        int gravity = params.gravity;
        if (gravity == Gravity.NO_GRAVITY)
            gravity = params.type >= WindowManager.LayoutParams.FIRST_SUB_WINDOW
                    ? Gravity.TOP | Gravity.START : Gravity.CENTER;
        Rect screen = new Rect(0, 0, width, height);
        int direction = decor.getLayoutDirection();
        Gravity.apply(gravity, decor.getMeasuredWidth(), decor.getMeasuredHeight(), screen,
                params.x + Math.round(params.horizontalMargin * width),
                params.y + Math.round(params.verticalMargin * height), bounds, direction);
        if ((params.flags & WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS) == 0)
            Gravity.applyDisplay(gravity, screen, bounds, direction);
        field(root, "mWidth").setInt(root, bounds.width());
        field(root, "mHeight").setInt(root, bounds.height());
        field(info, "mWindowLeft").setInt(info, bounds.left);
        field(info, "mWindowTop").setInt(info, bounds.top);
        setFrame.invoke(root, bounds, true);
    }

    boolean invalidated() throws IllegalAccessException {
        return !dirty.isEmpty() || needsLayout.getBoolean(root) || needsInsets.getBoolean(root)
                || decor.isLayoutRequested() || decor.isDirty();
    }

    private static boolean needsLayer(View view,int width,int height) {
        if (view.getVisibility()!=View.VISIBLE || view.getAlpha()<=0) return false;
        if (view instanceof android.view.SurfaceView) {
            Rect area=new Rect();
            return !((android.view.SurfaceView)view).getHolder().getSurface().isValid()
                    && view.getGlobalVisibleRect(area)
                    && (long)area.width()*area.height()>=(long)width*height/4;
        }
        if (view instanceof android.view.ViewGroup) {
            android.view.ViewGroup group=(android.view.ViewGroup)view;
            for (int i=0;i<group.getChildCount();i++)
                if (needsLayer(group.getChildAt(i),width,height)) return true;
        }
        return false;
    }

    boolean prepare(int width, int height) throws ReflectiveOperationException {
        drawingTime.setLong(info, SystemClock.uptimeMillis());
        if (needsInsets.getBoolean(root)) dispatchInsets.invoke(root, decor);
        boolean layout = needsLayout.getBoolean(root) || decor.isLayoutRequested() || !decor.isLaidOut();
        needsLayout.setBoolean(root, false);
        dirty.setEmpty();
        if (layout) {
            if (panel) {
                measurePanel(width, height);
            } else {
                decor.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
                        View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY));
            }
            decor.layout(0, 0, bounds.width(), bounds.height());
            decor.getViewTreeObserver().dispatchOnGlobalLayout();
        }
        ViewTreeObserver observer = decor.getViewTreeObserver();
        if (observer.dispatchOnPreDraw()) {
            dirty.set(0, 0, width, height);
            return false;
        }
        observer.dispatchOnDraw();
        if (layout && !panel) {
            boolean missing=needsLayer(decor,width,height);
            if (missing!=surfaceMissing) {
                surfaceMissing=missing;
                android.util.Log.i("bndroid-preview","PREVIEW_LAYER_MISSING value="+(missing?1:0));
            }
        }
        return true;
    }

    void close() throws ReflectiveOperationException {
        focus(false);
        if (surfaceMissing) android.util.Log.i("bndroid-preview","PREVIEW_LAYER_MISSING value=0");
        input.detach();
        dispatch(decor, "dispatchDetachedFromWindow", new Class<?>[0]);
        dispatch(decor, "assignParent", new Class<?>[]{ViewParent.class}, (Object)null);
        field(info, "mRootView").set(info, null);
        field(root, "mView").set(root, null);
        if (decor.isAttachedToWindow() || decor.getParent() != null)
            throw new IllegalStateException("Decor still attached");
    }
}
