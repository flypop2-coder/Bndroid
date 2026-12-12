package org.bndroid.counter;

import android.app.ActivityManager;
import android.app.NotificationManager;
import android.content.Context;
import android.content.pm.PackageManager;
import android.os.PowerManager;
import android.os.Process;
import android.util.Log;

import java.util.List;

/** Check the app-facing policy, not just whether each Binder handle exists. */
final class PowerCheck {
    static void verify(Context context) {
        ActivityManager manager = context.getSystemService(ActivityManager.class);
        ActivityManager.RunningAppProcessInfo self = new ActivityManager.RunningAppProcessInfo();
        ActivityManager.getMyMemoryState(self);
        List<ActivityManager.RunningAppProcessInfo> processes = manager.getRunningAppProcesses();
        if (self.pid != Process.myPid() || self.uid != Process.myUid()
                || processes.size() != 1 || processes.get(0).pid != self.pid
                || !context.getPackageName().equals(processes.get(0).processName)
                || processes.get(0).uid != self.uid || processes.get(0).pkgList.length != 1
                || !context.getPackageName().equals(processes.get(0).pkgList[0])
                || !manager.getHistoricalProcessExitReasons(null, 0, 1).isEmpty())
            throw new IllegalStateException("Unexpected running process list");

        NotificationManager notifications = context.getSystemService(NotificationManager.class);
        notifications.cancel("unused", 1);
        notifications.cancelAll();
        if (notifications.getActiveNotifications().length != 0)
            throw new IllegalStateException("Unexpected notification visibility");

        PowerManager power = context.getSystemService(PowerManager.class);
        if (context.checkSelfPermission(android.Manifest.permission.WAKE_LOCK)
                != PackageManager.PERMISSION_GRANTED || power.isPowerSaveMode()
                || power.isDeviceIdleMode() || !power.isWakeLockLevelSupported(PowerManager.PARTIAL_WAKE_LOCK)
                || power.getCurrentThermalStatus() != PowerManager.THERMAL_STATUS_NONE
                || !Float.isNaN(power.getThermalHeadroom(0)))
            throw new IllegalStateException("Unexpected power state");
        PowerManager.WakeLock token = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "bndroid:counter");
        token.acquire(10000);
        try {
            if (!token.isHeld()) throw new IllegalStateException("Missing partial wake lock");
        } finally {
            token.release();
        }
        if (token.isHeld()) throw new IllegalStateException("Leaked partial wake lock");
        power.addThermalStatusListener(new PowerManager.OnThermalStatusChangedListener() {
            @Override public void onThermalStatusChanged(int status) {
                if (status != PowerManager.THERMAL_STATUS_NONE
                        || android.os.Looper.myLooper() != context.getMainLooper())
                    throw new IllegalStateException("Unexpected thermal callback");
                power.removeThermalStatusListener(this);
                Log.i("bndroid-counter", "COUNTER_POWER_OK partial=1 processes=1 notifications=0 thermal=0");
            }
        });
    }
}
