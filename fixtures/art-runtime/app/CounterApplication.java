package org.bndroid.counter;

import android.app.Application;
import android.app.AppOpsManager;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.ComponentName;
import android.content.pm.ApplicationInfo;
import android.content.pm.FeatureInfo;
import android.content.pm.PackageInfo;
import android.content.pm.PermissionInfo;
import android.content.pm.ResolveInfo;
import android.content.pm.Signature;
import android.content.pm.PackageManager;
import android.content.pm.ProviderInfo;
import android.database.Cursor;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.TrafficStats;
import android.os.Handler;
import android.os.Looper;
import android.os.Process;
import android.util.Log;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.RandomAccessFile;
import java.nio.MappedByteBuffer;
import java.nio.channels.FileChannel;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.Arrays;
import java.util.HashSet;
import java.util.Locale;

/** A plain APK, built and signed separately from the system package parser. */
public final class CounterApplication extends Application {
    private void verifyIdentity(PackageInfo pkg) throws PackageManager.NameNotFoundException {
        PackageManager pm = getPackageManager();
        String name = pkg.packageName;
        int uid = Process.myUid();
        if (!name.equals(pm.getNameForUid(uid)) || pm.getNameForUid(uid + 1) != null
                || !Arrays.equals(new String[] {name}, pm.getPackagesForUid(uid))
                || pm.getPackageUid(name, 0) != uid || pm.getPackageGids(name).length != 0
                || pm.getApplicationEnabledSetting(name) != PackageManager.COMPONENT_ENABLED_STATE_DEFAULT
                || pm.getInstallSourceInfo(name).getInstallingPackageName() != null
                || pm.getInstallerPackageName(name) != null)
            throw new IllegalStateException("Unexpected installation identity");
        if (pm.getInstalledPackages(0).size() != 1 || pm.getInstalledApplications(0).size() != 1
                || !name.equals(pm.getInstalledPackages(0).get(0).packageName)
                || pm.getInstalledApplications(0).get(0).uid != uid)
            throw new IllegalStateException("Unexpected package visibility");

        Signature[] signers = pkg.signingInfo.getApkContentsSigners();
        if (signers.length != 1 || !Arrays.equals(signers, pkg.signatures))
            throw new IllegalStateException("Unexpected signing history");
        byte[] cert = signers[0].toByteArray();
        byte[] hash;
        try {
            hash = MessageDigest.getInstance("SHA-256").digest(cert);
        } catch (NoSuchAlgorithmException failure) {
            throw new IllegalStateException(failure);
        }
        if (pm.checkSignatures(name, name) != PackageManager.SIGNATURE_MATCH
                || pm.checkSignatures(uid, uid) != PackageManager.SIGNATURE_MATCH
                || pm.checkSignatures(name, name + ".other") != PackageManager.SIGNATURE_UNKNOWN_PACKAGE
                || !pm.hasSigningCertificate(name, cert, PackageManager.CERT_INPUT_RAW_X509)
                || !pm.hasSigningCertificate(uid, hash, PackageManager.CERT_INPUT_SHA256)
                || pm.hasSigningCertificate(uid + 1, hash, PackageManager.CERT_INPUT_SHA256))
            throw new IllegalStateException("Unexpected certificate match");
        hash[0] ^= 1;
        if (pm.hasSigningCertificate(name, hash, PackageManager.CERT_INPUT_SHA256))
            throw new IllegalStateException("Accepted a different signer");
    }

    private void verifyResolver() {
        PackageManager pm = getPackageManager();
        String name = getPackageName();
        Intent launch = pm.getLaunchIntentForPackage(name);
        Intent main = new Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER);
        Intent child = new Intent(this, DetailsActivity.class);
        ResolveInfo result = pm.resolveActivity(child, PackageManager.MATCH_DEFAULT_ONLY);
        if (launch == null || !new ComponentName(this, MainActivity.class).equals(launch.getComponent())
                || pm.getLaunchIntentForPackage(name + ".other") != null
                || pm.queryIntentActivities(main, 0).size() != 1
                || !pm.queryIntentActivities(main, PackageManager.MATCH_DEFAULT_ONLY).isEmpty()
                || result == null || !DetailsActivity.class.getName().equals(result.activityInfo.name)
                || pm.resolveActivity(new Intent(Intent.ACTION_VIEW), 0) != null)
            throw new IllegalStateException("Unexpected Activity resolution");
        Intent route = new Intent(StepActivity.ACTION).setPackage(name);
        int flags = PackageManager.MATCH_DEFAULT_ONLY | PackageManager.GET_RESOLVED_FILTER;
        ResolveInfo match = pm.resolveActivity(new Intent(route).putExtra("count", 7), flags);
        java.util.List<ResolveInfo> options = pm.queryIntentActivities(route, flags);
        // Android 16 does not parcel ResolveInfo.isDefault. Check the actual
        // filter returned with GET_RESOLVED_FILTER for both query methods.
        if (match == null || !StepActivity.class.getName().equals(match.activityInfo.name)
                || match.filter == null || !match.filter.hasAction(StepActivity.ACTION)
                || !match.filter.hasCategory(Intent.CATEGORY_DEFAULT)
                || options.size() != 1 || !match.activityInfo.name.equals(options.get(0).activityInfo.name)
                || options.get(0).filter == null || !options.get(0).filter.hasCategory(Intent.CATEGORY_DEFAULT))
            throw new IllegalStateException("Missing default step filter");
        if (pm.resolveActivity(new Intent(StepActivity.ACTION), 0) != null
                || pm.resolveActivity(new Intent(route).setPackage(name + ".other"), 0) != null
                || pm.resolveActivity(new Intent(route).addCategory(Intent.CATEGORY_BROWSABLE), 0) != null
                || pm.resolveActivity(new Intent(route).setData(android.net.Uri.parse("bndroid:other")), 0) != null
                || pm.resolveActivity(new Intent(name + ".NO_DEFAULT").setPackage(name), flags) != null
                || pm.resolveActivity(new Intent(name + ".DATA_ONLY").setPackage(name), flags) != null
                || pm.resolveActivity(new Intent(name + ".AMBIGUOUS").setPackage(name), flags) != null
                || pm.resolveService(route, flags) != null)
            throw new IllegalStateException("Unexpected Activity match for a rejected query");
        Log.i("bndroid-counter", "COUNTER_ROUTE_QUERY matched=1 rejected=8");
        Intent service = new Intent(this, CountService.class);
        Intent receiver = new Intent(this, ReminderReceiver.class);
        Intent provider = new Intent(this, StartupProvider.class);
        ResolveInfo resolved = pm.resolveService(service, PackageManager.MATCH_DEFAULT_ONLY);
        java.util.List<ResolveInfo> services = pm.queryIntentServices(service, 0);
        java.util.List<ResolveInfo> receivers = pm.queryBroadcastReceivers(receiver, 0);
        java.util.List<ResolveInfo> providers = pm.queryIntentContentProviders(provider, 0);
        if (resolved == null || !CountService.class.getName().equals(resolved.serviceInfo.name)
                || services.size() != 1 || !resolved.serviceInfo.name.equals(services.get(0).serviceInfo.name)
                || receivers.size() != 1 || !ReminderReceiver.class.getName().equals(receivers.get(0).activityInfo.name)
                || providers.size() != 1 || !StartupProvider.AUTHORITY.equals(providers.get(0).providerInfo.authority)
                || pm.resolveService(child, 0) != null || !pm.queryIntentActivities(service, 0).isEmpty()
                || !pm.queryBroadcastReceivers(provider, 0).isEmpty()
                || !pm.queryIntentContentProviders(receiver, 0).isEmpty()
                || !pm.queryIntentContentProviders(new Intent("org.bndroid.other"), 0).isEmpty())
            throw new IllegalStateException("Unexpected component resolution");
    }

    private int verifyPolicy(PackageInfo pkg) throws PackageManager.NameNotFoundException {
        String camera = android.Manifest.permission.CAMERA;
        PackageManager pm = getPackageManager();
        int at = Arrays.asList(pkg.requestedPermissions).indexOf(camera);
        PermissionInfo info = pm.getPermissionInfo(camera, 0);
        if (at < 0 || (pkg.requestedPermissionsFlags[at] & PackageInfo.REQUESTED_PERMISSION_GRANTED) != 0
                || !camera.equals(info.name) || !"android".equals(info.packageName)
                || info.getProtection() != PermissionInfo.PROTECTION_DANGEROUS
                || pm.checkPermission(camera, pkg.packageName) != PackageManager.PERMISSION_DENIED
                || checkSelfPermission(camera) != PackageManager.PERMISSION_DENIED
                || pm.isPermissionRevokedByPolicy(camera, pkg.packageName))
            throw new IllegalStateException("Unexpected permission state");
        try {
            pm.getPermissionInfo(pkg.packageName + ".unknown", 0);
            throw new IllegalStateException("Unexpected permission record");
        } catch (PackageManager.NameNotFoundException expected) {
            // No manifest or platform declaration.
        }
        HashSet<String> known = new HashSet<>();
        for (FeatureInfo feature : pm.getSystemAvailableFeatures()) {
            if (!known.add(feature.name) || !pm.hasSystemFeature(feature.name, feature.version)
                    || pm.hasSystemFeature(feature.name, feature.version + 1))
                throw new IllegalStateException("Inconsistent device feature " + feature.name);
        }
        if (pm.hasSystemFeature(PackageManager.FEATURE_CAMERA) || pm.hasSystemFeature("unknown.feature")
                || (!known.isEmpty() && !known.equals(new HashSet<>(Arrays.asList(
                        PackageManager.FEATURE_TOUCHSCREEN, PackageManager.FEATURE_FAKETOUCH,
                        PackageManager.FEATURE_SCREEN_PORTRAIT)))))
            throw new IllegalStateException("Unexpected device capabilities");
        return known.size();
    }

    private void verifyOfflineServices(PackageInfo pkg) {
        int uid = Process.myUid();
        String name = pkg.packageName;
        AppOpsManager ops = getSystemService(AppOpsManager.class);
        ops.checkPackage(uid, name);
        try {
            ops.checkPackage(uid, name + ".other");
            throw new IllegalStateException("AppOps accepted another package");
        } catch (SecurityException expected) {
            // The identity check and operation check are separate.
        }
        if (ops.unsafeCheckOpNoThrow(AppOpsManager.OPSTR_CAMERA, uid, name) != AppOpsManager.MODE_IGNORED
                || ops.noteOpNoThrow(AppOpsManager.OPSTR_CAMERA, uid, name, null, null)
                   != AppOpsManager.MODE_IGNORED)
            throw new IllegalStateException("Unexpected operation access");
        String access = android.Manifest.permission.ACCESS_NETWORK_STATE;
        int at = Arrays.asList(pkg.requestedPermissions).indexOf(access);
        String internet = android.Manifest.permission.INTERNET;
        int inet = Arrays.asList(pkg.requestedPermissions).indexOf(internet);
        if (at < 0 || (pkg.requestedPermissionsFlags[at] & PackageInfo.REQUESTED_PERMISSION_GRANTED) == 0
                || checkSelfPermission(access) != PackageManager.PERMISSION_GRANTED
                || getPackageManager().checkPermission(access, name) != PackageManager.PERMISSION_GRANTED
                || getPackageManager().checkPermission(access, name + ".other") != PackageManager.PERMISSION_DENIED
                || inet < 0 || (pkg.requestedPermissionsFlags[inet] & PackageInfo.REQUESTED_PERMISSION_GRANTED) == 0
                || checkSelfPermission(internet) != PackageManager.PERMISSION_GRANTED
                || getPackageManager().checkPermission(internet, name) != PackageManager.PERMISSION_GRANTED
                || getPackageManager().checkPermission(internet, name + ".other") != PackageManager.PERMISSION_DENIED)
            throw new IllegalStateException("Unexpected network permission boundary");

        ConnectivityManager cm = getSystemService(ConnectivityManager.class);
        if (cm.getActiveNetwork() != null || cm.getActiveNetworkInfo() != null
                || cm.getAllNetworks().length != 0 || cm.getAllNetworkInfo().length != 0
                || cm.getNetworkCapabilities(null) != null || cm.getLinkProperties(null) != null
                || cm.getDefaultProxy() != null || !cm.isActiveNetworkMetered()
                || cm.getRestrictBackgroundStatus() != ConnectivityManager.RESTRICT_BACKGROUND_STATUS_DISABLED)
            throw new IllegalStateException("Expected an offline network");
        if (TrafficStats.getTotalRxBytes() != 0 || TrafficStats.getTotalTxBytes() != 0
                || TrafficStats.getUidRxBytes(uid) != 0 || TrafficStats.getUidTxPackets(uid) != 0)
            throw new IllegalStateException("Unexpected network traffic");
        Handler main = new Handler(getMainLooper());
        ConnectivityManager.NetworkCallback callback = new ConnectivityManager.NetworkCallback() {
            @Override public void onAvailable(Network network) {
                throw new IllegalStateException("Unexpected active network");
            }
        };
        // A released slot must be usable again with a fresh request identity.
        for (int i = 0; i < 2; ++i) {
            cm.registerDefaultNetworkCallback(callback, main);
            cm.unregisterNetworkCallback(callback);
        }
    }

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

    private void verifyPrivateMapping() throws IOException {
        File path = new File(getFilesDir(), "history.bin");
        MappedByteBuffer edit, comparison;
        try (RandomAccessFile file = new RandomAccessFile(path, "rw")) {
            file.setLength(8192);
            file.seek(4095);
            file.write(new byte[] {23, 42});
            FileChannel channel = file.getChannel();
            // An unaligned view straddles a hardware page. The first store
            // must detach exactly one page from the writer and second view.
            edit = channel.map(FileChannel.MapMode.PRIVATE, 4093, 6);
            comparison = channel.map(FileChannel.MapMode.PRIVATE, 4095, 2);
            if (edit.get(2) != 23 || edit.get(3) != 42 || comparison.get(0) != 23)
                throw new IOException("Missing private file contents");
            edit.put(2, (byte) 73);
            file.seek(4095);
            file.write(new byte[] {24, 43});
            if (edit.get(2) != 73 || edit.get(3) != 43 || comparison.get(0) != 24 || comparison.get(1) != 43)
                throw new IOException("Private pages were not detached independently");
            edit.force();
            file.seek(4095);
            if (file.read() != 24 || file.read() != 43)
                throw new IOException("Private edit changed the original");
        }
        if (!path.delete()) throw new IOException("Cannot unlink mapped file");
        comparison.put(1, (byte) 55);
        if (edit.get(3) != 43 || edit.get(2) != 73 || comparison.get(1) != 55)
            throw new IOException("File mapping lost after close and unlink");
        Log.i("bndroid-counter", "COUNTER_PRIVATE_MAP_OK views=2 unaligned=1 isolated=1 force=1 unlinked=1");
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
            PackageInfo pkg = getPackageManager().getPackageInfo(name, PackageManager.GET_ACTIVITIES
                    | PackageManager.GET_PERMISSIONS | PackageManager.GET_SIGNATURES
                    | PackageManager.GET_SIGNING_CERTIFICATES);
            ApplicationInfo info = pkg.applicationInfo;
            String language = getResources().getConfiguration().getLocales().get(0).getLanguage();
            String expectedLabel = "en".equals(language) ? "Counter" : "ja".equals(language)
                    ? "カウンター" : "ko".equals(language) ? "카운터" : "计数器";
            if (!getString(R.string.app_name).equals("Bndroid Counter")
                    || !getString(R.string.label).equals(expectedLabel)
                    || !name.equals("org.bndroid.counter") || pkg.getLongVersionCode() != BuildConfig.VERSION_CODE
                    || info.uid != Process.myUid() || !getPackageCodePath().equals(info.sourceDir)
                    || getClassLoader() != getClass().getClassLoader()
                    || pkg.activities == null || pkg.activities.length != 4
                    || !getPackageManager().getActivityInfo(new ComponentName(this, MainActivity.class), 0).exported
                    || Looper.getMainLooper() != Looper.myLooper()) {
                throw new IllegalStateException("Unexpected application context");
            }
            verifyIdentity(pkg);
            verifyResolver();
            verifyOfflineServices(pkg);
            int features = verifyPolicy(pkg);
            verifyProvider();
            verifyFiles();
            verifyPrivateMapping();
            verifyPreferences();
            CounterMath.initialize(info.nativeLibraryDir, getAssets(), getFilesDir());
            if (BuildConfig.SPLIT) {
                String[] names = {"config.arm64_v8a", "config.en", "config.xhdpi"};
                if (!Arrays.equals(pkg.splitNames, names) || !Arrays.equals(info.splitNames, names)
                        || info.splitSourceDirs.length != names.length
                        || !Arrays.equals(info.splitSourceDirs, info.splitPublicSourceDirs)
                        || !getString(R.string.density_probe).equals("xhdpi"))
                    throw new IllegalStateException("Missing installed configurations");
                android.content.res.Configuration en = new android.content.res.Configuration();
                en.setLocale(Locale.US);
                if (!"Counter".equals(createConfigurationContext(en).getString(R.string.label)))
                    throw new IllegalStateException("Missing English resources");
                Log.i("bndroid-counter", "COUNTER_SPLIT_OK configs=3 language=1 density=1 native=1");
            }
            Log.i("bndroid-counter", "COUNTER_APPLICATION_OK package=" + name
                    + " pid=" + Process.myPid() + " uid=" + Process.myUid()
                    + " resources=1 package_info=1 class_loader=1 main_looper=1 private_files=1 preferences=1 provider_query=1"
                    + " identity=1 signatures=1 resolver=1 components=1 camera_denied=1 features=" + features
                    + " ops=1 network_state=1 offline=1 traffic=1 callbacks=2");
        } catch (PackageManager.NameNotFoundException | IOException error) {
            throw new IllegalStateException(error);
        }
    }
}
