package org.bndroid.preview;

import android.content.ComponentName;
import android.content.Context;
import android.service.notification.NotificationListenerService;
import android.service.notification.StatusBarNotification;

/** Android binds this component only after a user grants notification access.
 * No persistent store. No callbacks retain a notification or Activity. */
public final class NoticeListener extends NotificationListenerService {
    private static NoticeListener connected;
    private static Runnable refresh;

    static ComponentName component(Context owner) { return new ComponentName(owner,NoticeListener.class); }
    static void observe(Runnable redraw) { refresh=redraw; }
    static void detach(Runnable redraw) { if (refresh==redraw) refresh=null; }

    private static void changed() { if (refresh!=null) refresh.run(); }
    @Override public void onListenerConnected() { connected=this; changed(); }
    @Override public void onListenerDisconnected() {
        if (connected==this) { connected=null; changed(); }
    }
    @Override public void onDestroy() {
        onListenerDisconnected();
        super.onDestroy();
    }
    @Override public void onNotificationPosted(StatusBarNotification notification) { changed(); }
    @Override public void onNotificationRemoved(StatusBarNotification notification) { changed(); }

    static StatusBarNotification[] active() {
        if (connected!=null && refresh!=null) {
            try {
                StatusBarNotification[] rows=connected.getActiveNotifications();
                if (rows!=null) return rows;
            } catch (RuntimeException ignored) { /* disconnected between Binder callbacks */ }
        }
        return new StatusBarNotification[0];
    }

    // Revalidate the stable key and post time so that a replaced alert
    // cannot receive a tap intended for the previous one.
    static StatusBarNotification current(PhoneNotice row) {
        if (connected==null || refresh==null) return null;
        try {
            StatusBarNotification[] items=connected.getActiveNotifications(new String[]{row.key});
            if (items!=null && items.length==1) {
                StatusBarNotification now=items[0];
                if (row.key.equals(now.getKey()) && row.when==now.getPostTime()
                        && now.getUser().equals(android.os.Process.myUserHandle())) return now;
            }
        } catch (RuntimeException ignored) {}
        return null;
    }

    static void dismiss(PhoneNotice row) {
        StatusBarNotification current=current(row);
        if (current!=null && current.isClearable()) {
            try { connected.cancelNotification(row.key); } catch (RuntimeException ignored) {}
        }
    }
}
