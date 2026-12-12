package org.bndroid.counter;

import android.app.AlarmManager;
import android.content.Context;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.util.Log;

/** One cancelled wall-clock alarm and a rescheduled foreground listener. */
final class AlarmCheck {
    static void start(Context context) {
        AlarmManager alarms = context.getSystemService(AlarmManager.class);
        if (alarms.canScheduleExactAlarms() || alarms.getNextAlarmClock() != null)
            throw new IllegalStateException("Unexpected alarm grant or alarm clock");
        Handler handler = new Handler(Looper.getMainLooper());
        AlarmManager.OnAlarmListener stopped = () -> {
            throw new IllegalStateException("Cancelled alarm fired");
        };
        alarms.set(AlarmManager.RTC, System.currentTimeMillis() + 60000, "cancel", stopped, handler);
        alarms.cancel(stopped);
        long deadline = SystemClock.elapsedRealtime() + 400;
        AlarmManager.OnAlarmListener once = () -> {
            if (Looper.myLooper() != Looper.getMainLooper() || SystemClock.elapsedRealtime() < deadline)
                throw new IllegalStateException("Alarm delivery time or thread");
            Log.i("bndroid-counter", "COUNTER_ALARM_OK thread=main elapsed=1");
        };
        alarms.set(AlarmManager.ELAPSED_REALTIME, deadline + 60000, "replace", once, handler);
        alarms.setExact(AlarmManager.ELAPSED_REALTIME, deadline, "once", once, handler);
    }
}
