package org.bndroid.bill;

import android.app.Application;
import android.content.pm.ApplicationInfo;
import java.util.Arrays;

public final class BillApplication extends Application {
    @Override public void onCreate() {
        super.onCreate();
        ApplicationInfo app = getApplicationInfo();
        if (!Arrays.equals(app.splitNames, new String[]{"amount", "bill", "bill.config.zh"})
                || !Arrays.equals(app.splitSourceDirs, app.splitPublicSourceDirs))
            throw new IllegalStateException("Incomplete bill modules");
        // Neither feature should be resolvable through the isolated base.
        for (String type : new String[]{"Amount", "BillActivity", "DraftProvider", "SavedReceiver", "DraftService"}) {
            try {
                getClassLoader().loadClass(getPackageName() + "." + type);
                throw new IllegalStateException("Unexpected feature in base loader");
            } catch (ClassNotFoundException expected) {
                // Only the feature context will resolve these classes.
            }
        }
    }
}
