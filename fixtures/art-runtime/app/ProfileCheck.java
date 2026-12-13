package org.bndroid.counter;

import android.accounts.AccountManager;
import android.content.ComponentName;
import android.content.ContentResolver;
import android.content.Context;
import android.content.Intent;
import android.content.pm.CrossProfileApps;
import android.content.pm.PackageManager;
import android.os.Looper;
import android.util.Log;

/** Check an empty Android user with no external account or sync access. */
final class ProfileCheck {
    static void verify(Context context) {
        AccountManager accounts = context.getSystemService(AccountManager.class);
        CrossProfileApps profiles = context.getSystemService(CrossProfileApps.class);
        if (accounts == null || accounts.getAccounts().length != 0
                || accounts.getAccountsByType("org.example").length != 0
                || accounts.getAuthenticatorTypes().length != 0 || profiles == null
                || !profiles.getTargetUserProfiles().isEmpty() || profiles.canInteractAcrossProfiles()
                || profiles.canRequestInteractAcrossProfiles())
            throw new IllegalStateException("Unexpected guest accounts or user profiles");
        if (context.checkSelfPermission(android.Manifest.permission.READ_SYNC_SETTINGS) != PackageManager.PERMISSION_GRANTED
                || context.checkSelfPermission(android.Manifest.permission.READ_SYNC_STATS) != PackageManager.PERMISSION_GRANTED
                || context.checkSelfPermission(android.Manifest.permission.WRITE_SYNC_SETTINGS) != PackageManager.PERMISSION_DENIED
                || ContentResolver.getMasterSyncAutomatically()
                || !ContentResolver.getCurrentSyncs().isEmpty() || ContentResolver.getSyncAdapterTypes().length != 0)
            throw new IllegalStateException("Unexpected synchronization access");
        Object observer = ContentResolver.addStatusChangeListener(ContentResolver.SYNC_OBSERVER_TYPE_SETTINGS,
                which -> { throw new IllegalStateException("Sync changed"); });
        ContentResolver.removeStatusChangeListener(observer);
        components(context);
        accounts.getAccountsByTypeAndFeatures("org.example", new String[]{"local"}, future -> {
            try {
                if (Looper.myLooper() != Looper.getMainLooper() || future.getResult().length != 0)
                    throw new IllegalStateException("Account query did not return an empty result");
            } catch (Exception failure) {
                throw new IllegalStateException("Account callback failed", failure);
            }
            Log.i("bndroid-counter", "COUNTER_PROFILE_OK accounts=0 targets=0 sync=0 components=1");
        }, null);
    }

    private static void components(Context context) {
        PackageManager manager = context.getPackageManager();
        Intent page = new Intent(context, DetailsActivity.class);
        ComponentName activity = page.getComponent();
        if (manager.getComponentEnabledSetting(activity) != PackageManager.COMPONENT_ENABLED_STATE_DEFAULT)
            throw new IllegalStateException("Unexpected initial override");
        manager.setComponentEnabledSetting(activity, PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
                PackageManager.DONT_KILL_APP);
        if (manager.getComponentEnabledSetting(activity) != PackageManager.COMPONENT_ENABLED_STATE_DISABLED
                || manager.resolveActivity(page, 0) != null
                || manager.resolveActivity(page, PackageManager.MATCH_DISABLED_COMPONENTS) == null)
            throw new IllegalStateException("Component override was ignored");
        manager.setComponentEnabledSetting(activity, PackageManager.COMPONENT_ENABLED_STATE_DEFAULT,
                PackageManager.DONT_KILL_APP);
        if (manager.resolveActivity(page, 0) == null)
            throw new IllegalStateException("Default component not restored");
        try {
            manager.setComponentEnabledSetting(new ComponentName(context.getPackageName(), "org.example.Unknown"),
                    PackageManager.COMPONENT_ENABLED_STATE_ENABLED, PackageManager.DONT_KILL_APP);
            throw new IllegalStateException("Enabled an undeclared component");
        } catch (IllegalArgumentException expected) {
            // Only names from the verified package are eligible.
        }
    }
}
