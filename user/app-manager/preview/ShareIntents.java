package org.bndroid.preview;

import android.app.Activity;
import android.content.ClipData;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.IBinder;
import android.util.Log;

import java.lang.reflect.Field;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.util.HashSet;
import java.util.Set;
import java.util.function.Consumer;
import java.util.function.Supplier;

/** Android 16 local implicit SEND receiver. No URI grant leaves this app process. */
final class ShareIntents {
    private final String packageName, document;
    private final Supplier<Activity> foreground;
    private final Handler handler;
    private final ShareSheet sheet;
    private final Object thread, caller;
    private final Method token, sendResult;
    private final Set<String> authorities;

    static void install(Context context, Bundle options, Supplier<Activity> foreground,
                        Handler handler, ShareSheet sheet) {
        try {
            new ShareIntents(context, options, foreground, handler, sheet);
        } catch (ReflectiveOperationException error) {
            throw new IllegalStateException("Cannot install local SEND receiver", error);
        }
    }

    private ShareIntents(Context context, Bundle options, Supplier<Activity> foreground,
                         Handler handler, ShareSheet sheet) throws ReflectiveOperationException {
        this.foreground = foreground;
        this.handler = handler;
        this.sheet = sheet;
        packageName = context.getPackageName();
        document = options.getString("documentUri");
        authorities = new HashSet<>(options.getStringArrayList("shareAuthorities"));
        Class<?> type = Class.forName("android.app.ActivityThread");
        thread = type.getMethod("currentActivityThread").invoke(null);
        Method application = type.getDeclaredMethod("getApplicationThread");
        application.setAccessible(true);
        caller = application.invoke(thread);
        token = Activity.class.getMethod("getActivityToken");
        sendResult = type.getDeclaredMethod("sendActivityResult", IBinder.class, String.class,
                int.class, int.class, Intent.class);
        sendResult.setAccessible(true);
        if (caller == null) throw new IllegalStateException("Missing application thread");
        wrap("ActivityTaskManager");
        if (document != null || !authorities.isEmpty()) wrap("ActivityManager");
    }

    private void wrap(String name) throws ReflectiveOperationException {
        Class<?> owner = Class.forName("android.app." + name);
        Class<?> api = Class.forName("android.app.I" + name);
        Object delegate = owner.getMethod("getService").invoke(null);
        Field singleton = owner.getDeclaredField("I" + name + "Singleton");
        singleton.setAccessible(true);
        Field instance = Class.forName("android.util.Singleton").getDeclaredField("mInstance");
        instance.setAccessible(true);
        if (delegate == null) throw new IllegalStateException("Missing " + name);
        instance.set(singleton.get(null), Proxy.newProxyInstance(api.getClassLoader(), new Class<?>[]{api},
                (proxy, method, args) -> {
                    try {
                        if ("startActivity".equals(method.getName()) && route(args)) return 0;
                        // Some apps grant read permission to the system chooser before
                        // launching it. The inline chooser already has the app's access.
                        if ("grantUriPermission".equals(method.getName()) && args.length == 5
                                && args[0] == caller && "android".equals(args[1])
                                && Integer.valueOf(Intent.FLAG_GRANT_READ_URI_PERMISSION).equals(args[3])
                                && Integer.valueOf(0).equals(args[4]) && local((Uri)args[2])) {
                            Log.i("bndroid-preview", "PREVIEW_CHOOSER_READ user=0");
                            return null;
                        }
                        return method.invoke(delegate, args);
                    } catch (InvocationTargetException failure) {
                        throw failure.getCause();
                    }
                }));
    }

    private boolean local(Uri uri) {
        return uri != null && "content".equals(uri.getScheme()) && uri.getUserInfo() == null
                && (uri.toString().equals(document) || authorities.contains(uri.getAuthority()));
    }

    private static boolean implicit(Intent intent) {
        return intent != null && intent.getComponent() == null && intent.getPackage() == null
                && intent.getSelector() == null && intent.getData() == null;
    }

    private boolean route(Object[] args) throws ReflectiveOperationException {
        if (args.length != 11 || args[0] != caller || !packageName.equals(args[1])) return false;
        Intent request = (Intent)args[3];
        if (!implicit(request)) return false;
        boolean chooser = Intent.ACTION_CHOOSER.equals(request.getAction());
        if (!chooser && !Intent.ACTION_SEND.equals(request.getAction())) return false;
        Log.i("bndroid-preview", "PREVIEW_CHOOSER_REQUEST");
        Activity source = foreground.get();
        IBinder binder = (IBinder)args[5];
        if (source == null || binder == null || binder != token.invoke(source)) return false;
        String who = (String)args[6];
        int code = (int)args[7];
        try {
            Intent send = chooser ? request.getParcelableExtra(Intent.EXTRA_INTENT, Intent.class) : request;
            if (!implicit(send) || !Intent.ACTION_SEND.equals(send.getAction())
                    || (send.getFlags() & Intent.FLAG_GRANT_WRITE_URI_PERMISSION) != 0)
                return false;
            ClipData clip = send.getClipData();
            if (clip != null && clip.getItemCount() != 1) return false;
            ClipData.Item item = clip == null ? null : clip.getItemAt(0);
            Uri uri = send.getParcelableExtra(Intent.EXTRA_STREAM, Uri.class);
            if (item != null && item.getUri() != null) {
                if (uri != null && !item.getUri().equals(uri)) return false;
                uri = item.getUri();
            }
            String text = null;
            if (uri != null) {
                if (!local(uri)) return false;
            } else {
                if (send.hasExtra(Intent.EXTRA_STREAM) || send.getType() == null
                        || !send.getType().startsWith("text/")) return false;
                CharSequence value = send.getCharSequenceExtra(Intent.EXTRA_TEXT);
                if (value == null && item != null) value = item.getText();
                if (value == null || value.length() < 1 || value.length() > 8000) return false;
                text = value.toString();
                if (text.indexOf(0) >= 0 || text.length() > 8000) return false;
            }
            // Snapshot immutable fields before returning to potentially off-main callers.
            final Uri stream = uri;
            final String body = text;
            final String mime = send.getType();
            final boolean simple = mime != null && (stream != null || "text/plain".equals(mime))
                    && !send.hasExtra(Intent.EXTRA_HTML_TEXT)
                    && (send.getCategories() == null || send.getCategories().isEmpty())
                    && (item == null || (item.getIntent() == null && item.getHtmlText() == null));
            Consumer<Boolean> finish = success -> {
                if (code < 0) return;
                try {
                    sendResult.invoke(thread, binder, who, code,
                            success ? Activity.RESULT_OK : Activity.RESULT_CANCELED, null);
                } catch (ReflectiveOperationException failure) {
                    throw new IllegalStateException("SEND result delivery failed", failure);
                }
            };
            return handler.post(() -> {
                if (source != foreground.get() || source.isFinishing() || sheet.visible()) {
                    finish.accept(false);
                    return;
                }
                Log.i("bndroid-preview", "PREVIEW_SHARE_OPEN chooser=" + (chooser ? 1 : 0)
                        + " kind=" + (stream == null ? "text" : "stream"));
                sheet.show(source, body, stream, simple ? mime : null, finish);
            });
        } catch (RuntimeException invalid) {
            Log.w("bndroid-preview", "PREVIEW_CHOOSER_REJECT " + invalid.getClass().getSimpleName());
            return false;
        }
    }
}
