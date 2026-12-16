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

/** Inline handlers for implicit SEND and document requests from the foreground Activity. */
final class ShareIntents {
    private final String packageName, document;
    private final Supplier<Activity> foreground;
    private final Handler handler;
    private final ShareSheet sheet;
    private final DocumentPicker picker;
    private final WebPanel web;
    private final Object thread, caller;
    private final Method token, sendResult;
    private final Set<String> authorities;

    static void install(Context context, Bundle options, Supplier<Activity> foreground,
                        Handler handler, ShareSheet sheet, DocumentPicker picker, WebPanel web) {
        try {
            new ShareIntents(context, options, foreground, handler, sheet, picker, web);
        } catch (ReflectiveOperationException error) {
            throw new IllegalStateException("Cannot install local SEND receiver", error);
        }
    }

    private ShareIntents(Context context, Bundle options, Supplier<Activity> foreground,
                         Handler handler, ShareSheet sheet, DocumentPicker picker, WebPanel web) throws ReflectiveOperationException {
        this.foreground = foreground;
        this.handler = handler;
        this.sheet = sheet;
        this.picker = picker;
        this.web = web;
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
        if (picker.files != null) wrap("UriGrantsManager");
        if (document != null || !authorities.isEmpty() || options.containsKey("picker")) wrap("ActivityManager");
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
                        if (picker.files != null && name.equals("UriGrantsManager")) {
                            String call = method.getName();
                            boolean take = call.equals("takePersistableUriPermission");
                            if ((take || call.equals("releasePersistableUriPermission")) && args.length == 4
                                    && picker.local((Uri)args[0]) && args[2] == null && Integer.valueOf(0).equals(args[3])) {
                                picker.files.persist((Uri)args[0], (int)args[1], take);
                                return null;
                            }
                            if (call.equals("getUriPermissions") && args.length == 3 && packageName.equals(args[0])
                                    && Boolean.TRUE.equals(args[1]))
                                return picker.files.permissions((boolean)args[2]);
                        }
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
                && (uri.toString().equals(document) || authorities.contains(uri.getAuthority()) || picker.local(uri));
    }

    private static boolean implicit(Intent intent) {
        return intent != null && intent.getComponent() == null && intent.getPackage() == null
                && intent.getSelector() == null && intent.getData() == null;
    }

    private boolean route(Object[] args) throws ReflectiveOperationException {
        if (args.length != 11 || args[0] != caller || !packageName.equals(args[1])) return false;
        Intent request = (Intent)args[3];
        if (request == null) return false;
        boolean chooser = Intent.ACTION_CHOOSER.equals(request.getAction());
        if (chooser && !implicit(request)) return false;
        Activity source = foreground.get();
        IBinder binder = (IBinder)args[5];
        if (source == null || binder == null || binder != token.invoke(source)) return false;
        String who = (String)args[6];
        int code = (int)args[7];
        try {
            if (!chooser && web != null && code < 0 && !sheet.visible() && !picker.visible()
                    && web.open(source, binder, request)) return true;
            Intent send = chooser ? request.getParcelableExtra(Intent.EXTRA_INTENT, Intent.class) : request;
            PickerRequest selection = code < 0 ? null : picker.resolve(send);
            if (selection != null) {
                Consumer<Intent> result = data -> {
                    try {
                        sendResult.invoke(thread, binder, who, code,
                                data == null ? Activity.RESULT_CANCELED : Activity.RESULT_OK, data);
                    } catch (ReflectiveOperationException failure) {
                        throw new IllegalStateException("File result delivery failed", failure);
                    }
                };
                return handler.post(() -> {
                    if (source.isFinishing() || source.isDestroyed()) return;
                    if (foreground.get() != source || picker.visible() || sheet.visible()) result.accept(null);
                    else picker.show(source, selection, result);
                });
            }
            if (!implicit(send) || !Intent.ACTION_SEND.equals(send.getAction())
                    || (send.getFlags() & Intent.FLAG_GRANT_WRITE_URI_PERMISSION) != 0)
                return false;
            Log.i("bndroid-preview", "PREVIEW_CHOOSER_REQUEST");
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
                if (source != foreground.get() || source.isFinishing() || sheet.visible() || picker.visible()) {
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
