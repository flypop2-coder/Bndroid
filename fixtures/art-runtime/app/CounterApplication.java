package org.bndroid.counter;

import android.app.Application;
import android.content.SharedPreferences;
import android.content.ComponentName;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.content.pm.ProviderInfo;
import android.database.Cursor;
import android.os.Looper;
import android.os.Process;
import android.util.Log;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.util.Arrays;

/** A plain APK, built and signed separately from the system package parser. */
public final class CounterApplication extends Application {
    private void verifyProvider() {
        ProviderInfo info = getPackageManager().resolveContentProvider(StartupProvider.AUTHORITY, 0);
        if (info == null || !StartupProvider.class.getName().equals(info.name)
                || !getPackageName().equals(info.packageName)
                || getPackageManager().resolveContentProvider(StartupProvider.AUTHORITY + ".invalid", 0) != null)
            throw new IllegalStateException("Provider lookup failed");
        try (Cursor rows = getContentResolver().query(StartupProvider.URI, null, null, null, null)) {
            if (rows == null || !rows.moveToFirst() || !getString(R.string.label).equals(rows.getString(0))
                    || Process.myPid() != rows.getInt(1) || rows.moveToNext())
                throw new IllegalStateException("Unexpected local provider query");
        }
    }

    private void verifyFiles() throws IOException {
        File directory = getFilesDir();
        File stored = new File(directory, "start");
        File pending = new File(directory, "pending");
        if (!directory.isDirectory() || !directory.canWrite() || stored.exists())
            throw new IOException("Expected a fresh private directory");
        try (FileOutputStream stream = openFileOutput("start", MODE_PRIVATE)) {
            stream.write(12);
        }
        try (FileInputStream previous = openFileInput("start")) {
            try (FileOutputStream stream = openFileOutput("pending", MODE_PRIVATE)) {
                stream.write(new byte[] {23, 42});
                stream.getFD().sync();
            }
            if (!pending.renameTo(stored) || previous.read() != 12 || previous.read() != -1)
                throw new IOException("Atomic replacement lost the previous file");
        }
        try (FileOutputStream append = openFileOutput("start", MODE_APPEND)) {
            append.write(73);
        }
        try (FileInputStream stream = openFileInput("start")) {
            if (stored.length() != 3 || stream.read() != 23 || stream.read() != 42
                    || stream.read() != 73 || stream.read() != -1 || !Arrays.asList(fileList()).contains("start"))
                throw new IOException("Private file readback failed");
        }
        if (!deleteFile("start") || stored.exists()) throw new IOException("Stale private file");
    }

    private void verifyPreferences() throws IOException {
        SharedPreferences prefs = getSharedPreferences("session", MODE_PRIVATE);
        if (!prefs.getAll().isEmpty()
                || !prefs.edit().putString("title", getString(R.string.label)).putInt("value", 1).commit()
                || !prefs.edit().putInt("value", 2).commit())
            throw new IOException("SharedPreferences write failed");

        // Opening under a fresh name forces a real XML parse instead of a
        // lookup in the process-wide SharedPreferencesImpl instance cache.
        File folder = new File(getDataDir(), "shared_prefs");
        File original = new File(folder, "session.xml");
        File copy = new File(folder, "reopened.xml");
        if (!original.renameTo(copy)) throw new IOException("Missing preference file");
        SharedPreferences again = getSharedPreferences("reopened", MODE_PRIVATE);
        if (again.getInt("value", -1) != 2 || !getString(R.string.label).equals(again.getString("title", null))
                || !deleteSharedPreferences("reopened") || copy.exists())
            throw new IOException("SharedPreferences reload failed");
    }

    @Override public void onCreate() {
        super.onCreate();
        try {
            String name = getPackageName();
            PackageInfo pkg = getPackageManager().getPackageInfo(name, PackageManager.GET_ACTIVITIES);
            ApplicationInfo info = pkg.applicationInfo;
            if (!getString(R.string.app_name).equals("Bndroid Counter")
                    || !getString(R.string.label).equals("计数器")
                    || !name.equals("org.bndroid.counter") || pkg.getLongVersionCode() != 3
                    || info.uid != Process.myUid() || !getPackageCodePath().equals(info.sourceDir)
                    || getClassLoader() != getClass().getClassLoader()
                    || pkg.activities == null || pkg.activities.length != 2
                    || !getPackageManager().getActivityInfo(new ComponentName(this, MainActivity.class), 0).exported
                    || Looper.getMainLooper() != Looper.myLooper()) {
                throw new IllegalStateException("Unexpected application context");
            }
            verifyProvider();
            verifyFiles();
            verifyPreferences();
            CounterMath.initialize(info.nativeLibraryDir);
            Log.i("bndroid-counter", "COUNTER_APPLICATION_OK package=" + name
                    + " pid=" + Process.myPid() + " uid=" + Process.myUid()
                    + " resources=1 package_info=1 class_loader=1 main_looper=1 private_files=1 preferences=1 provider_query=1");
        } catch (PackageManager.NameNotFoundException | IOException error) {
            throw new IllegalStateException(error);
        }
    }
}
