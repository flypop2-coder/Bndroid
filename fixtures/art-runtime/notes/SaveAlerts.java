package org.bndroid.notes;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.service.notification.StatusBarNotification;
import android.util.Log;
import android.widget.TextView;

/** Session-only Android notifications. Never include draft or saved text. */
final class SaveAlerts extends BroadcastReceiver {
    private static final String TAG = "bndroid-notes", CHANNEL = "saved_notes", KEY = "revision";
    private final Context context;
    private final NotificationManager manager;
    private final String action;
    private final TextView status;
    private PendingIntent token;

    SaveAlerts(Context context, TextView status) {
        this.context = context;
        this.status = status;
        action = context.getPackageName() + ".SAVED";
        manager = context.getSystemService(NotificationManager.class);
        if (!manager.areNotificationsEnabled() || manager.getImportance() != NotificationManager.IMPORTANCE_DEFAULT
                || context.getPackageManager().checkPermission(android.Manifest.permission.POST_NOTIFICATIONS,
                        context.getPackageName()) != android.content.pm.PackageManager.PERMISSION_GRANTED)
            throw new IllegalStateException("No session grant for save notifications");
        NotificationChannel channel = new NotificationChannel(CHANNEL, context.getString(R.string.history),
                NotificationManager.IMPORTANCE_DEFAULT);
        channel.setSound(null, null);
        manager.createNotificationChannel(channel);
        context.registerReceiver(this, new IntentFilter(action), Context.RECEIVER_NOT_EXPORTED);
    }

    // On a stock device notification delivery is asynchronous. Let Android
    // restore the editor task even if the process was evicted in the meantime.
    static void notifyDevice(Context ctx, int revision) {
        NotificationManager manager = ctx.getSystemService(NotificationManager.class);
        manager.createNotificationChannel(new NotificationChannel(CHANNEL, ctx.getString(R.string.history),
                NotificationManager.IMPORTANCE_DEFAULT));
        Intent open = Intent.makeMainActivity(new android.content.ComponentName(ctx, NoteActivity.class));
        open.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP);
        PendingIntent resume = PendingIntent.getActivity(ctx, 35, open,
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        Notification notice = new Notification.Builder(ctx, CHANNEL).setContentTitle(ctx.getString(R.string.app_name))
                .setContentText(ctx.getString(R.string.saved_notice, revision)).setContentIntent(resume)
                .setAutoCancel(true).setSmallIcon(android.R.drawable.ic_menu_save).build();
        notice.extras.putInt("org.bndroid.notes.VERSION",revision);
        manager.notify(KEY, 7, notice);
    }

    void update(int revision) {
        String summary = context.getString(R.string.saved_notice, revision);
        token = PendingIntent.getBroadcast(context, 35, new Intent(action).setPackage(context.getPackageName())
                .putExtra(KEY, revision), PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        if (token == null) throw new IllegalStateException("Missing notification callback");
        Notification n = new Notification.Builder(context, CHANNEL).setContentTitle(context.getString(R.string.app_name))
                .setContentText(summary).setContentIntent(token).setAutoCancel(true)
                .setSmallIcon(android.R.drawable.ic_menu_save).build();
        manager.notify(KEY, 7, n);
        StatusBarNotification[] entries = manager.getActiveNotifications();
        if (entries.length != 1 || !KEY.equals(entries[0].getTag()) || entries[0].getId() != 7
                || !context.getPackageName().equals(entries[0].getPackageName())
                || !token.equals(entries[0].getNotification().contentIntent)
                || !summary.contentEquals(entries[0].getNotification().extras.getCharSequence(Notification.EXTRA_TEXT)))
            throw new IllegalStateException("Missing or duplicate revision alert");
        Log.i(TAG, "NOTE_ALERT_ACTIVE revision=" + revision + " count=1");
    }

    @Override public void onReceive(Context context, Intent request) {
        if (!action.equals(request.getAction()) || !request.hasExtra(KEY)) return;
        int revision = request.getIntExtra(KEY, 0);
        status.setText(context.getString(R.string.saved_notice, revision));
        Log.i(TAG, "NOTE_ALERT_TAPPED revision=" + revision + " left=" + manager.getActiveNotifications().length);
    }

    void close() {
        context.unregisterReceiver(this);
        manager.cancel(KEY, 7);
        if (token != null) token.cancel();
        manager.deleteNotificationChannel(CHANNEL);
    }
}
