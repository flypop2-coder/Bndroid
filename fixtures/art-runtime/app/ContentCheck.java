package org.bndroid.counter;

import android.content.ContentResolver;
import android.content.Context;
import android.database.ContentObserver;
import android.net.Uri;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;

import java.util.Arrays;
import java.util.Collection;

/** Exercise real, asynchronous ContentResolver callbacks in the installed app. */
final class ContentCheck extends ContentObserver {
    private final ContentResolver resolver;
    private final Uri first = Uri.withAppendedPath(StartupProvider.URI, "1");
    private final Uri second = Uri.withAppendedPath(StartupProvider.URI, "2");
    private boolean prepared;

    private ContentCheck(Context context) {
        super(new Handler(Looper.getMainLooper()));
        resolver = context.getApplicationContext().getContentResolver();
    }

    static void start(Context context) {
        ContentCheck observer = new ContentCheck(context);
        observer.run();
    }

    private void run() {
        resolver.registerContentObserver(StartupProvider.URI, true, this);
        int flags = ContentResolver.NOTIFY_UPDATE;
        resolver.notifyChange(StartupProvider.URI, this, flags);
        resolver.notifyChange(Uri.parse("content://" + StartupProvider.AUTHORITY + "/labels"), null, flags);
        resolver.notifyChange(StartupProvider.URI, null, ContentResolver.NOTIFY_SKIP_NOTIFY_FOR_DESCENDANTS);
        try {
            resolver.notifyChange(Arrays.asList(first, Uri.parse("content://settings/system/time_12_24")),
                    null, flags);
            throw new IllegalStateException("Unexpected write to settings");
        } catch (SecurityException expected) {
            // A rejected batch must have no partial delivery.
        }
        resolver.notifyChange(Arrays.asList(first, second), null, flags);
        prepared = true;
    }

    @Override public void onChange(boolean self, Collection<Uri> uris, int flags) {
        if (!prepared || self || flags != ContentResolver.NOTIFY_UPDATE
                || Looper.myLooper() != Looper.getMainLooper()
                || !Arrays.asList(first, second).equals(new java.util.ArrayList<>(uris)))
            throw new IllegalStateException("Unexpected content notification");
        prepared = false;
        resolver.unregisterContentObserver(this);
        resolver.notifyChange(first, null, ContentResolver.NOTIFY_UPDATE);
        Log.i("bndroid-counter", "COUNTER_OBSERVER_OK uris=2 siblings=0 self=0 isolated=1");
    }
}
