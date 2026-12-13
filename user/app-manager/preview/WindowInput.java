package org.bndroid.preview;

import android.os.Handler;
import android.os.Looper;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowManager.LayoutParams;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;

import java.lang.reflect.Field;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;

/** Android 16 IME focus and visibility for a single software window. */
final class WindowInput {
    private static Field field(Class<?> type, String name) throws ReflectiveOperationException {
        Field f = type.getDeclaredField(name);
        f.setAccessible(true);
        return f;
    }

    private static Method method(Class<?> type, String name, Class<?>... args)
            throws ReflectiveOperationException {
        Method m = type.getDeclaredMethod(name, args);
        m.setAccessible(true);
        return m;
    }

    // Framework owns creation, restart and deactivation of the editor. Complete
    // its asynchronous start locally. Never parcel an app's EditorInfo (which
    // can contain surrounding text) or grant an external keyboard a connection.
    static void install(InputMethodManager manager) throws ReflectiveOperationException {
        Class<?> invoker = Class.forName("android.view.inputmethod.IInputMethodManagerGlobalInvoker");
        Class<?> service = Class.forName("com.android.internal.view.IInputMethodManager");
        Class<?> client = Class.forName("com.android.internal.inputmethod.IInputMethodClient");
        Class<?> result = Class.forName("com.android.internal.inputmethod.InputBindResult");
        Object delegate = method(invoker, "getService").invoke(null);
        Object localClient = field(InputMethodManager.class, "mClient").get(manager);
        Method complete = client.getMethod("onStartInputResult", result, int.class);
        Object noIme = result.getField("NO_IME").get(null);
        if (delegate == null || localClient == null) throw new IllegalStateException("Missing input client");
        Object local = Proxy.newProxyInstance(service.getClassLoader(), new Class<?>[]{service},
                (proxy, operation, args) -> {
                    try {
                        if ("startInputOrWindowGainedFocus".equals(operation.getName())) {
                            if (args.length != 15 || args[1] != localClient || !Integer.valueOf(0).equals(args[11]))
                                throw new IllegalArgumentException("Unexpected input client or user");
                            // The Framework client queues this on its own Handler.
                            complete.invoke(localClient, noIme, args[14]);
                            return null;
                        }
                        if ("equals".equals(operation.getName())) return proxy == args[0];
                        if ("hashCode".equals(operation.getName())) return System.identityHashCode(proxy);
                        return operation.invoke(delegate, args);
                    } catch (InvocationTargetException wrapped) {
                        throw wrapped.getCause();
                    }
                });
        field(invoker, "sServiceCache").set(null, local);
    }

    private final Object focus, controller;
    private final Method shown, hidden, cancelled;
    private final Object tracker;
    private final int visibilityPhase;
    private Object pending;
    private boolean pendingVisible;
    private final Method preFocus, postFocus, dismiss, requested, setRequested;
    private final InputMethodManager manager;
    private final Object lock;
    private final Field served, connection, editor, handler;
    private final Method getConnection;

    WindowInput(Object root, Object controller, View decor) throws ReflectiveOperationException {
        this.controller = controller;
        focus = root.getClass().getMethod("getImeFocusController").invoke(root);
        preFocus = method(focus.getClass(), "onPreWindowFocus", boolean.class, LayoutParams.class);
        postFocus = method(focus.getClass(), "onPostWindowFocus", View.class, boolean.class, LayoutParams.class);
        dismiss = method(focus.getClass(), "onWindowDismissed");
        requested = controller.getClass().getMethod("getRequestedVisibleTypes");
        setRequested = controller.getClass().getMethod("setRequestedVisibleTypes", int.class, int.class);
        Class<?> tracking = Class.forName("android.view.inputmethod.ImeTracker");
        Class<?> token = Class.forName("android.view.inputmethod.ImeTracker$Token");
        tracker = tracking.getMethod("forLogging").invoke(null);
        visibilityPhase = tracking.getField("PHASE_CLIENT_UPDATE_REQUESTED_VISIBLE_TYPES").getInt(null);
        shown = tracking.getMethod("onShown", token);
        hidden = tracking.getMethod("onHidden", token);
        cancelled = tracking.getMethod("onCancelled", token, int.class);
        installHost();
        manager = decor.getContext().getSystemService(InputMethodManager.class);
        Class<?> type = InputMethodManager.class;
        lock = field(type, "mH").get(manager);
        served = field(type, "mServedView");
        editor = field(type, "mCurrentEditorInfo");
        connection = field(type, "mServedInputConnection");
        handler = field(type, "mServedInputConnectionHandler");
        getConnection = method(connection.getType(), "getInputConnection");
    }

    // The original host sends visibility requests to WindowManager only for
    // compositor-owned windows. Our display acknowledges its own presentations.
    private void installHost() throws ReflectiveOperationException {
        Field host = field(controller.getClass(), "mHost");
        Class<?> type = host.getType();
        Object delegate = host.get(controller);
        host.set(controller, Proxy.newProxyInstance(type.getClassLoader(), new Class<?>[]{type},
                (proxy, operation, args) -> {
                    try {
                        if ("updateRequestedVisibleTypes".equals(operation.getName()) && args[1] != null) {
                            cancel();
                            pending = args[1];
                            pendingVisible = ((int)args[0] & WindowInsets.Type.ime()) != 0;
                            return null;
                        }
                        if ("equals".equals(operation.getName())) return proxy == args[0];
                        if ("hashCode".equals(operation.getName())) return System.identityHashCode(proxy);
                        return operation.invoke(delegate, args);
                    } catch (InvocationTargetException wrapped) {
                        throw wrapped.getCause();
                    }
                }));
    }

    private void cancel() throws ReflectiveOperationException {
        if (pending != null) cancelled.invoke(tracker, pending, visibilityPhase);
        pending = null;
    }

    boolean pending() { return pending != null; }

    void presented(boolean visible) throws ReflectiveOperationException {
        if (pending == null) return;
        if (pendingVisible != visible) {
            cancel();
        } else {
            (visible ? shown : hidden).invoke(tracker, pending);
            pending = null;
        }
    }

    void beforeFocus(boolean active, LayoutParams params) throws ReflectiveOperationException {
        preFocus.invoke(focus, active, params);
        if (!active) {
            cancel();
            request(false);
        }
    }

    void afterFocus(View view, boolean active, LayoutParams params) throws ReflectiveOperationException {
        postFocus.invoke(focus, view, active, params);
        if (!active) return;
        int state = params.softInputMode & LayoutParams.SOFT_INPUT_MASK_STATE;
        if (state == LayoutParams.SOFT_INPUT_STATE_ALWAYS_VISIBLE
                || state == LayoutParams.SOFT_INPUT_STATE_VISIBLE) {
            if (view != null && view.onCheckIsTextEditor()) request(true);
        }
    }

    void detach() throws ReflectiveOperationException {
        cancel();
        dismiss.invoke(focus);
    }

    boolean requested() {
        try {
            return ((int)requested.invoke(controller) & WindowInsets.Type.ime()) != 0;
        } catch (ReflectiveOperationException failure) {
            throw new IllegalStateException("Cannot read IME visibility", failure);
        }
    }

    void request(boolean visible) {
        try {
            int ime = WindowInsets.Type.ime();
            setRequested.invoke(controller, visible ? ime : 0, ime);
        } catch (ReflectiveOperationException failure) {
            throw new IllegalStateException("Cannot update IME visibility", failure);
        }
    }

    static final class Editor {
        final InputConnection input;
        final EditorInfo info;

        Editor(InputConnection input, EditorInfo info) {
            this.input = input;
            this.info = info;
        }
    }

    // Borrow only a live connection belonging to this focused View. A custom
    // editor with a separate Handler cannot be called on the preview thread.
    Editor current(View view, Editor previous) throws ReflectiveOperationException {
        if (!manager.isActive(view)) return null;
        synchronized (lock) {
            if (served.get(manager) != view) return null;
            Object remote = connection.get(manager);
            EditorInfo info = (EditorInfo)editor.get(manager);
            Handler owner = (Handler)handler.get(manager);
            if (remote == null || info == null || (owner != null && owner.getLooper() != Looper.myLooper()))
                return null;
            InputConnection active = (InputConnection)getConnection.invoke(remote);
            if (active == null) return null;
            if (previous != null && previous.input == active && previous.info == info) return previous;
            return new Editor(active, info);
        }
    }
}
