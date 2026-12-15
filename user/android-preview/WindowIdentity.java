package org.bndroid.preview;

import android.os.Binder;
import android.os.IInterface;
import android.view.WindowId;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.util.concurrent.CopyOnWriteArraySet;

/** Local Android attachment for one ViewRoot, including its parked lifetime. */
final class WindowIdentity {
    private final Binder token = new Binder();
    private final CopyOnWriteArraySet<IInterface> observers = new CopyOnWriteArraySet<>();
    private final Method gained, lost;
    private volatile boolean focused;

    WindowIdentity(Object info) throws ReflectiveOperationException {
        Class<?> observer = Class.forName("android.view.IWindowFocusObserver");
        gained = observer.getMethod("focusGained", android.os.IBinder.class);
        lost = observer.getMethod("focusLost", android.os.IBinder.class);
        Class<?> type = Class.forName("android.view.IWindowId");
        IInterface local = (IInterface)Proxy.newProxyInstance(type.getClassLoader(),
                new Class<?>[]{type}, (proxy, method, args) -> {
                    switch (method.getName()) {
                        case "asBinder": return token;
                        case "isFocused": return focused;
                        case "registerFocusObserver": observers.add((IInterface)args[0]); return null;
                        case "unregisterFocusObserver": observers.remove((IInterface)args[0]); return null;
                        case "toString": return token.toString();
                        case "hashCode": return token.hashCode();
                        case "equals": return proxy == args[0];
                        default: throw new UnsupportedOperationException(method.getName());
                    }
                });
        token.attachInterface(local, type.getName());
        // View.getWindowId normally obtains these from IWindowSession on demand.
        java.lang.reflect.Field service = info.getClass().getDeclaredField("mIWindowId");
        java.lang.reflect.Field id = info.getClass().getDeclaredField("mWindowId");
        service.setAccessible(true);
        id.setAccessible(true);
        service.set(info, local);
        id.set(info, WindowId.class.getConstructor(type).newInstance(local));
    }

    void focus(boolean active) throws ReflectiveOperationException {
        if (active == focused) return;
        focused = active;
        for (IInterface observer : observers) (active ? gained : lost).invoke(observer, token);
    }

    void close() {
        observers.clear();
    }
}
