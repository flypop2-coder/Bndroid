package org.bndroid.counter;

import android.app.Application;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.os.Looper;
import android.os.Process;
import android.util.Log;

/** A plain APK, built and signed separately from the system package parser. */
public final class CounterApplication extends Application {
    @Override public void onCreate() {
        super.onCreate();
        try {
            String name = getPackageName();
            PackageInfo pkg = getPackageManager().getPackageInfo(name, PackageManager.GET_ACTIVITIES);
            ApplicationInfo info = pkg.applicationInfo;
            if (!getString(R.string.app_name).equals("Bndroid Counter")
                    || !getString(R.string.label).equals("计数器")
                    || !name.equals("org.bndroid.counter") || pkg.getLongVersionCode() != 1
                    || info.uid != Process.myUid() || !getPackageCodePath().equals(info.sourceDir)
                    || getClassLoader() != getClass().getClassLoader()
                    || pkg.activities.length != 1 || !MainActivity.class.getName().equals(pkg.activities[0].name)
                    || Looper.getMainLooper() != Looper.myLooper()) {
                throw new IllegalStateException("Unexpected application context");
            }
            CounterMath.initialize(info.nativeLibraryDir);
            Log.i("bndroid-counter", "COUNTER_APPLICATION_OK package=" + name
                    + " pid=" + Process.myPid() + " uid=" + Process.myUid()
                    + " resources=1 package_info=1 class_loader=1 main_looper=1");
        } catch (PackageManager.NameNotFoundException missing) {
            throw new IllegalStateException(missing);
        }
    }
}
