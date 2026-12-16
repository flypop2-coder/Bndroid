package org.bndroid.preview;

import android.app.Activity;
import android.content.Context;
import android.content.ContextWrapper;
import android.graphics.Canvas;
import android.graphics.Rect;
import android.os.IBinder;
import android.os.Looper;
import android.os.SystemClock;
import android.util.Log;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.Window;
import android.view.WindowManager;
import android.view.WindowManager.LayoutParams;

import java.lang.reflect.Field;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Proxy;
import java.util.ArrayList;

/**
 * Application windows on our single software display. The real WindowManager
 * still answers display and metric queries. Child decor trees use the same
 * ViewRootImpl adapter and input stream as the Activity that owns them.
 */
final class PanelHost {
    private static final int MAX_PANELS = 8;
    private static final String TAG = "bndroid-preview";

    private static final class Panel {
        final Activity owner;
        final View view;
        final LayoutParams params = new LayoutParams();
        SoftwareWindow root;
        boolean announced, drawn;

        Panel(Activity activity, View decor, LayoutParams attributes) {
            owner = activity;
            view = decor;
            params.copyFrom(attributes);
        }

        boolean flag(int mask) {
            return (params.flags & mask) != 0;
        }
    }

    private final ArrayList<Panel> panels = new ArrayList<>();
    private Activity active;
    private SoftwareWindow base, focused;
    private Panel gesture, web;
    private boolean intercepted, dirty, installed, closing;
    private int width, height;
    private int shown, removed;

    private static Field member(Class<?> type, String name) throws NoSuchFieldException {
        Field field = type.getDeclaredField(name);
        field.setAccessible(true);
        return field;
    }

    void install(Activity activity) {
        try {
            WindowManager original = activity.getWindowManager();
            WindowManager local = wrap(original, activity);
            member(Activity.class, "mWindowManager").set(activity, local);
            member(Window.class, "mWindowManager").set(activity.getWindow(), local);
            if (installed) return;
            // PopupWindow may obtain its manager from the application
            // context even when its parent View belongs to an Activity.
            Context app = activity.getApplicationContext();
            WindowManager shared = (WindowManager)app.getSystemService(Context.WINDOW_SERVICE);
            while (app instanceof ContextWrapper) app = ((ContextWrapper)app).getBaseContext();
            Object[] services = (Object[])member(app.getClass(), "mServiceCache").get(app);
            synchronized (services) {
                for (int i = 0; i < services.length; i++) {
                    if (shared == null || services[i] != shared) continue;
                    services[i] = wrap(shared, null);
                    installed = true;
                    return;
                }
            }
            throw new IllegalStateException("Missing application WindowManager");
        } catch (ReflectiveOperationException error) {
            throw new IllegalStateException("WindowManager installation failed", error);
        }
    }

    private WindowManager wrap(WindowManager delegate, Activity owner) {
        return (WindowManager)Proxy.newProxyInstance(WindowManager.class.getClassLoader(),
                new Class<?>[]{WindowManager.class}, (proxy, method, args) -> {
                    String name = method.getName();
                    if (method.getDeclaringClass() == Object.class) {
                        if (name.equals("equals")) return proxy == args[0];
                        if (name.equals("hashCode")) return System.identityHashCode(proxy);
                    }
                    if (name.equals("addView") || name.equals("updateViewLayout")
                            || name.equals("removeView") || name.equals("removeViewImmediate")) {
                        if (Looper.myLooper() != Looper.getMainLooper())
                            throw new IllegalStateException("Window operation outside the main Looper");
                        try {
                            View view = (View)args[0];
                            if (name.startsWith("remove")) remove(find(view));
                            else change(owner, view, (LayoutParams)args[1], name.equals("addView"));
                            return null;
                        } catch (ReflectiveOperationException error) {
                            throw new IllegalStateException("Software panel operation failed", error);
                        }
                    }
                    try {
                        Object result = method.invoke(delegate, args);
                        if (result instanceof WindowManager && name.equals("createLocalWindowManager"))
                            return wrap((WindowManager)result, owner);
                        return result;
                    } catch (InvocationTargetException error) {
                        throw error.getCause();
                    }
                });
    }

    private Panel find(View view) {
        for (Panel panel : panels) if (panel.view == view) return panel;
        throw new IllegalArgumentException("Unregistered application window");
    }

    private boolean owns(Activity owner, IBinder token) throws ReflectiveOperationException {
        if (token == null) return false;
        if (token == Activity.class.getMethod("getActivityToken").invoke(owner)) return true;
        View decor = owner.getWindow().peekDecorView();
        if (decor != null && token == decor.getWindowToken()) return true;
        for (Panel panel : panels)
            if (panel.owner == owner && token == panel.view.getWindowToken()) return true;
        return false;
    }

    private void change(Activity expected, View view, LayoutParams params, boolean add)
            throws ReflectiveOperationException {
        Activity owner = expected != null ? expected : active;
        // The Activity retains its primary decor through onStop, including
        // while finishing. Framework can still clear flags after focus loss.
        // This updates the owning window only and cannot attach a new tree.
        if (!add && expected != null && view != null && view == expected.getWindow().peekDecorView()) {
            if (params != expected.getWindow().getAttributes() || params.type < LayoutParams.FIRST_APPLICATION_WINDOW
                    || params.type > LayoutParams.LAST_APPLICATION_WINDOW)
                throw new WindowManager.BadTokenException("Invalid primary window attributes");
            if (expected == active && base != null && base.decor == view) base.update(params);
            return;
        }
        if (closing || owner == null || owner.isDestroyed() || owner.isFinishing()
                || params.type < LayoutParams.FIRST_APPLICATION_WINDOW
                || (params.type > LayoutParams.LAST_APPLICATION_WINDOW && params.type < LayoutParams.FIRST_SUB_WINDOW)
                || params.type > LayoutParams.LAST_SUB_WINDOW
                || (params.token != null ? !owns(owner, params.token)
                        : expected == null || params.type >= LayoutParams.FIRST_SUB_WINDOW))
            throw new WindowManager.BadTokenException("Expected an application window for this Activity");
        if (add) {
            if (panels.size() >= MAX_PANELS || view.getParent() != null)
                throw new IllegalStateException("Panel limit or attached View");
            for (Panel old : panels)
                if (old.view == view) throw new IllegalStateException("Duplicate application window");
            Panel panel = new Panel(owner, view, params);
            view.setLayoutParams(params);
            // An app can recreate its own dialogs on every resume. Keep
            // them behind the same foreground web sheet and restore their
            // original focus order when that sheet goes away.
            if (web != null && web.owner == owner) panels.add(panels.indexOf(web), panel);
            else panels.add(panel);
            if (active == owner) attach(panel);
        } else {
            Panel panel = find(view);
            if (panel.owner != owner || params.type != panel.params.type || params.token != panel.params.token)
                throw new WindowManager.BadTokenException("Panel owner or type changed");
            panel.params.copyFrom(params);
            view.setLayoutParams(params);
            if (panel.root != null) panel.root.update(params);
        }
        dirty = true;
        focus();
    }

    private void attach(Panel panel) throws ReflectiveOperationException {
        if (panel.root == null) {
            panel.root = new SoftwareWindow(active, panel.view, panel.params, width, height);
        } else {
            panel.root.visibility(true);
        }
    }

    void webSheet(Activity owner, View view) {
        Panel panel = find(view);
        if (web != null || panel.owner != owner || active != owner)
            throw new IllegalStateException("Mismatched web panel");
        web = panel;
    }

    boolean webVisible() { return web != null && visible(web); }

    private void remove(Panel panel) throws ReflectiveOperationException {
        if (web == panel) web = null;
        panels.remove(panel);
        if (gesture == panel) gesture = null;
        if (panel.root != null) {
            if (focused == panel.root) focused = null;
            panel.root.close();
            if (panel.announced && panel.owner == active) ++removed;
        }
        dirty = true;
        focus();
    }

    void activate(Activity activity, SoftwareWindow parent, int w, int h) throws ReflectiveOperationException {
        active = activity;
        base = focused = parent;
        width = w;
        height = h;
        for (Panel panel : new ArrayList<>(panels)) if (panel.owner == active) attach(panel);
        focus();
    }

    void pause(Activity activity) throws ReflectiveOperationException {
        if (activity != active) return;
        active = null;
        focused = base = null;
        gesture = null;
        intercepted = false;
        shown = removed = 0;
        for (Panel panel : new ArrayList<>(panels))
            if (panel.owner == activity && panel.root != null) panel.root.focus(false);
    }

    void destroy(Activity activity) {
        closing = true;
        try {
            pause(activity);
            for (Panel panel : new ArrayList<>(panels))
                if (panel.owner == activity && panels.contains(panel)) remove(panel);
        } catch (ReflectiveOperationException error) {
            throw new IllegalStateException("Panel teardown failed", error);
        } finally {
            closing = false;
        }
    }

    private boolean visible(Panel panel) {
        return active == panel.owner && panel.root != null && panel.view.getVisibility() == View.VISIBLE;
    }

    private void focus() throws ReflectiveOperationException {
        if (active == null) return;
        SoftwareWindow target = base;
        for (Panel panel : panels)
            if (visible(panel) && !panel.flag(LayoutParams.FLAG_NOT_FOCUSABLE)) target = panel.root;
        if (target == focused) return;
        SoftwareWindow previous = focused;
        focused = target;
        if (previous != null) previous.keyFocus(false);
        if (focused == target) target.keyFocus(true);
    }

    boolean hasSecurePanel() {
        for (Panel panel : panels)
            if (visible(panel) && (panel.params.flags & LayoutParams.FLAG_SECURE) != 0) return true;
        return false;
    }

    boolean hasVisiblePanel() {
        for (Panel panel : panels) if (visible(panel)) return true;
        return false;
    }

    SoftwareWindow keyboardWindow() {
        return focused;
    }

    boolean back() {
        if (focused == base) return false;
        View target = focused.decor;
        long now = SystemClock.uptimeMillis();
        target.dispatchKeyEvent(new KeyEvent(now, now, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BACK, 0));
        if (target.isAttachedToWindow())
            target.dispatchKeyEvent(new KeyEvent(now, now, KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BACK, 0));
        return true;
    }

    private void deliver(Panel panel, MotionEvent event, boolean outside) throws ReflectiveOperationException {
        MotionEvent local = MotionEvent.obtain(event);
        try {
            Rect r = panel.root.bounds;
            local.offsetLocation(-r.left, panel.root.pan-r.top);
            if (outside) local.setAction(MotionEvent.ACTION_OUTSIDE);
            if (local.getActionMasked() == MotionEvent.ACTION_DOWN) panel.root.touchMode(true);
            panel.view.dispatchTouchEvent(local);
        } finally {
            local.recycle();
        }
    }

    boolean touch(MotionEvent event) throws ReflectiveOperationException {
        int action = event.getActionMasked();
        if (action == MotionEvent.ACTION_DOWN) {
            intercepted = false;
            gesture = null;
            Panel[] snapshot = panels.toArray(new Panel[0]);
            for (int i = snapshot.length - 1; i >= 0; --i) {
                Panel panel = snapshot[i];
                if (!visible(panel) || !panels.contains(panel) || panel.flag(LayoutParams.FLAG_NOT_TOUCHABLE)) continue;
                boolean inside = panel.root.bounds.contains((int)event.getX(), (int)event.getY()+panel.root.pan);
                if (inside || !panel.flag(LayoutParams.FLAG_NOT_TOUCH_MODAL | LayoutParams.FLAG_NOT_FOCUSABLE)) {
                    gesture = panel;
                    intercepted = true;
                    break;
                }
                if (panel.flag(LayoutParams.FLAG_WATCH_OUTSIDE_TOUCH)) deliver(panel, event, true);
            }
        }
        if (gesture != null) deliver(gesture, event, false);
        boolean consumed = intercepted;
        if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
            intercepted = false;
            gesture = null;
        }
        return consumed;
    }

    boolean invalidated() throws ReflectiveOperationException {
        focus();
        if (dirty) return true;
        for (Panel panel : panels) {
            if (panel.owner != active || panel.root == null) continue;
            boolean show = visible(panel);
            if (show != panel.drawn || (show && panel.root.invalidated())) return true;
        }
        return false;
    }

    boolean draw(Canvas canvas, Preview preview, Keyboard keyboard, int ime, PhoneShell slide)
            throws ReflectiveOperationException {
        dirty = false;
        for (Panel panel : new ArrayList<>(panels)) {
            if (panel.owner != active || !panels.contains(panel)) continue;
            panel.drawn = visible(panel);
            if (!panel.drawn) continue;
            panel.root.keyboardInset(keyboard.visible(), ime, width, height);
            if (!panel.root.prepare(width, height)) {
                dirty = true;
                return false;
            }
            if (!panels.contains(panel)) continue;
            Rect r = panel.root.bounds;
            if (panel.flag(LayoutParams.FLAG_DIM_BEHIND))
                canvas.drawColor(Math.max(0, Math.min(255, Math.round(panel.params.dimAmount * 255))) << 24);
            int count = canvas.save();
            if (panel == web && slide != null) slide.slidePanel(canvas);
            panel.root.pan=keyboard.pan(panel.root,ime);
            canvas.translate(0,-panel.root.pan);
            canvas.clipRect(r);
            canvas.translate(r.left, r.top);
            panel.view.draw(canvas);
            canvas.restoreToCount(count);
            if (!panel.announced && !r.isEmpty()) {
                panel.announced = true;
                ++shown;
                Log.i(TAG, "PREVIEW_PANEL type=" + panel.params.type + " x=" + r.left + " y=" + r.top
                        + " width=" + r.width() + " height=" + r.height() + " focus=" + (focused == panel.root ? 1 : 0));
                preview.controls(panel.view, r.left, r.top-panel.root.pan);
            }
        }
        return true;
    }

    void presented(int sequence) {
        if (shown != 0) Log.i(TAG, "PREVIEW_PANEL_FRAME seq=" + sequence);
        if (removed != 0) Log.i(TAG, "PREVIEW_UNCOVERED_FRAME seq=" + sequence);
        shown = removed = 0;
    }
}
