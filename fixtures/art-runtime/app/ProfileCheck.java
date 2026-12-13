package org.bndroid.counter;

import android.accounts.AccountManager;
import android.app.UiModeManager;
import android.appwidget.AppWidgetManager;
import android.content.ComponentName;
import android.content.ContentResolver;
import android.content.Context;
import android.content.Intent;
import android.content.RestrictionsManager;
import android.content.pm.CrossProfileApps;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.os.Looper;
import android.os.Process;
import android.os.UserHandle;
import android.os.UserManager;
import android.util.Log;

import java.util.Collections;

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
        configuration(context);
        widgets(context);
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

    private static void widgets(Context context) {
        AppWidgetManager widgets = AppWidgetManager.getInstance(context);
        ComponentName component = new ComponentName(context, ReminderReceiver.class);
        if (widgets == null || widgets.isRequestPinAppWidgetSupported()
                || !widgets.getInstalledProviders().isEmpty() || widgets.getAppWidgetIds(component).length != 0
                || widgets.getAppWidgetInfo(1) != null || !widgets.getAppWidgetOptions(1).isEmpty())
            throw new IllegalStateException("Unexpected widget host or provider");
        widgets.updateAppWidgetProviderInfo(component, "org.bndroid.counter.expanded");
        try {
            widgets.updateAppWidgetProviderInfo(component, "missing");
            throw new IllegalStateException("Unknown widget metadata accepted");
        } catch (IllegalArgumentException expected) {}
        try {
            widgets.updateAppWidgetProviderInfo(new ComponentName("org.example", "org.example.Other"), null);
            throw new IllegalStateException("Foreign widget metadata accepted");
        } catch (SecurityException expected) {}
        widgets.updateAppWidgetProviderInfo(component, null);
        Log.i("bndroid-counter", "COUNTER_WIDGETS_OK ids=0 providers=0 pin=0");
    }

    private static void configuration(Context context) {
        UserManager users = context.getSystemService(UserManager.class);
        UserHandle self = Process.myUserHandle();
        if (users == null || !users.getUserProfiles().equals(Collections.singletonList(self))
                || users.getSerialNumberForUser(self) != 0 || !self.equals(users.getUserForSerialNumber(0))
                || users.getUserForSerialNumber(1) != null || !users.getUserRestrictions().isEmpty()
                || users.hasUserRestriction(UserManager.DISALLOW_MODIFY_ACCOUNTS)
                || !users.getApplicationRestrictions(context.getPackageName()).isEmpty())
            throw new IllegalStateException("Inconsistent user profile");
        try {
            users.getApplicationRestrictions("org.example.absent");
            throw new IllegalStateException("Read restrictions for another package");
        } catch (SecurityException expected) {
            // Only the current application is visible to this user.
        }
        RestrictionsManager restrictions = context.getSystemService(RestrictionsManager.class);
        if (restrictions == null || restrictions.hasRestrictionsProvider()
                || !restrictions.getApplicationRestrictions().isEmpty()
                || !restrictions.getApplicationRestrictionsPerAdmin().isEmpty())
            throw new IllegalStateException("Unexpected enterprise policy");
        UiModeManager mode = context.getSystemService(UiModeManager.class);
        mode.setApplicationNightMode(UiModeManager.MODE_NIGHT_NO);
        int config = context.getResources().getConfiguration().uiMode;
        if (mode.getCurrentModeType() != Configuration.UI_MODE_TYPE_NORMAL
                || mode.getNightMode() != UiModeManager.MODE_NIGHT_NO || mode.getContrast() != 0.0f
                || (config & Configuration.UI_MODE_TYPE_MASK) != Configuration.UI_MODE_TYPE_NORMAL
                || (config & Configuration.UI_MODE_NIGHT_MASK) != Configuration.UI_MODE_NIGHT_NO)
            throw new IllegalStateException("Inconsistent display mode");
        Log.i("bndroid-counter", "COUNTER_CONFIG_OK users=1 managed=0 night=0 contrast=0");
    }

    private static void components(Context context) {
        PackageManager manager = context.getPackageManager();
        Intent page = new Intent(context, DetailsActivity.class);
        ComponentName activity = page.getComponent();
        Intent route = new Intent(DetailsActivity.ACTION).setPackage(context.getPackageName());
        if (manager.getComponentEnabledSetting(activity) != PackageManager.COMPONENT_ENABLED_STATE_DEFAULT)
            throw new IllegalStateException("Unexpected initial override");
        manager.setComponentEnabledSetting(activity, PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
                PackageManager.DONT_KILL_APP);
        if (manager.getComponentEnabledSetting(activity) != PackageManager.COMPONENT_ENABLED_STATE_DISABLED
                || manager.resolveActivity(route, 0) != null
                || manager.resolveActivity(route, PackageManager.MATCH_DISABLED_COMPONENTS) == null
                || manager.resolveActivity(page, 0) != null
                || manager.resolveActivity(page, PackageManager.MATCH_DISABLED_COMPONENTS) == null)
            throw new IllegalStateException("Component override was ignored");
        manager.setComponentEnabledSetting(activity, PackageManager.COMPONENT_ENABLED_STATE_DEFAULT,
                PackageManager.DONT_KILL_APP);
        if (manager.resolveActivity(page, 0) == null || manager.resolveActivity(route, 0) == null)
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
