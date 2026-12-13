package org.bndroid.counter;

import android.app.AlarmManager;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.os.Looper;
import android.os.Process;
import android.os.SystemClock;
import android.util.Log;

/** Exercise identity, replacement, explicit sends and a delayed broadcast. */
final class PendingCheck extends BroadcastReceiver {
    private static final int ONCE = PendingIntent.FLAG_ONE_SHOT;
    private static final int FIND = PendingIntent.FLAG_NO_CREATE;
    private static final int REPLACE = PendingIntent.FLAG_CANCEL_CURRENT;
    private static final int UPDATE = PendingIntent.FLAG_UPDATE_CURRENT;

    private final Context context;
    private final AlarmManager alarms;
    private final String action;
    private PendingIntent current;
    private long deadline;
    private int callbacks;

    private PendingCheck(Context context) {
        this.context = context;
        alarms = context.getSystemService(AlarmManager.class);
        action = context.getPackageName() + ".COUNT_DELAYED";
    }

    private PendingIntent token(int flags, int value) {
        Intent intent = new Intent(action).setPackage(context.getPackageName()).putExtra("value", value);
        return PendingIntent.getBroadcast(context, 314, intent, PendingIntent.FLAG_IMMUTABLE | flags);
    }

    private static void expectCanceled(PendingIntent item) {
        try {
            item.send();
            throw new IllegalStateException("Stale sender was still usable");
        } catch (PendingIntent.CanceledException expected) {
            // This token no longer names a registered sender.
        }
    }

    static void start(Context context) {
        new PendingCheck(context).send();
    }

    private void send() {
        context.registerReceiver(this, new IntentFilter(action), Context.RECEIVER_NOT_EXPORTED);
        if (token(FIND, 0) != null) throw new IllegalStateException("Sender before creation");
        PendingIntent first = token(0, 1);
        if (first == null || !first.isImmutable() || !first.isBroadcast() || first.isActivity()
                || first.getCreatorUid() != Process.myUid()
                || !context.getPackageName().equals(first.getCreatorPackage())
                || !first.equals(token(FIND, 2)))
            throw new IllegalStateException("Wrong sender identity");
        alarms.set(AlarmManager.RTC, System.currentTimeMillis() + 60000, first);
        alarms.cancel(first);
        current = token(REPLACE, 3);
        if (current == null || current.equals(first)) throw new IllegalStateException("Sender replacement");
        expectCanceled(first);
        try {
            current.send(42);
        } catch (PendingIntent.CanceledException e) {
            throw new IllegalStateException("Active sender canceled", e);
        }
    }

    @Override public void onReceive(Context owner, Intent intent) {
        if (owner != context || !action.equals(intent.getAction()) || isOrderedBroadcast()
                || isInitialStickyBroadcast() || Looper.myLooper() != Looper.getMainLooper())
            throw new IllegalStateException("Pending sender callback");
        int value = intent.getIntExtra("value", -1);
        if (++callbacks == 1) {
            if (value != 3 || getResultCode() != 42)
                throw new IllegalStateException("Wrong sender payload");
            alarms.set(AlarmManager.ELAPSED_REALTIME, SystemClock.elapsedRealtime() + 60000, current);
            current.cancel();
            expectCanceled(current);
            if (token(FIND, 0) != null) throw new IllegalStateException("Canceled sender survived");
            current = token(ONCE, 4);
            deadline = SystemClock.elapsedRealtime() + 1200;
            alarms.set(AlarmManager.ELAPSED_REALTIME, deadline + 60000, current);
            alarms.set(AlarmManager.ELAPSED_REALTIME, deadline, current);
            if (!current.equals(token(ONCE | UPDATE, 5)))
                throw new IllegalStateException("Lost identity on update");
            return;
        }
        if (callbacks != 2 || value != 5 || SystemClock.elapsedRealtime() < deadline)
            throw new IllegalStateException("Repeated, stale or early notification");
        expectCanceled(current);
        if (token(ONCE | FIND, 0) != null) throw new IllegalStateException("One-shot sender survived");
        context.unregisterReceiver(this);
        Log.i("bndroid-counter", "COUNTER_PENDING_OK direct=1 delayed=1 updated=1 stale=3");
        ReminderReceiver.start(context);
    }
}
