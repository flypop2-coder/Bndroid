#!/usr/bin/env python3
"""Derive selected AIDL transaction codes from the verified local Framework DEX."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile

from android_framework_inputs import SERVICE_JARS

WANTED = {
    ("Landroid/app/IActivityManager$Stub;", "TRANSACTION_attachApplication"): "ACTIVITY_ATTACH",
    ("Landroid/app/IApplicationThread$Stub;", "TRANSACTION_schedulePing"): "APPLICATION_PING",
    ("Landroid/os/IRemoteCallback$Stub;", "TRANSACTION_sendResult"): "CALLBACK_RESULT",
}
SIGNATURES = {
    ("Landroid/app/IActivityManager;", "attachApplication"): "(Landroid/app/IApplicationThread;J)V",
    ("Landroid/app/IApplicationThread;", "schedulePing"): "(Landroid/os/RemoteCallback;)V",
    ("Landroid/os/IRemoteCallback;", "sendResult"): "(Landroid/os/Bundle;)V",
}


# Keep wire layouts tied to the installed Android build. Fail closed on
# renamed methods, changed signatures or transaction-code drift in the stubs.
for interface, methods in {
    "android/app/IActivityManager": {
        "bindService": ("ACTIVITY_BIND_SERVICE",
            "(Landroid/app/IApplicationThread;Landroid/os/IBinder;Landroid/content/Intent;Ljava/lang/String;"
            "Landroid/app/IServiceConnection;JLjava/lang/String;I)I"),
        "bindServiceInstance": ("ACTIVITY_BIND_INSTANCE",
            "(Landroid/app/IApplicationThread;Landroid/os/IBinder;Landroid/content/Intent;Ljava/lang/String;"
            "Landroid/app/IServiceConnection;JLjava/lang/String;Ljava/lang/String;I)I"),
        "unbindService": ("ACTIVITY_UNBIND_SERVICE", "(Landroid/app/IServiceConnection;)Z"),
        "publishService": ("ACTIVITY_PUBLISH_SERVICE", "(Landroid/os/IBinder;Landroid/os/IBinder;Landroid/os/IBinder;)V"),
        "unbindFinished": ("ACTIVITY_UNBIND_FINISHED", "(Landroid/os/IBinder;Landroid/os/IBinder;)V"),
        "peekService": ("ACTIVITY_PEEK_SERVICE",
            "(Landroid/content/Intent;Ljava/lang/String;Ljava/lang/String;)Landroid/os/IBinder;"),
        "startService": ("ACTIVITY_START_SERVICE",
            "(Landroid/app/IApplicationThread;Landroid/content/Intent;Ljava/lang/String;Z"
            "Ljava/lang/String;Ljava/lang/String;I)Landroid/content/ComponentName;"),
        "stopService": ("ACTIVITY_STOP_SERVICE",
            "(Landroid/app/IApplicationThread;Landroid/content/Intent;Ljava/lang/String;I)I"),
        "stopServiceToken": ("ACTIVITY_STOP_TOKEN", "(Landroid/content/ComponentName;Landroid/os/IBinder;I)Z"),
        "serviceDoneExecuting": ("ACTIVITY_SERVICE_DONE", "(Landroid/os/IBinder;III)V"),
        "cancelIntentSender": ("ACTIVITY_CANCEL_SENDER", "(Landroid/content/IIntentSender;)V"),
        "getInfoForIntentSender": ("ACTIVITY_SENDER_INFO",
            "(Landroid/content/IIntentSender;)Landroid/app/ActivityManager$PendingIntentInfo;"),
        "sendIntentSender": ("ACTIVITY_SEND",
            "(Landroid/app/IApplicationThread;Landroid/content/IIntentSender;Landroid/os/IBinder;I"
            "Landroid/content/Intent;Ljava/lang/String;Landroid/content/IIntentReceiver;"
            "Ljava/lang/String;Landroid/os/Bundle;)I"),
        "getIntentSenderWithFeature": ("ACTIVITY_SENDER",
            "(ILjava/lang/String;Ljava/lang/String;Landroid/os/IBinder;Ljava/lang/String;I"
            "[Landroid/content/Intent;[Ljava/lang/String;ILandroid/os/Bundle;I)Landroid/content/IIntentSender;"),
        "getMyMemoryState": ("ACTIVITY_MEMORY", "(Landroid/app/ActivityManager$RunningAppProcessInfo;)V"),
        "getRunningAppProcesses": ("ACTIVITY_PROCESSES", "()Ljava/util/List;"),
        "getHistoricalProcessExitReasons": ("ACTIVITY_HISTORY", "(Ljava/lang/String;III)Landroid/content/pm/ParceledListSlice;"),
        "broadcastIntentWithFeature": ("ACTIVITY_BROADCAST",
            "(Landroid/app/IApplicationThread;Ljava/lang/String;Landroid/content/Intent;Ljava/lang/String;"
            "Landroid/content/IIntentReceiver;ILjava/lang/String;Landroid/os/Bundle;[Ljava/lang/String;"
            "[Ljava/lang/String;[Ljava/lang/String;ILandroid/os/Bundle;ZZI)I"),
        "registerReceiverWithFeature": ("ACTIVITY_RECEIVER", "(Landroid/app/IApplicationThread;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Landroid/content/IIntentReceiver;Landroid/content/IntentFilter;Ljava/lang/String;II)Landroid/content/Intent;"),
        "unregisterReceiver": ("ACTIVITY_UNREGISTER", "(Landroid/content/IIntentReceiver;)V"),
        "publishContentProviders": ("ACTIVITY_PUBLISH_PROVIDERS", "(Landroid/app/IApplicationThread;Ljava/util/List;)V"),
        "getContentProvider": ("ACTIVITY_PROVIDER", "(Landroid/app/IApplicationThread;Ljava/lang/String;Ljava/lang/String;IZ)Landroid/app/ContentProviderHolder;"),
        "getCurrentUserId": ("ACTIVITY_CURRENT_USER", "()I"),
        "isUserAMonkey": ("ACTIVITY_MONKEY", "()Z"),
        "checkPermission": ("ACTIVITY_CHECK_PERMISSION", "(Ljava/lang/String;II)I"),
        "checkPermissionForDevice": ("ACTIVITY_CHECK_DEVICE", "(Ljava/lang/String;III)I"),
        "frozenBinderTransactionDetected": ("ACTIVITY_FROZEN", "(IIII)V"),
        "reportOptimizationInfo": ("ACTIVITY_OPTIMIZATION", "(Landroid/os/IBinder;Ljava/lang/String;Ljava/lang/String;)V"),
        "finishAttachApplication": ("ACTIVITY_FINISH_ATTACH", "(JJ)V"),
    },
    "android/app/IServiceConnection": {
        "connected": ("CONNECTION_CONNECTED",
            "(Landroid/content/ComponentName;Landroid/os/IBinder;Landroid/app/IBinderSession;Z)V"),
    },
    "android/app/IApplicationThread": {
        "scheduleBindService": ("APPLICATION_BIND_SERVICE",
            "(Landroid/os/IBinder;Landroid/os/IBinder;Landroid/content/Intent;ZIJ)V"),
        "scheduleUnbindService": ("APPLICATION_UNBIND_SERVICE",
            "(Landroid/os/IBinder;Landroid/os/IBinder;Landroid/content/Intent;)V"),
        "scheduleCreateService": ("APPLICATION_CREATE_SERVICE",
            "(Landroid/os/IBinder;Landroid/content/pm/ServiceInfo;Landroid/content/res/CompatibilityInfo;I)V"),
        "scheduleServiceArgs": ("APPLICATION_SERVICE_ARGS", "(Landroid/os/IBinder;Landroid/content/pm/ParceledListSlice;)V"),
        "scheduleStopService": ("APPLICATION_STOP_SERVICE", "(Landroid/os/IBinder;)V"),
        "scheduleReceiver": ("APPLICATION_MANIFEST_RECEIVER",
            "(Landroid/content/Intent;Landroid/content/pm/ActivityInfo;Landroid/content/res/CompatibilityInfo;"
            "ILjava/lang/String;Landroid/os/Bundle;ZZIIILjava/lang/String;)V"),
        "scheduleRegisteredReceiver": ("APPLICATION_RECEIVER", "(Landroid/content/IIntentReceiver;Landroid/content/Intent;ILjava/lang/String;Landroid/os/Bundle;ZZZIIILjava/lang/String;)V"),
        "scheduleTransaction": ("APPLICATION_TRANSACTION", "(Landroid/app/servertransaction/ClientTransaction;)V"),
        "bindApplication": ("APPLICATION_BIND",
            "(Ljava/lang/String;Landroid/content/pm/ApplicationInfo;Ljava/lang/String;Ljava/lang/String;ZLandroid/content/pm/ProviderInfoList;Landroid/content/ComponentName;Landroid/app/ProfilerInfo;Landroid/os/Bundle;Landroid/app/IInstrumentationWatcher;Landroid/app/IUiAutomationConnection;IZZZZLandroid/content/res/Configuration;Landroid/content/res/CompatibilityInfo;Ljava/util/Map;Landroid/os/Bundle;Ljava/lang/String;Landroid/content/AutofillOptions;Landroid/content/ContentCaptureOptions;[J[JZLandroid/os/SharedMemory;Ljava/io/FileDescriptor;JJ)V"),
    },
    "android/content/pm/IPackageManager": {
        "getSdkSandboxPackageName": ("PM_SDK_SANDBOX", "()Ljava/lang/String;"),
        "getComponentEnabledSetting": ("PM_COMPONENT_STATE", "(Landroid/content/ComponentName;I)I"),
        "setComponentEnabledSetting": ("PM_SET_COMPONENT",
            "(Landroid/content/ComponentName;IIILjava/lang/String;)V"),
        "getModuleInfo": ("PM_MODULE_INFO", "(Ljava/lang/String;I)Landroid/content/pm/ModuleInfo;"),
        "getInstalledModules": ("PM_INSTALLED_MODULES", "(I)Ljava/util/List;"),
        "getApplicationInfo": ("PM_APPLICATION_INFO", "(Ljava/lang/String;JI)Landroid/content/pm/ApplicationInfo;"),
        "getInstrumentationInfoAsUser": ("PM_INSTRUMENTATION", "(Landroid/content/ComponentName;II)Landroid/content/pm/InstrumentationInfo;"),
        "queryProperty": ("PM_QUERY_PROPERTY", "(Ljava/lang/String;I)Landroid/content/pm/ParceledListSlice;"),
        "getProviderInfo": ("PM_PROVIDER_INFO", "(Landroid/content/ComponentName;JI)Landroid/content/pm/ProviderInfo;"),
        "resolveContentProvider": ("PM_RESOLVE_PROVIDER", "(Ljava/lang/String;JI)Landroid/content/pm/ProviderInfo;"),
        "resolveIntent": ("PM_RESOLVE_INTENT", "(Landroid/content/Intent;Ljava/lang/String;JI)Landroid/content/pm/ResolveInfo;"),
        "queryIntentActivities": ("PM_QUERY_ACTIVITIES", "(Landroid/content/Intent;Ljava/lang/String;JI)Landroid/content/pm/ParceledListSlice;"),
        "resolveService": ("PM_RESOLVE_SERVICE", "(Landroid/content/Intent;Ljava/lang/String;JI)Landroid/content/pm/ResolveInfo;"),
        "queryIntentServices": ("PM_QUERY_SERVICES", "(Landroid/content/Intent;Ljava/lang/String;JI)Landroid/content/pm/ParceledListSlice;"),
        "queryIntentReceivers": ("PM_QUERY_RECEIVERS", "(Landroid/content/Intent;Ljava/lang/String;JI)Landroid/content/pm/ParceledListSlice;"),
        "queryIntentContentProviders": ("PM_QUERY_PROVIDERS", "(Landroid/content/Intent;Ljava/lang/String;JI)Landroid/content/pm/ParceledListSlice;"),
        "getReceiverInfo": ("PM_RECEIVER_INFO", "(Landroid/content/ComponentName;JI)Landroid/content/pm/ActivityInfo;"),
        "getServiceInfo": ("PM_SERVICE_INFO", "(Landroid/content/ComponentName;JI)Landroid/content/pm/ServiceInfo;"),
        "getActivityInfo": ("PM_ACTIVITY_INFO", "(Landroid/content/ComponentName;JI)Landroid/content/pm/ActivityInfo;"),
        "getPackageInfo": ("PM_PACKAGE_INFO", "(Ljava/lang/String;JI)Landroid/content/pm/PackageInfo;"),
        "getPackageUid": ("PM_PACKAGE_UID", "(Ljava/lang/String;JI)I"),
        "getPackagesForUid": ("PM_PACKAGES_FOR_UID", "(I)[Ljava/lang/String;"),
        "getNameForUid": ("PM_NAME_FOR_UID", "(I)Ljava/lang/String;"),
        "getNamesForUids": ("PM_NAMES_FOR_UIDS", "([I)[Ljava/lang/String;"),
        "getPackageGids": ("PM_PACKAGE_GIDS", "(Ljava/lang/String;JI)[I"),
        "getTargetSdkVersion": ("PM_TARGET_SDK", "(Ljava/lang/String;)I"),
        "getApplicationEnabledSetting": ("PM_ENABLED", "(Ljava/lang/String;I)I"),
        "getInstalledApplications": ("PM_APPLICATIONS", "(JI)Landroid/content/pm/ParceledListSlice;"),
        "getInstalledPackages": ("PM_PACKAGES", "(JI)Landroid/content/pm/ParceledListSlice;"),
        "getInstallSourceInfo": ("PM_SOURCE", "(Ljava/lang/String;I)Landroid/content/pm/InstallSourceInfo;"),
        "getInstallerPackageName": ("PM_INSTALLER", "(Ljava/lang/String;)Ljava/lang/String;"),
        "isPackageAvailable": ("PM_AVAILABLE", "(Ljava/lang/String;I)Z"),
        "checkPermission": ("PM_CHECK_PERMISSION", "(Ljava/lang/String;Ljava/lang/String;I)I"),
        "checkUidPermission": ("PM_CHECK_UID_PERMISSION", "(Ljava/lang/String;I)I"),
        "hasSigningCertificate": ("PM_HAS_SIGNER", "(Ljava/lang/String;[BI)Z"),
        "hasUidSigningCertificate": ("PM_UID_HAS_SIGNER", "(I[BI)Z"),
        "checkSignatures": ("PM_SIGNATURES", "(Ljava/lang/String;Ljava/lang/String;I)I"),
        "checkUidSignatures": ("PM_UID_SIGNATURES", "(II)I"),
        "getSystemAvailableFeatures": ("PM_FEATURES", "()Landroid/content/pm/ParceledListSlice;"),
        "hasSystemFeature": ("PM_HAS_FEATURE", "(Ljava/lang/String;I)Z"),
        "notifyPackageUse": ("PM_NOTIFY_USE", "(Ljava/lang/String;I)V"),
        "isInstantApp": ("PM_IS_INSTANT", "(Ljava/lang/String;I)Z"),
    },
    "android/app/IActivityTaskManager": {
        "startActivity": ("TASK_START",
            "(Landroid/app/IApplicationThread;Ljava/lang/String;Ljava/lang/String;Landroid/content/Intent;"
            "Ljava/lang/String;Landroid/os/IBinder;Ljava/lang/String;IILandroid/app/ProfilerInfo;Landroid/os/Bundle;)I"),
    },
    "android/app/IRequestFinishCallback": {
        "requestFinish": ("REQUEST_FINISH", "()V"),
    },
    "android/app/IActivityClientController": {
        "moveActivityTaskToBack": ("CLIENT_MOVE_BACK", "(Landroid/os/IBinder;Z)Z"),
        "onBackPressed": ("CLIENT_BACK", "(Landroid/os/IBinder;Landroid/app/IRequestFinishCallback;)V"),
        "finishActivity": ("CLIENT_FINISH", "(Landroid/os/IBinder;ILandroid/content/Intent;I)Z"),
        "activityPaused": ("CLIENT_PAUSED", "(Landroid/os/IBinder;)V"),
        "activityStopped": ("CLIENT_STOPPED",
            "(Landroid/os/IBinder;Landroid/os/Bundle;Landroid/os/PersistableBundle;"
            "Landroid/app/HandoffActivityData;Ljava/lang/CharSequence;)V"),
        "activityDestroyed": ("CLIENT_DESTROYED", "(Landroid/os/IBinder;)V"),
        "activityResumed": ("CLIENT_RESUMED", "(Landroid/os/IBinder;Z)V"),
        "activityIdle": ("CLIENT_IDLE", "(Landroid/os/IBinder;Landroid/content/res/Configuration;Z)V"),
        "getDisplayId": ("CLIENT_DISPLAY", "(Landroid/os/IBinder;)I"),
        "getTaskForActivity": ("CLIENT_TASK", "(Landroid/os/IBinder;Z)I"),
        "isTopOfTask": ("CLIENT_TOP", "(Landroid/os/IBinder;)Z"),
        "getCallingPackage": ("CLIENT_CALLER_PACKAGE", "(Landroid/os/IBinder;)Ljava/lang/String;"),
        "getCallingActivity": ("CLIENT_CALLER_ACTIVITY", "(Landroid/os/IBinder;)Landroid/content/ComponentName;"),
        "getLaunchedFromUid": ("CLIENT_UID", "(Landroid/os/IBinder;)I"),
        "getLaunchedFromPackage": ("CLIENT_SOURCE", "(Landroid/os/IBinder;)Ljava/lang/String;"),
        "setTaskDescription": ("CLIENT_DESCRIPTION", "(Landroid/os/IBinder;Landroid/app/ActivityManager$TaskDescription;)V"),
        "setShowWhenLocked": ("CLIENT_SHOW_LOCKED", "(Landroid/os/IBinder;Z)V"),
        "setTurnScreenOn": ("CLIENT_TURN_ON", "(Landroid/os/IBinder;Z)V"),
        "reportActivityFullyDrawn": ("CLIENT_DRAWN", "(Landroid/os/IBinder;Z)V"),
        "reportSizeConfigurations": ("CLIENT_SIZES", "(Landroid/os/IBinder;Landroid/window/SizeConfigurationBuckets;)V"),
    },
    "android/view/IWindowManager": {
        "getCurrentAnimatorScale": ("WINDOW_ANIMATOR_SCALE", "()F"),
        "getAnimationScale": ("WINDOW_SCALE", "(I)F"),
        "getInitialDisplayDensity": ("WINDOW_INITIAL_DENSITY", "(I)I"),
        "getBaseDisplayDensity": ("WINDOW_BASE_DENSITY", "(I)I"),
        "hasNavigationBar": ("WINDOW_NAVIGATION", "(I)Z"),
        "isInTouchMode": ("WINDOW_TOUCH_MODE", "(I)Z"),
        "setInTouchMode": ("WINDOW_SET_TOUCH_MODE", "(ZI)V"),
        "getWindowInsets": ("WINDOW_INSETS", "(ILandroid/os/IBinder;Landroid/view/InsetsState;)V"),
        "getStableInsets": ("WINDOW_STABLE", "(ILandroid/graphics/Rect;)V"),
        "getBaseDisplaySize": ("WINDOW_BASE_SIZE", "(ILandroid/graphics/Point;)V"),
        "getInitialDisplaySize": ("WINDOW_INITIAL_SIZE", "(ILandroid/graphics/Point;)V"),
        "getDefaultDisplayRotation": ("WINDOW_ROTATION", "()I"),
        "getPossibleDisplayInfo": ("WINDOW_POSSIBLE", "(I)Ljava/util/List;"),
    },
    "android/hardware/display/IDisplayManager": {
        "getOverlaySupport": ("DISPLAY_OVERLAY", "()Landroid/hardware/OverlayProperties;"),
        "getPreferredWideGamutColorSpaceId": ("DISPLAY_GAMUT", "()I"),
        "getDisplayInfo": ("DISPLAY_INFO", "(I)Landroid/view/DisplayInfo;"),
        "getDisplayIds": ("DISPLAY_IDS", "(Z)[I"),
        "isUidPresentOnDisplay": ("DISPLAY_UID", "(II)Z"),
        "registerCallback": ("DISPLAY_REGISTER", "(Landroid/hardware/display/IDisplayManagerCallback;)V"),
        "registerCallbackWithEventMask": ("DISPLAY_MASK", "(Landroid/hardware/display/IDisplayManagerCallback;J)V"),
    },
    "android/hardware/input/IInputManager": {
        "getVelocityTrackerStrategy": ("INPUT_VELOCITY", "()Ljava/lang/String;"),
        "getInputDeviceIds": ("INPUT_IDS", "()[I"),
        "getInputDevice": ("INPUT_DEVICE", "(I)Landroid/view/InputDevice;"),
        "registerInputDevicesChangedListener": ("INPUT_LISTENER", "(Landroid/hardware/input/IInputDevicesChangedListener;)V"),
        "hasKeys": ("INPUT_HAS_KEYS", "(II[I[Z)Z"),
        "getKeyCodeForKeyLocation": ("INPUT_KEY_LOCATION", "(II)I"),
    },
    "com/android/internal/view/IInputMethodManager": {
        "addClient": ("IME_ADD", "(Lcom/android/internal/inputmethod/IInputMethodClient;Lcom/android/internal/inputmethod/IRemoteInputConnection;I)V"),
        "getCurrentInputMethodInfoAsUser": ("IME_CURRENT", "(I)Landroid/view/inputmethod/InputMethodInfo;"),
        "isStylusHandwritingAvailableAsUser": ("IME_HANDWRITING", "(IZ)Z"),
        "getImeTrackerService": ("IME_TRACKER", "()Lcom/android/internal/inputmethod/IImeTracker;"),
        "isImeTraceEnabled": ("IME_TRACE", "()Z"),
        "isInputMethodPickerShownForTest": ("IME_PICKER", "()Z"),
    },
    "android/app/role/IRoleManager": {
        "getSmsRoleHolder": ("ROLE_SMS", "(I)Ljava/lang/String;"),
        "isRoleAvailableAsUser": ("ROLE_AVAILABLE", "(Ljava/lang/String;I)Z"),
        "isRoleHeldAsUser": ("ROLE_HELD", "(Ljava/lang/String;Ljava/lang/String;I)Z"),
    },
    "com/android/internal/textservice/ITextServicesManager": {
        "getCurrentSpellChecker": ("SPELL_CURRENT", "(ILjava/lang/String;)Landroid/view/textservice/SpellCheckerInfo;"),
        "getCurrentSpellCheckerSubtype": ("SPELL_SUBTYPE", "(IZ)Landroid/view/textservice/SpellCheckerSubtype;"),
        "getEnabledSpellCheckers": ("SPELL_LIST", "(I)[Landroid/view/textservice/SpellCheckerInfo;"),
        "isSpellCheckerEnabled": ("SPELL_ENABLED", "(I)Z"),
    },
    "com/android/internal/appwidget/IAppWidgetService": {
        "updateAppWidgetProviderInfo": ("WIDGET_METADATA", "(Landroid/content/ComponentName;Ljava/lang/String;)V"),
        "getAppWidgetIds": ("WIDGET_IDS", "(Landroid/content/ComponentName;)[I"),
        "getAppWidgetIdsForHost": ("WIDGET_HOST_IDS", "(Ljava/lang/String;I)[I"),
        "getAppWidgetInfo": ("WIDGET_INFO", "(Ljava/lang/String;I)Landroid/appwidget/AppWidgetProviderInfo;"),
        "getAppWidgetOptions": ("WIDGET_OPTIONS", "(Ljava/lang/String;I)Landroid/os/Bundle;"),
        "getInstalledProvidersForProfile": ("WIDGET_PROVIDERS",
            "(IILjava/lang/String;)Landroid/content/pm/ParceledListSlice;"),
        "getMaxBitmapMemory": ("WIDGET_BITMAP_LIMIT", "()I"),
        "notifyProviderInheritance": ("WIDGET_INHERITANCE", "([Landroid/content/ComponentName;)V"),
        "isRequestPinAppWidgetSupported": ("WIDGET_PIN_SUPPORTED", "()Z"),
        "hasBindAppWidgetPermission": ("WIDGET_BIND_PERMISSION", "(Ljava/lang/String;I)Z"),
        "isBoundWidgetPackage": ("WIDGET_BOUND", "(Ljava/lang/String;I)Z"),
        "isFirstConfigActivityPending": ("WIDGET_CONFIG_PENDING", "(Ljava/lang/String;I)Z"),
    },
    "android/content/IRestrictionsManager": {
        "getApplicationRestrictions": ("RESTRICTIONS_APP", "(Ljava/lang/String;)Landroid/os/Bundle;"),
        "getApplicationRestrictionsPerAdminForUser": ("RESTRICTIONS_ADMINS", "(ILjava/lang/String;)Ljava/util/List;"),
        "hasRestrictionsProvider": ("RESTRICTIONS_PROVIDER", "()Z"),
        "createLocalApprovalIntent": ("RESTRICTIONS_APPROVAL", "()Landroid/content/Intent;"),
    },
    "android/app/IUiModeManager": {
        "addCallback": ("UI_CALLBACK_ADD", "(Landroid/app/IUiModeManagerCallback;I)V"),
        "removeCallback": ("UI_CALLBACK_REMOVE", "(Landroid/app/IUiModeManagerCallback;I)V"),
        "getCurrentModeType": ("UI_CURRENT_MODE", "(I)I"),
        "setApplicationNightMode": ("UI_APPLICATION_NIGHT", "(I)V"),
        "getNightMode": ("UI_NIGHT_MODE", "(I)I"),
        "getContrast": ("UI_CONTRAST", "(I)F"),
        "getForceInvertState": ("UI_INVERT", "(I)I"),
        "getForceInvertOverrideState": ("UI_INVERT_OVERRIDE", "(ILjava/lang/String;)I"),
        "isUiModeLocked": ("UI_LOCKED", "()Z"),
        "isNightModeLocked": ("UI_NIGHT_LOCKED", "()Z"),
        "getActiveProjectionTypes": ("UI_PROJECTIONS", "()I"),
        "getProjectingPackages": ("UI_PROJECTORS", "(I)Ljava/util/List;"),
    },
    "android/os/IUserManager": {
        "getProfileIds": ("USER_PROFILES", "(IZ)[I"),
        "getProfileIdsExcludingHidden": ("USER_VISIBLE_PROFILES", "(IZ)[I"),
        "getUserSerialNumber": ("USER_SERIAL", "(I)I"),
        "getUserHandle": ("USER_HANDLE", "(I)I"),
        "getUserRestrictions": ("USER_RESTRICTIONS", "(I)Landroid/os/Bundle;"),
        "hasUserRestriction": ("USER_RESTRICTED", "(Ljava/lang/String;I)Z"),
        "getApplicationRestrictions": ("USER_APP_RESTRICTIONS", "(Ljava/lang/String;)Landroid/os/Bundle;"),
        "getApplicationRestrictionsForUser": ("USER_APP_RESTRICTIONS_FOR", "(Ljava/lang/String;I)Landroid/os/Bundle;"),
        "isSameProfileGroup": ("USER_SAME_GROUP", "(II)Z"),
        "isHeadlessSystemUserMode": ("USER_HEADLESS", "()Z"),
        "getProfileType": ("USER_PROFILE", "(I)Ljava/lang/String;"),
        "isUserRunning": ("USER_RUNNING", "(I)Z"),
        "isUserVisible": ("USER_VISIBLE", "(I)Z"),
        "isUserForeground": ("USER_FOREGROUND", "(I)Z"),
        "isUserUnlockingOrUnlocked": ("USER_UNLOCKING", "(I)Z"),
        "isUserUnlocked": ("USER_UNLOCKED", "(I)Z"),
        "isMainUser": ("USER_MAIN", "(I)Z"),
        "isDemoUser": ("USER_DEMO", "(I)Z"),
        "isQuietModeEnabled": ("USER_QUIET", "(I)Z"),
    },
    "android/accounts/IAccountManager": {
        "getAccountsAsUser": ("ACCOUNT_LIST", "(Ljava/lang/String;ILjava/lang/String;)[Landroid/accounts/Account;"),
        "getAccountsForPackage": ("ACCOUNT_FOR_PACKAGE",
            "(Ljava/lang/String;ILjava/lang/String;)[Landroid/accounts/Account;"),
        "getAccountsByTypeForPackage": ("ACCOUNT_FOR_TYPE",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)[Landroid/accounts/Account;"),
        "getAuthenticatorTypes": ("ACCOUNT_AUTHENTICATORS", "(I)[Landroid/accounts/AuthenticatorDescription;"),
        "getAccountsByFeatures": ("ACCOUNT_FEATURES",
            "(Landroid/accounts/IAccountManagerResponse;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)V"),
        "registerAccountListener": ("ACCOUNT_REGISTER", "([Ljava/lang/String;Ljava/lang/String;)V"),
        "unregisterAccountListener": ("ACCOUNT_UNREGISTER", "([Ljava/lang/String;Ljava/lang/String;)V"),
    },
    "android/accounts/IAccountManagerResponse": {
        "onResult": ("ACCOUNT_RESULT", "(Landroid/os/Bundle;)V"),
    },
    "android/content/pm/ICrossProfileApps": {
        "getTargetUserProfiles": ("CROSS_TARGETS", "(Ljava/lang/String;)Ljava/util/List;"),
        "canInteractAcrossProfiles": ("CROSS_ALLOWED", "(Ljava/lang/String;)Z"),
        "canRequestInteractAcrossProfiles": ("CROSS_REQUEST", "(Ljava/lang/String;)Z"),
    },
    "android/app/IUriGrantsManager": {
        "getUriPermissions": ("URI_PERMISSIONS", "(Ljava/lang/String;ZZ)Landroid/content/pm/ParceledListSlice;"),
    },
    "android/content/IContentService": {
        "getMasterSyncAutomatically": ("CONTENT_MASTER_SYNC", "()Z"),
        "getMasterSyncAutomaticallyAsUser": ("CONTENT_MASTER_USER", "(I)Z"),
        "getSyncAdapterTypes": ("CONTENT_ADAPTERS", "()[Landroid/content/SyncAdapterType;"),
        "getSyncAdapterTypesAsUser": ("CONTENT_ADAPTERS_USER", "(I)[Landroid/content/SyncAdapterType;"),
        "getCurrentSyncs": ("CONTENT_CURRENT_SYNCS", "()Ljava/util/List;"),
        "getCurrentSyncsAsUser": ("CONTENT_SYNCS_USER", "(I)Ljava/util/List;"),
        "addStatusChangeListener": ("CONTENT_SYNC_ADD", "(ILandroid/content/ISyncStatusObserver;)V"),
        "removeStatusChangeListener": ("CONTENT_SYNC_REMOVE", "(Landroid/content/ISyncStatusObserver;)V"),
        "registerContentObserver": ("CONTENT_REGISTER", "(Landroid/net/Uri;ZLandroid/database/IContentObserver;II)V"),
        "unregisterContentObserver": ("CONTENT_UNREGISTER", "(Landroid/database/IContentObserver;)V"),
        "notifyChange": ("CONTENT_CHANGED", "([Landroid/net/Uri;Landroid/database/IContentObserver;ZIIILjava/lang/String;)V"),
    },
    "android/database/IContentObserver": {
        "onChangeEtc": ("OBSERVER_CHANGE", "(Z[Landroid/net/Uri;II)V"),
    },
    "android/app/job/IJobScheduler": {
        "schedule": ("JOB_SCHEDULE", "(Ljava/lang/String;Landroid/app/job/JobInfo;)I"),
        "enqueue": ("JOB_ENQUEUE", "(Ljava/lang/String;Landroid/app/job/JobInfo;Landroid/app/job/JobWorkItem;)I"),
        "cancel": ("JOB_CANCEL", "(Ljava/lang/String;I)V"),
        "cancelAll": ("JOB_CANCEL_ALL", "()V"),
        "cancelAllInNamespace": ("JOB_CLEAR", "(Ljava/lang/String;)V"),
        "getAllPendingJobs": ("JOB_ALL", "()Ljava/util/Map;"),
        "getAllPendingJobsInNamespace": ("JOB_LIST", "(Ljava/lang/String;)Landroid/content/pm/ParceledListSlice;"),
        "getPendingJob": ("JOB_PENDING", "(Ljava/lang/String;I)Landroid/app/job/JobInfo;"),
        "getPendingJobReason": ("JOB_REASON", "(Ljava/lang/String;I)I"),
        "getPendingJobReasons": ("JOB_REASONS", "(Ljava/lang/String;I)[I"),
        "getPendingJobReasonsHistory": ("JOB_HISTORY", "(Ljava/lang/String;I)Ljava/util/List;"),
        "canRunUserInitiatedJobs": ("JOB_CAN_RUN", "(Ljava/lang/String;)Z"),
        "hasRunUserInitiatedJobsPermission": ("JOB_PERMISSION", "(Ljava/lang/String;I)Z"),
    },
    "android/content/pm/IShortcutService": {
        "getShortcuts": ("SHORTCUT_LIST", "(Ljava/lang/String;II)Landroid/content/pm/ParceledListSlice;"),
        "getMaxShortcutCountPerActivity": ("SHORTCUT_MAX", "(Ljava/lang/String;I)I"),
        "getRemainingCallCount": ("SHORTCUT_CALLS", "(Ljava/lang/String;I)I"),
        "reportShortcutUsed": ("SHORTCUT_USED", "(Ljava/lang/String;Ljava/lang/String;I)V"),
        "isRequestPinItemSupported": ("SHORTCUT_PIN_ENABLED", "(II)Z"),
        "setDynamicShortcuts": ("SHORTCUT_SET", "(Ljava/lang/String;Landroid/content/pm/ParceledListSlice;I)Z"),
        "updateShortcuts": ("SHORTCUT_UPDATE", "(Ljava/lang/String;Landroid/content/pm/ParceledListSlice;I)Z"),
        "addDynamicShortcuts": ("SHORTCUT_ADD", "(Ljava/lang/String;Landroid/content/pm/ParceledListSlice;I)Z"),
        "enableShortcuts": ("SHORTCUT_ENABLE", "(Ljava/lang/String;Ljava/util/List;I)V"),
        "disableShortcuts": ("SHORTCUT_DISABLE", "(Ljava/lang/String;Ljava/util/List;Ljava/lang/CharSequence;II)V"),
        "removeDynamicShortcuts": ("SHORTCUT_REMOVE", "(Ljava/lang/String;Ljava/util/List;I)V"),
        "removeLongLivedShortcuts": ("SHORTCUT_REMOVE_LONG", "(Ljava/lang/String;Ljava/util/List;I)V"),
        "removeAllDynamicShortcuts": ("SHORTCUT_CLEAR", "(Ljava/lang/String;I)V"),
    },
    "android/os/IThermalService": {
        "getCurrentThermalStatus": ("THERMAL_STATUS", "()I"),
        "getThermalHeadroom": ("THERMAL_HEADROOM", "(I)F"),
        "getThermalHeadroomThresholds": ("THERMAL_THRESHOLDS", "()[F"),
        "registerThermalStatusListener": ("THERMAL_REGISTER", "(Landroid/os/IThermalStatusListener;)Z"),
        "unregisterThermalStatusListener": ("THERMAL_UNREGISTER", "(Landroid/os/IThermalStatusListener;)Z"),
    },
    "android/os/IThermalStatusListener": {
        "onStatusChange": ("THERMAL_CHANGED", "(I)V"),
    },
    "android/os/IPowerManager": {
        "acquireWakeLock": ("POWER_ACQUIRE", "(Landroid/os/IBinder;ILjava/lang/String;Ljava/lang/String;Landroid/os/WorkSource;Ljava/lang/String;ILandroid/os/IWakeLockCallback;)V"),
        "releaseWakeLock": ("POWER_RELEASE", "(Landroid/os/IBinder;I)V"),
        "isInteractive": ("POWER_INTERACTIVE", "()Z"),
        "isDisplayInteractive": ("POWER_DISPLAY", "(I)Z"),
        "isWakeLockLevelSupported": ("POWER_LEVEL", "(I)Z"),
        "isWakeLockLevelSupportedWithDisplayId": ("POWER_LEVEL_DISPLAY", "(II)Z"),
        "isPowerSaveMode": ("POWER_SAVER", "()Z"),
        "isBatterySaverSupported": ("POWER_BATTERY_SAVER", "()Z"),
        "isDeviceIdleMode": ("POWER_IDLE", "()Z"),
        "isLightDeviceIdleMode": ("POWER_LIGHT_IDLE", "()Z"),
        "getPowerSaveModeTrigger": ("POWER_TRIGGER", "()I"),
        "isAmbientDisplayAvailable": ("POWER_AMBIENT", "()Z"),
    },
    "android/os/storage/IStorageManager": {
        "getVolumeList": ("STORAGE_LIST", "(ILjava/lang/String;I)[Landroid/os/storage/StorageVolume;"),
        "getVolumes": ("STORAGE_VOLUMES", "(I)[Landroid/os/storage/VolumeInfo;"),
        "getVolumeRecords": ("STORAGE_RECORDS", "(I)[Landroid/os/storage/VolumeRecord;"),
        "getDisks": ("STORAGE_DISKS", "()[Landroid/os/storage/DiskInfo;"),
        "isCeStorageUnlocked": ("STORAGE_UNLOCKED", "(I)Z"),
        "registerListener": ("STORAGE_REGISTER", "(Landroid/os/storage/IStorageEventListener;)V"),
        "unregisterListener": ("STORAGE_UNREGISTER", "(Landroid/os/storage/IStorageEventListener;)V"),
        "mkdirs": ("STORAGE_MKDIRS", "(Ljava/lang/String;Ljava/lang/String;)V"),
        "fixupAppDir": ("STORAGE_FIXUP", "(Ljava/lang/String;)V"),
    },
    "com/android/internal/app/IBatteryStats": {
        "isCharging": ("BATTERY_CHARGING", "()Z"),
        "computeBatteryTimeRemaining": ("BATTERY_REMAINING", "()J"),
        "computeChargeTimeRemaining": ("BATTERY_CHARGE_TIME", "()J"),
    },
    "android/os/IBatteryPropertiesRegistrar": {
        "getProperty": ("BATTERY_PROPERTY", "(ILandroid/os/BatteryProperty;)I"),
    },
    "android/app/IAlarmManager": {
        "set": ("ALARM_SET", "(Ljava/lang/String;IJJJILandroid/app/PendingIntent;Landroid/app/IAlarmListener;Ljava/lang/String;Landroid/os/WorkSource;Landroid/app/AlarmManager$AlarmClockInfo;)V"),
        "remove": ("ALARM_REMOVE", "(Landroid/app/PendingIntent;Landroid/app/IAlarmListener;)V"),
        "removeAll": ("ALARM_REMOVE_ALL", "(Ljava/lang/String;)V"),
        "getNextAlarmClock": ("ALARM_NEXT", "(I)Landroid/app/AlarmManager$AlarmClockInfo;"),
        "getNextWakeFromIdleTime": ("ALARM_WAKE", "()J"),
        "canScheduleExactAlarms": ("ALARM_CAN_EXACT", "(Ljava/lang/String;)Z"),
        "hasScheduleExactAlarm": ("ALARM_HAS_EXACT", "(Ljava/lang/String;I)Z"),
        "getConfigVersion": ("ALARM_CONFIG", "()I"),
        "setTime": ("ALARM_SET_TIME", "(J)Z"),
        "setTimeZone": ("ALARM_SET_ZONE", "(Ljava/lang/String;)V"),
    },
    "android/app/IAlarmListener": {
        "doAlarm": ("ALARM_FIRE", "(Landroid/app/IAlarmCompleteListener;)V"),
    },
    "android/app/IAlarmCompleteListener": {
        "alarmComplete": ("ALARM_COMPLETE", "(Landroid/os/IBinder;)V"),
    },
    "android/app/INotificationManager": {
        "getNotificationChannels": ("NOTIFY_CHANNELS", "(Ljava/lang/String;Ljava/lang/String;I)Landroid/content/pm/ParceledListSlice;"),
        "getNotificationChannel": ("NOTIFY_CHANNEL", "(Ljava/lang/String;ILjava/lang/String;Ljava/lang/String;)Landroid/app/NotificationChannel;"),
        "createNotificationChannels": ("NOTIFY_CREATE", "(Ljava/lang/String;Landroid/content/pm/ParceledListSlice;)V"),
        "deleteNotificationChannel": ("NOTIFY_DELETE", "(Ljava/lang/String;Ljava/lang/String;)V"),
        "getNotificationChannelGroupsWithoutChannels": ("NOTIFY_GROUPS_EMPTY", "(Ljava/lang/String;)Landroid/content/pm/ParceledListSlice;"),
        "getNotificationChannelGroups": ("NOTIFY_GROUPS", "(Ljava/lang/String;)Landroid/content/pm/ParceledListSlice;"),
        "enqueueNotificationWithTag": ("NOTIFY_POST", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ILandroid/app/Notification;I)V"),
        "enqueueTextToast": ("NOTIFY_TEXT", "(Ljava/lang/String;Landroid/os/IBinder;Ljava/lang/CharSequence;IZILandroid/app/ITransientNotificationCallback;)Z"),
        "enqueueToast": ("NOTIFY_CUSTOM", "(Ljava/lang/String;Landroid/os/IBinder;Landroid/app/ITransientNotification;IZI)Z"),
        "cancelNotificationWithTag": ("NOTIFY_DISMISS", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;II)V"),
        "cancelAllNotifications": ("NOTIFY_DISMISS_ALL", "(Ljava/lang/String;I)V"),
        "getAppActiveNotifications": ("NOTIFY_ACTIVE", "(Ljava/lang/String;I)Landroid/content/pm/ParceledListSlice;"),
        "cancelToast": ("NOTIFY_CANCEL", "(Ljava/lang/String;Landroid/os/IBinder;)V"),
        "areNotificationsEnabled": ("NOTIFY_ENABLED", "(Ljava/lang/String;)Z"),
        "areNotificationsEnabledForPackage": ("NOTIFY_PACKAGE", "(Ljava/lang/String;I)Z"),
        "getPackageImportance": ("NOTIFY_IMPORTANCE", "(Ljava/lang/String;)I"),
        "isPackagePaused": ("NOTIFY_PAUSED", "(Ljava/lang/String;)Z"),
        "areBubblesAllowed": ("NOTIFY_BUBBLES", "(Ljava/lang/String;)Z"),
        "isNotificationPolicyAccessGranted": ("NOTIFY_POLICY", "(Ljava/lang/String;)Z"),
    },
    "android/app/ITransientNotificationCallback": {
        "onToastShown": ("TOAST_SHOWN", "()V"),
        "onToastHidden": ("TOAST_HIDDEN", "()V"),
    },
    "android/content/IClipboard": {
        "setPrimaryClip": ("CLIP_SET", "(Landroid/content/ClipData;Ljava/lang/String;Ljava/lang/String;II)V"),
        "clearPrimaryClip": ("CLIP_CLEAR", "(Ljava/lang/String;Ljava/lang/String;II)V"),
        "getPrimaryClip": ("CLIP_GET", "(Ljava/lang/String;Ljava/lang/String;II)Landroid/content/ClipData;"),
        "getPrimaryClipDescription": ("CLIP_DESCRIPTION", "(Ljava/lang/String;Ljava/lang/String;II)Landroid/content/ClipDescription;"),
        "hasPrimaryClip": ("CLIP_HAS", "(Ljava/lang/String;Ljava/lang/String;II)Z"),
        "hasClipboardText": ("CLIP_TEXT", "(Ljava/lang/String;Ljava/lang/String;II)Z"),
        "addPrimaryClipChangedListener": ("CLIP_ADD", "(Landroid/content/IOnPrimaryClipChangedListener;Ljava/lang/String;Ljava/lang/String;II)V"),
        "removePrimaryClipChangedListener": ("CLIP_REMOVE", "(Landroid/content/IOnPrimaryClipChangedListener;Ljava/lang/String;Ljava/lang/String;II)V"),
    },
    "android/content/IOnPrimaryClipChangedListener": {
        "dispatchPrimaryClipChanged": ("CLIP_CHANGED", "()V"),
    },
    "com/android/internal/app/IAppOpsService": {
        "checkPackage": ("OPS_PACKAGE", "(ILjava/lang/String;)I"),
        "checkOperation": ("OPS_CHECK", "(IILjava/lang/String;)I"),
        "checkOperationRaw": ("OPS_RAW", "(IILjava/lang/String;Ljava/lang/String;)I"),
        "checkOperationForDevice": ("OPS_DEVICE", "(IILjava/lang/String;Ljava/lang/String;I)I"),
        "checkOperationRawForDevice": ("OPS_RAW_DEVICE", "(IILjava/lang/String;Ljava/lang/String;I)I"),
        "checkAudioOperation": ("OPS_AUDIO", "(IIILjava/lang/String;)I"),
        "shouldCollectNotes": ("OPS_COLLECT", "(I)Z"),
        "noteOperation": ("OPS_NOTE", "(IILjava/lang/String;Ljava/lang/String;ZLjava/lang/String;Z)Landroid/app/SyncNotedAppOp;"),
        "noteOperationForDevice": ("OPS_NOTE_DEVICE", "(IILjava/lang/String;Ljava/lang/String;IZLjava/lang/String;Z)Landroid/app/SyncNotedAppOp;"),
    },
    "android/permission/ILegacyPermissionManager": {
        "checkDeviceIdentifierAccess": ("LEGACY_IDENTIFIER", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;II)I"),
        "checkPhoneNumberAccess": ("LEGACY_PHONE", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;II)I"),
    },
    "android/os/IMessenger": {
        "send": ("MESSENGER_SEND", "(Landroid/os/Message;)V"),
    },
    "android/net/IConnectivityManager": {
        "getActiveLinkProperties": ("NET_ACTIVE_LINK", "()Landroid/net/LinkProperties;"),
        "getLinkPropertiesForType": ("NET_TYPE_LINK", "(I)Landroid/net/LinkProperties;"),
        "getNetworkInfoForUid": ("NET_UID_INFO", "(Landroid/net/Network;IZ)Landroid/net/NetworkInfo;"),
        "getEnabledConnectivityManagerFeatures": ("NET_FEATURES", "()J"),
        "getActiveNetwork": ("NET_ACTIVE", "()Landroid/net/Network;"),
        "getActiveNetworkInfo": ("NET_INFO", "()Landroid/net/NetworkInfo;"),
        "getNetworkInfo": ("NET_TYPE_INFO", "(I)Landroid/net/NetworkInfo;"),
        "getNetworkForType": ("NET_TYPE", "(I)Landroid/net/Network;"),
        "getAllNetworkInfo": ("NET_ALL_INFO", "()[Landroid/net/NetworkInfo;"),
        "getAllNetworks": ("NET_ALL", "()[Landroid/net/Network;"),
        "getLinkProperties": ("NET_LINK", "(Landroid/net/Network;)Landroid/net/LinkProperties;"),
        "getNetworkCapabilities": ("NET_CAPABILITIES", "(Landroid/net/Network;Ljava/lang/String;Ljava/lang/String;)Landroid/net/NetworkCapabilities;"),
        "getProxyForNetwork": ("NET_PROXY", "(Landroid/net/Network;)Landroid/net/ProxyInfo;"),
        "getGlobalProxy": ("NET_GLOBAL_PROXY", "()Landroid/net/ProxyInfo;"),
        "isActiveNetworkMetered": ("NET_METERED", "()Z"),
        "isNetworkSupported": ("NET_SUPPORTED", "(I)Z"),
        "getRestrictBackgroundStatusByCaller": ("NET_RESTRICTION", "()I"),
        "requestNetwork": ("NET_REQUEST", "(ILandroid/net/NetworkCapabilities;ILandroid/os/Messenger;ILandroid/os/IBinder;IILjava/lang/String;Ljava/lang/String;I)Landroid/net/NetworkRequest;"),
        "releaseNetworkRequest": ("NET_RELEASE", "(Landroid/net/NetworkRequest;)V"),
    },
    "android/net/INetworkStatsService": {
        "getRateLimitCacheConfig": ("STATS_CONFIG", "()Landroid/net/connectivity/android/net/netstats/TrafficStatsRateLimitCacheConfig;"),
        "getTotalStats": ("STATS_TOTAL", "()Landroid/net/connectivity/android/net/netstats/StatsResult;"),
        "getMobileIfaces": ("STATS_MOBILE", "()[Ljava/lang/String;"),
        "getUidStats": ("STATS_UID", "(I)Landroid/net/connectivity/android/net/netstats/StatsResult;"),
        "getIfaceStats": ("STATS_IFACE", "(Ljava/lang/String;)Landroid/net/connectivity/android/net/netstats/StatsResult;"),
    },
    "android/permission/IPermissionManager": {
        "getPermissionRequestState": ("PERMISSION_REQUEST_STATE", "(Ljava/lang/String;Ljava/lang/String;I)I"),
        "getPermissionInfo": ("PERMISSION_INFO", "(Ljava/lang/String;Ljava/lang/String;I)Landroid/content/pm/PermissionInfo;"),
        "getPermissionFlags": ("PERMISSION_FLAGS", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;I)I"),
        "checkPermission": ("PERMISSION_CHECK", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;I)I"),
        "checkUidPermission": ("PERMISSION_CHECK_UID", "(ILjava/lang/String;I)I"),
        "shouldShowRequestPermissionRationale": ("PERMISSION_RATIONALE", "(Ljava/lang/String;Ljava/lang/String;II)Z"),
        "isPermissionRevokedByPolicy": ("PERMISSION_REVOKED", "(Ljava/lang/String;Ljava/lang/String;II)Z"),
        "getSplitPermissions": ("PERMISSION_SPLITS", "()Ljava/util/List;"),
    },
}.items():
    for method, (constant, signature) in methods.items():
        WANTED[(f"L{interface}$Stub;", "TRANSACTION_" + method)] = constant
        SIGNATURES[(f"L{interface};", method)] = signature


# This interface predates AIDL and carries its own transaction constants.
WANTED[("Landroid/content/IContentProvider;", "CALL_TRANSACTION")] = "PROVIDER_CALL"
SIGNATURES[("Landroid/content/ContentProviderProxy;", "call")] = (
    "(Landroid/content/AttributionSource;Ljava/lang/String;Ljava/lang/String;"
    "Ljava/lang/String;Landroid/os/Bundle;)Landroid/os/Bundle;")


def extract(lines):
    owner = field = None
    codes = {}
    signatures = set()
    owners = {key[0] for key in (*WANTED, *SIGNATURES)}
    for line in lines:
        if line.startswith("Class #"):
            owner = field = None
        if "Class descriptor" in line:
            match = re.search(r"Class descriptor\s+: '([^']+)'", line)
            if match:
                owner, field = match[1], None
        if owner not in owners:
            continue
        match = re.search(r"name\s+: '([^']+)'", line)
        if match:
            field = match[1]
        match = re.search(r"type\s+: '([^']+)'", line)
        if match and (owner, field) in SIGNATURES:
            if match[1] != SIGNATURES[owner, field] or (owner, field) in signatures:
                raise ValueError(f"Unexpected method signature for {owner}.{field}: {match[1]}")
            signatures.add((owner, field))
        match = re.search(r"value\s+: ([0-9]+)\s*$", line)
        if match and (owner, field) in WANTED:
            key = WANTED[owner, field]
            number = int(match[1])
            if key in codes or not 1 <= number <= 0xffffff:
                raise ValueError("Invalid or duplicate AIDL transaction code")
            codes[key] = number
    if set(codes) != set(WANTED.values()) or signatures != set(SIGNATURES):
        raise ValueError("Missing frozen ActivityThread AIDL metadata")
    return codes


def verified_dex(args, provenance, name, digests):
    source = args.runtime / "root" / name.lstrip("/")
    data = source.read_bytes()
    receipt = provenance["files"][name]
    digest = hashlib.sha256(data).hexdigest()
    if len(data) != receipt["size"] or digest != receipt["sha256"]:
        raise SystemExit("Framework changed since verification")
    digests[name] = digest
    with tempfile.TemporaryFile() as errors:
        process = subprocess.Popen([str(args.dexdump), str(source)], stdout=subprocess.PIPE,
                                   stderr=errors, text=True, errors="replace")
        try:
            yield from process.stdout
            if process.wait() != 0:
                raise SystemExit("SDK DEX inspection failed")
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
            process.stdout.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runtime", type=Path, required=True)
    parser.add_argument("--dexdump", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    provenance = json.loads((args.runtime / "art-provenance.json").read_text())
    sources = SERVICE_JARS
    name = sources[0]
    digests = {}
    codes = extract(line for path in sources for line in verified_dex(args, provenance, path, digests))
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text("// Derived from verified Framework DEX; do not hand-edit.\n" +
                           "\n".join(f"#define {key} {value}" for key, value in sorted(codes.items())) + "\n")
    args.output.with_suffix(".json").write_text(json.dumps({"source": name, "sha256": digests[name], "sources": digests,
                                                          "transactions": codes}, indent=2) + "\n")


if __name__ == "__main__":
    main()
