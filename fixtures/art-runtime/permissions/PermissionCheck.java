package org.bndroid.permissions;

import android.app.Application;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.util.Log;

import java.util.Arrays;
import java.util.List;

/** The two signed test APKs differ only in their target SDK. */
public final class PermissionCheck extends Application {
    private static final String[] SENSORS = {
        "android.permission.BODY_SENSORS",
        "android.permission.BODY_SENSORS_BACKGROUND",
        "android.permission.health.READ_HEART_RATE",
        "android.permission.health.READ_HEALTH_DATA_IN_BACKGROUND"
    };

    @Override public void onCreate() {
        super.onCreate();
        PackageManager pm = getPackageManager();
        String name = getPackageName();
        PackageInfo pkg;
        try {
            pkg = pm.getPackageInfo(name, PackageManager.GET_PERMISSIONS);
        } catch (PackageManager.NameNotFoundException error) {
            throw new IllegalStateException(error);
        }
        int target = getApplicationInfo().targetSdkVersion;
        int implicit = target == 32 ? 3 : 0;
        List<String> declared = Arrays.asList(pkg.requestedPermissions);
        int internet = declared.indexOf("android.permission.INTERNET");
        if ((target != 32 && target != 36) || internet < 0
                || (pkg.requestedPermissionsFlags[internet] & PackageInfo.REQUESTED_PERMISSION_IMPLICIT) != 0
                || declared.contains("android.permission.ACCESS_LOCAL_NETWORK"))
            throw new IllegalStateException("Unexpected network split " + declared);
        for (int i = 0; i < SENSORS.length; ++i) {
            String permission = SENSORS[i];
            int at = declared.indexOf(permission);
            if ((at >= 0) != (i <= implicit) || at != declared.lastIndexOf(permission))
                throw new IllegalStateException("Unexpected split " + permission + " in " + declared);
            if (at >= 0) {
                int flags = pkg.requestedPermissionsFlags[at];
                if (((flags & PackageInfo.REQUESTED_PERMISSION_IMPLICIT) != 0) != (i > 0)
                        || (flags & PackageInfo.REQUESTED_PERMISSION_GRANTED) != 0)
                    throw new IllegalStateException("Unexpected flags " + flags + " for " + permission);
            }
            if (checkSelfPermission(permission) != PackageManager.PERMISSION_DENIED
                    || pm.checkPermission(permission, name) != PackageManager.PERMISSION_DENIED)
                throw new IllegalStateException("Unexpected access to " + permission);
        }
        Log.i("bndroid-permissions", "PERMISSION_SPLIT_OK target=" + target + " implicit=" + implicit
                + " denied=" + SENSORS.length + " network_split=0");
    }
}
