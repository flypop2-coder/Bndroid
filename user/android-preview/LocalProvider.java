package org.bndroid.preview;

import android.content.ContentProvider;
import android.content.Context;
import android.content.pm.ProviderInfo;
import java.lang.reflect.Method;

/** Publish a private transport to the target ActivityThread's real ContentResolver. */
final class LocalProvider {
    private LocalProvider() {}

    static void publish(ContentProvider local, Context context, ProviderInfo info) {
        try {
            Object transport = ContentProvider.class.getMethod("getIContentProvider").invoke(local);
            Class<?> holder = Class.forName("android.app.ContentProviderHolder");
            Object record = holder.getConstructor(ProviderInfo.class).newInstance(info);
            holder.getField("provider").set(record, transport);
            holder.getField("noReleaseNeeded").setBoolean(record, true);
            Class<?> type = Class.forName("android.app.ActivityThread");
            Object thread = type.getMethod("currentActivityThread").invoke(null);
            Method install = type.getDeclaredMethod("installProvider", Context.class, holder,
                    ProviderInfo.class, boolean.class, boolean.class, boolean.class);
            install.setAccessible(true);
            if (install.invoke(thread, context, record, info, false, true, true) != record)
                throw new IllegalStateException("Temporary provider registration failed");
        } catch (ReflectiveOperationException failure) {
            throw new IllegalStateException("Could not install private content provider", failure);
        }
    }
}
