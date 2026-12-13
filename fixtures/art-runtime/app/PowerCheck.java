package org.bndroid.counter;

import android.app.ActivityManager;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.job.JobInfo;
import android.app.job.JobParameters;
import android.app.job.JobScheduler;
import android.app.job.JobService;
import android.app.job.JobWorkItem;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.pm.ShortcutManager;
import android.os.PowerManager;
import android.os.Process;
import android.util.Log;

import java.util.List;

/** Check foreground policy using the public Android services. */
public final class PowerCheck {
    public static final class SampleJob extends JobService {
        @Override public boolean onStartJob(JobParameters params) {
            throw new IllegalStateException("Declined job was started");
        }

        @Override public boolean onStopJob(JobParameters params) {
            return false;
        }
    }

    private static void verifyBackgroundPolicy(Context context) {
        JobScheduler scheduler = context.getSystemService(JobScheduler.class);
        JobScheduler scoped = scheduler.forNamespace("counter");
        JobInfo job = new JobInfo.Builder(73, new ComponentName(context, SampleJob.class))
                .setMinimumLatency(1000).build();
        if (scheduler.schedule(job) != JobScheduler.RESULT_FAILURE
                || scoped.enqueue(job, new JobWorkItem(new Intent("org.bndroid.counter.RECOUNT")))
                        != JobScheduler.RESULT_FAILURE
                || scheduler.canRunUserInitiatedJobs() || scoped.getPendingJob(73) != null
                || !scoped.getAllPendingJobs().isEmpty() || !scheduler.getPendingJobsInAllNamespaces().isEmpty()
                || scoped.getPendingJobReason(73) != JobScheduler.PENDING_JOB_REASON_INVALID_JOB_ID
                || !java.util.Arrays.equals(scoped.getPendingJobReasons(73),
                        new int[] { JobScheduler.PENDING_JOB_REASON_INVALID_JOB_ID }))
            throw new IllegalStateException("Unexpected background work");
        scoped.cancel(73);
        scoped.cancelAll();

        ShortcutManager shortcuts = context.getSystemService(ShortcutManager.class);
        if (shortcuts.isRequestPinShortcutSupported() || !shortcuts.getDynamicShortcuts().isEmpty()
                || !shortcuts.getPinnedShortcuts().isEmpty() || shortcuts.getMaxShortcutCountPerActivity() != 0
                || shortcuts.setDynamicShortcuts(java.util.Collections.emptyList()))
            throw new IllegalStateException("Unexpected launcher shortcuts");
        shortcuts.removeAllDynamicShortcuts();
        Log.i("bndroid-counter", "COUNTER_BACKGROUND_OK jobs=0 shortcuts=0");
    }

    private static void verifyChannels(Context context, NotificationManager notifications) {
        NotificationChannel first = new NotificationChannel("counter", "计数记录", NotificationManager.IMPORTANCE_LOW);
        first.setDescription("仅用于本次会话");
        first.setBypassDnd(true);
        first.setShowBadge(false);
        NotificationChannel second = new NotificationChannel("changes", "修改", NotificationManager.IMPORTANCE_HIGH);
        second.setSound(null, null);
        notifications.createNotificationChannels(java.util.Arrays.asList(first, second));
        NotificationChannel read = notifications.getNotificationChannel("counter");
        if (read == null || !"计数记录".contentEquals(read.getName()) || !"仅用于本次会话".equals(read.getDescription())
                || read.canBypassDnd() || read.canShowBadge() || read.getImportance() != NotificationManager.IMPORTANCE_LOW
                || notifications.getNotificationChannels().size() != 2
                || notifications.getNotificationChannel("changes").getSound() != null
                || !notifications.getNotificationChannelGroups().isEmpty() || notifications.areNotificationsEnabled())
            throw new IllegalStateException("Notification channel round trip failed");
        notifications.notify(91, new Notification.Builder(context, "counter")
                .setSmallIcon(android.R.drawable.ic_dialog_info).setContentTitle("计数记录").build());
        if (notifications.getActiveNotifications().length != 0)
            throw new IllegalStateException("Notification posted without permission");
        notifications.deleteNotificationChannel("counter");
        notifications.deleteNotificationChannel("changes");
        if (notifications.getNotificationChannel("counter") != null || !notifications.getNotificationChannels().isEmpty())
            throw new IllegalStateException("Removed channel still visible");
        Log.i("bndroid-counter", "COUNTER_CHANNELS_OK created=2 posted=0 removed=2");
    }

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

        verifyChannels(context, notifications);
        verifyBackgroundPolicy(context);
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
