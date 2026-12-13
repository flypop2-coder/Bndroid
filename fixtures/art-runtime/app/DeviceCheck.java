package org.bndroid.counter;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.os.BatteryManager;
import android.os.Environment;
import android.os.Looper;
import android.os.StatFs;
import android.os.storage.StorageManager;
import android.os.storage.StorageVolume;
import android.util.Log;

import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;

/** Exercise Android's own storage and power APIs on the temporary device. */
final class DeviceCheck {
    static void verify(Context context) {
        try {
            storage(context);
        } catch (IOException e) {
            throw new IllegalStateException("External storage failed", e);
        }
        BatteryManager power = context.getSystemService(BatteryManager.class);
        if (power == null || power.isCharging() || power.computeChargeTimeRemaining() != -1
                || power.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY) != Integer.MIN_VALUE
                || power.getLongProperty(BatteryManager.BATTERY_PROPERTY_ENERGY_COUNTER) != Long.MIN_VALUE)
            throw new IllegalStateException("Unexpected battery readings");
        IntentFilter filter = new IntentFilter(Intent.ACTION_BATTERY_CHANGED);
        checkBattery(context.registerReceiver(null, filter));
        Intent sticky = context.registerReceiver(new BroadcastReceiver() {
            @Override public void onReceive(Context owner, Intent state) {
                checkBattery(state);
                if (!isInitialStickyBroadcast() || Looper.myLooper() != Looper.getMainLooper())
                    throw new IllegalStateException("Expected sticky battery state on main thread");
                context.unregisterReceiver(this);
                Log.i("bndroid-counter", "COUNTER_BATTERY_OK present=0 ac=1 sticky=1");
            }
        }, filter, Context.RECEIVER_NOT_EXPORTED);
        checkBattery(sticky);
    }

    private static void checkBattery(Intent state) {
        if (state == null || !Intent.ACTION_BATTERY_CHANGED.equals(state.getAction())
                || state.getBooleanExtra(BatteryManager.EXTRA_PRESENT, true)
                || state.getIntExtra(BatteryManager.EXTRA_STATUS, -1) != BatteryManager.BATTERY_STATUS_UNKNOWN
                || state.getIntExtra(BatteryManager.EXTRA_PLUGGED, -1) != BatteryManager.BATTERY_PLUGGED_AC
                || state.getIntExtra(BatteryManager.EXTRA_LEVEL, 100) != -1)
            throw new IllegalStateException("Unexpected power source");
    }

    private static void storage(Context context) throws IOException {
        StorageManager manager = context.getSystemService(StorageManager.class);
        StorageVolume volume = manager.getPrimaryStorageVolume();
        File root = volume.getDirectory();
        if (!volume.isPrimary() || !volume.isEmulated() || volume.isRemovable() || root == null
                || !root.isDirectory() || !root.equals(Environment.getExternalStorageDirectory())
                || !Environment.MEDIA_MOUNTED.equals(Environment.getExternalStorageState())
                || manager.getStorageVolumes().size() != 1 || !StorageManager.UUID_DEFAULT.equals(volume.getStorageUuid()))
            throw new IllegalStateException("Unexpected primary volume");

        File files = context.getExternalFilesDir(null);
        File cache = context.getExternalCacheDir();
        File obb = context.getObbDir();
        File[] media = context.getExternalMediaDirs();
        if (files == null || cache == null || obb == null || media.length != 1 || media[0] == null
                || !files.canWrite() || !cache.canWrite() || !obb.canWrite() || !media[0].canWrite()
                || !volume.equals(manager.getStorageVolume(files))
                || !StorageManager.UUID_DEFAULT.equals(manager.getUuidForPath(files)))
            throw new IllegalStateException("Missing package-scoped directories");

        File dir = context.getExternalFilesDir(Environment.DIRECTORY_DOCUMENTS);
        if (dir == null || !dir.isDirectory()) throw new IllegalStateException("Missing documents directory");
        File scratch = new File(cache, "count.tmp");
        File saved = new File(dir, "count.dat");
        StatFs space = new StatFs(files.getPath());
        long before = space.getAvailableBytes();
        try (DataOutputStream out = new DataOutputStream(new FileOutputStream(scratch))) {
            out.writeInt(0x12345678);
        }
        if (!scratch.renameTo(saved) || scratch.exists() || saved.length() != 4)
            throw new IllegalStateException("External rename failed");
        String relative = "/Android/data/" + context.getPackageName() + "/files/Documents/count.dat";
        for (String base : new String[] {root.getPath(), "/sdcard", "/storage/self/primary"}) {
            try (DataInputStream in = new DataInputStream(new FileInputStream(base + relative))) {
                if (in.readInt() != 0x12345678 || in.read() != -1)
                    throw new IllegalStateException("Mismatched storage alias");
            }
        }
        space.restat(files.getPath());
        if (space.getAvailableBytes() != before - space.getBlockSizeLong() || !saved.delete())
            throw new IllegalStateException("External space accounting");
        space.restat(files.getPath());
        if (space.getAvailableBytes() != before
                || new File(root, "Android/data/org.example.other").mkdir()
                || new File(root, "Download").mkdir()
                || new File(files, "../outside").mkdir())
            throw new IllegalStateException("External storage isolation");
        Log.i("bndroid-counter", "COUNTER_STORAGE_OK dirs=4 aliases=3 quota=1 isolated=1");
    }
}
