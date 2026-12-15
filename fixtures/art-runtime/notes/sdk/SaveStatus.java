package org.bndroid.notes;

import android.app.NotificationManager;
import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.net.Uri;
import android.os.Binder;
import android.os.Bundle;
import android.service.notification.StatusBarNotification;

/** SDK Home can see only the current "version saved" alert and clear it.
 * There is no draft, history, file or arbitrary notification query. */
public final class SaveStatus extends ContentProvider {
    @Override public boolean onCreate() { return true; }

    @Override public Bundle call(String method, String arg, Bundle input) {
        if (!"org.bndroid.home".equals(getCallingPackage()) ||
                getContext().getPackageManager().checkSignatures("org.bndroid.home","org.bndroid.notes")
                        != android.content.pm.PackageManager.SIGNATURE_MATCH)
            throw new SecurityException("Only the paired Home APK can read save status");
        if (!"latest".equals(method) && !"dismiss".equals(method))
            throw new IllegalArgumentException("Unknown save-status request");
        long caller = Binder.clearCallingIdentity();
        try {
            NotificationManager manager = getContext().getSystemService(NotificationManager.class);
            Bundle result = new Bundle();
            for (StatusBarNotification item : manager.getActiveNotifications()) {
                if (!"revision".equals(item.getTag()) || item.getId()!=7 ||
                        !"saved_notes".equals(item.getNotification().getChannelId())) continue;
                int number = item.getNotification().extras.getInt("org.bndroid.notes.VERSION",0);
                if (number<=0) continue;
                String id = item.getPostTime() + "/" + number;
                if ("dismiss".equals(method)) {
                    if (id.equals(arg) && item.isClearable()) manager.cancel(item.getTag(),item.getId());
                } else {
                    result.putInt("version",number);
                    result.putLong("when",item.getPostTime());
                }
                break;
            }
            return result;
        } finally {
            Binder.restoreCallingIdentity(caller);
        }
    }

    @Override public String getType(Uri uri) { return null; }
    @Override public Cursor query(Uri uri, String[] cols, String where, String[] args, String order) {
        throw new UnsupportedOperationException();
    }
    @Override public Uri insert(Uri uri, ContentValues values) { throw new UnsupportedOperationException(); }
    @Override public int update(Uri uri,ContentValues values,String where,String[] args) {
        throw new UnsupportedOperationException();
    }
    @Override public int delete(Uri uri,String where,String[] args) { throw new UnsupportedOperationException(); }
}
