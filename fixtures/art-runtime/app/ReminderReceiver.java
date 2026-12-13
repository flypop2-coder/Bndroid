package org.bndroid.counter;

import android.app.AlarmManager;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;
import android.os.Looper;
import android.os.SystemClock;
import android.util.Log;

/** A private manifest receiver. No object or Context is retained by the test. */
public final class ReminderReceiver extends BroadcastReceiver {
    private static int callbacks;
    private static long deadline;

    static void start(Context context) {
        ComponentName component = new ComponentName(context, ReminderReceiver.class);
        try {
            ActivityInfo info = context.getPackageManager().getReceiverInfo(component, 0);
            if (info.exported || !component.getClassName().equals(info.name) || info.permission != null)
                throw new IllegalStateException("Unexpected manifest receiver");
        } catch (PackageManager.NameNotFoundException e) {
            throw new IllegalStateException("Missing manifest receiver", e);
        }
        context.sendBroadcast(new Intent(context, ReminderReceiver.class));
        if (callbacks != 0) throw new IllegalStateException("Synchronous manifest callback");
    }

    private static PendingIntent reminder(Context context, String id, int value, int flags) {
        Intent intent = new Intent(context, ReminderReceiver.class)
                .setAction(context.getPackageName() + ".REMIND")
                .setIdentifier(id).putExtra("count", value);
        return PendingIntent.getBroadcast(context, 12, intent,
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_ONE_SHOT | flags);
    }

    @Override public void onReceive(Context context, Intent intent) {
        if (!new ComponentName(context, ReminderReceiver.class).equals(intent.getComponent())
                || Looper.myLooper() != Looper.getMainLooper() || isOrderedBroadcast()
                || isInitialStickyBroadcast())
            throw new IllegalStateException("Wrong manifest receiver dispatch");
        if (++callbacks == 1) {
            if (intent.getAction() != null || intent.getExtras() != null)
                throw new IllegalStateException("Unexpected action or data");
            PendingIntent first = reminder(context, "today", 1, 0);
            PendingIntent next = reminder(context, "tomorrow", 2, 0);
            if (first == null || next == null || first.equals(next))
                throw new IllegalStateException("Identifier collision");
            AlarmManager alarms = context.getSystemService(AlarmManager.class);
            alarms.set(AlarmManager.RTC, System.currentTimeMillis() + 60000, first);
            first.cancel();
            if (reminder(context, "today", 0, PendingIntent.FLAG_NO_CREATE) != null
                    || !next.equals(reminder(context, "tomorrow", 3, PendingIntent.FLAG_UPDATE_CURRENT)))
                throw new IllegalStateException("Lost sender identity on cancel or update");
            deadline = SystemClock.elapsedRealtime() + 800;
            alarms.set(AlarmManager.ELAPSED_REALTIME, deadline, next);
            return;
        }
        if (callbacks != 2 || !(context.getPackageName() + ".REMIND").equals(intent.getAction())
                || !"tomorrow".equals(intent.getIdentifier()) || intent.getIntExtra("count", 0) != 3
                || SystemClock.elapsedRealtime() < deadline
                || reminder(context, "tomorrow", 0, PendingIntent.FLAG_NO_CREATE) != null)
            throw new IllegalStateException("Unexpected reminder payload, timing or lifetime");
        Log.i("bndroid-counter", "COUNTER_REMINDER_OK direct=1 alarm=1 identifiers=2 canceled=1");
    }
}
