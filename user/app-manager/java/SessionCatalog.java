import android.content.ComponentName;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ActivityInfo;
import android.content.pm.ComponentInfo;
import android.content.pm.ProviderInfo;
import android.content.pm.FeatureInfo;
import android.content.pm.InstallSourceInfo;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.content.pm.PermissionInfo;
import android.content.pm.ResolveInfo;
import android.content.pm.ServiceInfo;
import android.content.pm.Signature;
import android.content.pm.SigningInfo;
import android.content.res.Resources;
import android.content.res.XmlResourceParser;
import android.os.BatteryManager;
import android.os.Environment;
import android.os.Parcel;
import android.os.Parcelable;
import android.os.Process;
import android.os.UserHandle;
import android.os.storage.StorageManager;
import android.os.storage.StorageVolume;

import java.io.File;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.UUID;

/** Read-only installation records. Nothing in the APK selects the device features or grants. */
final class SessionCatalog {
    private static final String ANDROID = "http://schemas.android.com/apk/res/android";
    final List<FeatureInfo> features = new ArrayList<>();
    final String signers;
    boolean networkState, loopback, wakeLock, syncSettings, syncStats;
    private final String tcpAddresses;
    int networkRoutes;
    ProviderInfo contacts;
    int contactGrants, mediaGrants;
    boolean notifications;
    private final Set<String> components;
    private final ActivityRoutes routes;
    private final Signature[] history;
    private final boolean screen;
    private final List<IntentFilter> mainFilters;
    private final Map<String, PermissionInfo> permissions = new LinkedHashMap<>();

    SessionCatalog(PackageInfo pkg, boolean screen, String expected, List<IntentFilter> mainFilters,
                   Set<String> declared, ActivityRoutes routes, boolean temporaryContacts,
                   String tcpAddresses) throws Exception {
        this.tcpAddresses = tcpAddresses;
        this.routes = routes;
        components = declared;
        this.mainFilters = mainFilters;
        this.screen = screen;
        if (screen) {
            for (String name : new String[] {PackageManager.FEATURE_TOUCHSCREEN,
                    PackageManager.FEATURE_FAKETOUCH, PackageManager.FEATURE_SCREEN_PORTRAIT}) {
                FeatureInfo feature = new FeatureInfo();
                feature.name = name;
                features.add(feature);
            }
        }
        if (pkg.signingInfo == null) throw new IllegalStateException("Unsigned APK");
        Signature[] current = pkg.signingInfo.getApkContentsSigners();
        List<String> digests = new ArrayList<>();
        for (Signature signer : current) {
            StringBuilder hash = new StringBuilder();
            for (byte b : digest(signer.toByteArray()))
                hash.append(Integer.toHexString((b & 255) | 256).substring(1));
            digests.add(hash.toString());
        }
        Collections.sort(digests);
        signers = String.join(",", digests);
        if (current.length == 0 || !signers.equals(expected))
            throw new IllegalStateException("Host and Framework APK signer sets disagree");
        // For multiple signers there is no single certificate lineage.
        history = pkg.signingInfo.hasMultipleSigners() ? current : pkg.signingInfo.getSigningCertificateHistory();
        if (history == null || history.length < 1 || history.length > 16)
            throw new IllegalStateException("Unsupported signing history");
        readPermissions(pkg);
        if (tcpAddresses != null && (!screen || !loopback || temporaryContacts))
            throw new IllegalStateException("Network policy requires an authorized screen app");
        if (temporaryContacts) enableContacts(pkg);
    }

    void enableNotifications(PackageInfo pkg) {
        String permission = android.Manifest.permission.POST_NOTIFICATIONS;
        PermissionInfo info = permissions.get(permission);
        int index = pkg.requestedPermissions == null ? -1 : Arrays.asList(pkg.requestedPermissions).indexOf(permission);
        if (!screen || index < 0 || info == null || !"android".equals(info.packageName)
                || info.getProtection() != PermissionInfo.PROTECTION_DANGEROUS)
            throw new IllegalStateException("No local notification permission");
        pkg.requestedPermissionsFlags[index] |= PackageInfo.REQUESTED_PERMISSION_GRANTED;
        notifications = true;
    }

    // Only explicitly imported media snapshots can be visible. The immutable
    // album includes original EXIF. It never grants device location or writes.
    void enableMedia(PackageInfo pkg, int expected, boolean album) {
        if (!screen || tcpAddresses != null || pkg.requestedPermissions == null
                || pkg.applicationInfo.targetSdkVersion < 33 || expected < 1 || expected > (album ? 7 : 3))
            throw new IllegalStateException("Invalid temporary media request");
        String[] names = {android.Manifest.permission.READ_MEDIA_IMAGES,
                          android.Manifest.permission.READ_MEDIA_VIDEO,
                          android.Manifest.permission.ACCESS_MEDIA_LOCATION};
        for (int i = 0; i < (album ? names.length : names.length - 1); i++) {
            int at = Arrays.asList(pkg.requestedPermissions).indexOf(names[i]);
            PermissionInfo info = permissions.get(names[i]);
            if (at < 0 || info == null || !"android".equals(info.packageName)
                    || info.getProtection() != PermissionInfo.PROTECTION_DANGEROUS) continue;
            mediaGrants |= 1 << i;
            pkg.requestedPermissionsFlags[at] |= PackageInfo.REQUESTED_PERMISSION_GRANTED;
        }
        if (mediaGrants != expected) throw new IllegalStateException("Different media permissions");
    }

    // This capability is exclusively for an empty, process-private address
    // book. No host data, account credentials or contact sync are present.
    private void enableContacts(PackageInfo pkg) {
        String[] permissionsForBook = {android.Manifest.permission.READ_CONTACTS,
                android.Manifest.permission.WRITE_CONTACTS, android.Manifest.permission.GET_ACCOUNTS};
        if (!screen || pkg.requestedPermissions == null)
            throw new IllegalStateException("Missing temporary address book request");
        for (int bit = 0; bit < permissionsForBook.length; ++bit) {
            String requested = permissionsForBook[bit];
            int at = Arrays.asList(pkg.requestedPermissions).indexOf(requested);
            PermissionInfo platform = permissions.get(requested);
            if (at < 0 || platform == null || !"android".equals(platform.packageName)
                    || platform.getProtection() != PermissionInfo.PROTECTION_DANGEROUS) continue;
            contactGrants |= 1 << bit;
            pkg.requestedPermissionsFlags[at] |= PackageInfo.REQUESTED_PERMISSION_GRANTED;
        }
        if ((contactGrants & 1) == 0)
            throw new IllegalStateException("READ_CONTACTS not requested from this platform");
        contacts = new ProviderInfo();
        contacts.packageName = pkg.packageName;
        contacts.applicationInfo = pkg.applicationInfo;
        contacts.processName = pkg.applicationInfo.processName;
        contacts.authority = android.provider.ContactsContract.AUTHORITY;
        contacts.name = "org.bndroid.preview.LocalContacts";
        contacts.readPermission = permissionsForBook[0];
        contacts.writePermission = permissionsForBook[1];
        contacts.exported = false;
    }

    private static byte[] digest(byte[] data) throws Exception {
        return MessageDigest.getInstance("SHA-256").digest(data);
    }

    private void readPermissions(PackageInfo pkg) throws Exception {
        Set<String> requested = new HashSet<>();
        if (pkg.requestedPermissions != null) {
            requested.addAll(Arrays.asList(pkg.requestedPermissions));
            for (int flags : pkg.requestedPermissionsFlags)
                if ((flags & PackageInfo.REQUESTED_PERMISSION_GRANTED) != 0)
                    throw new IllegalStateException("Unexpected permission grant");
        }
        // Use the frozen platform's compiled resources, including its real protection bits.
        if (!requested.isEmpty()) {
            try (XmlResourceParser xml = Resources.getSystem().getAssets()
                    .openXmlResourceParser("AndroidManifest.xml")) {
                while (xml.next() != XmlResourceParser.END_DOCUMENT) {
                    if (xml.getEventType() != XmlResourceParser.START_TAG || xml.getDepth() != 2
                            || !"permission".equals(xml.getName())) continue;
                    String name = xml.getAttributeValue(ANDROID, "name");
                    if (!requested.remove(name)) continue;
                    PermissionInfo info = new PermissionInfo();
                    info.name = name;
                    info.packageName = "android";
                    info.group = xml.getAttributeValue(ANDROID, "permissionGroup");
                    info.protectionLevel = xml.getAttributeIntValue(ANDROID, "protectionLevel", 0);
                    info.flags = xml.getAttributeIntValue(ANDROID, "permissionFlags", 0);
                    info.labelRes = xml.getAttributeResourceValue(ANDROID, "label", 0);
                    info.descriptionRes = xml.getAttributeResourceValue(ANDROID, "description", 0);
                    info.icon = xml.getAttributeResourceValue(ANDROID, "icon", 0);
                    permissions.put(name, info);
                }
            }
        }
        // Session-only normal permissions do not grant host device access,
        // external network routes, background execution or synchronization rights.
        if (pkg.requestedPermissions != null) {
            for (int i = 0; i < pkg.requestedPermissions.length; ++i) {
                String name = pkg.requestedPermissions[i];
                PermissionInfo platform = permissions.get(name);
                if (platform == null || platform.getProtection() != PermissionInfo.PROTECTION_NORMAL) continue;
                if (android.Manifest.permission.ACCESS_NETWORK_STATE.equals(name)) networkState = true;
                else if (android.Manifest.permission.INTERNET.equals(name)) loopback = true;
                else if (android.Manifest.permission.WAKE_LOCK.equals(name)) wakeLock = true;
                else if (android.Manifest.permission.READ_SYNC_SETTINGS.equals(name)) syncSettings = true;
                else if (android.Manifest.permission.READ_SYNC_STATS.equals(name)) syncStats = true;
                else continue;
                pkg.requestedPermissionsFlags[i] |= PackageInfo.REQUESTED_PERMISSION_GRANTED;
            }
        }
        if (pkg.permissions != null) {
            for (PermissionInfo info : pkg.permissions) {
                // Local declarations cannot replace platform permission metadata.
                if (pkg.packageName.equals(info.packageName) && info.name.startsWith(pkg.packageName + "."))
                    permissions.putIfAbsent(info.name, info);
            }
        }
        if (permissions.size() > 128) throw new IllegalStateException("Permission catalog too large");
    }

    private static void writeList(Parcel target, List<?> list) throws Exception {
        Parcelable slice = (Parcelable) Class.forName("android.content.pm.ParceledListSlice")
                .getConstructor(List.class).newInstance(list);
        // A ParceledListSlice can otherwise emit a continuation Binder owned by
        // the soon-to-exit parser when the outer parcel has already grown large.
        Parcel body = Parcel.obtain();
        try {
            body.writeTypedObject(slice, 0);
            target.writeInt(body.dataSize());
            target.appendFrom(body, 0, body.dataSize());
        } finally {
            body.recycle();
        }
    }

    private static final int ACTIVITY = 0, SERVICE = 1, RECEIVER = 2, PROVIDER = 3;
    static final int ACTION = 4;

    static void resolution(Parcel data, Intent query, int kind, ComponentInfo component,
                           IntentFilter filter) throws Exception {
        ResolveInfo result = new ResolveInfo();
        if (kind == PROVIDER) result.providerInfo = (ProviderInfo)component;
        else if (kind == SERVICE) result.serviceInfo = (ServiceInfo)component;
        else result.activityInfo = (ActivityInfo)component;
        result.match = IntentFilter.MATCH_CATEGORY_EMPTY + IntentFilter.MATCH_ADJUSTMENT_NORMAL;
        if (filter != null) {
            result.priority = filter.getPriority();
            result.isDefault = filter.hasCategory(Intent.CATEGORY_DEFAULT);
            result.filter = filter;
        }
        data.writeInt(kind);
        data.writeString(component.name);
        data.writeInt(filter == null || result.isDefault ? 1 : 0);
        if (kind == ACTION) TaskStage.queryFilter(data, query);
        else PackageStage.writeItem(data, query);
        if (kind == ACTIVITY || kind == SERVICE || kind == ACTION) PackageStage.writeItem(data, result);
        writeList(data, Collections.singletonList(result));
    }

    // Optional discovery records share a bounded budget. Do not duplicate
    // a large ApplicationInfo for every declaration in a large manifest.
    private static int components(Parcel data, int start, int kind, ComponentInfo[] items,
                                  PackageInfo pkg) throws Exception {
        if (items == null) return 0;
        int count = 0;
        for (ComponentInfo info : items) {
            if (count == 16 || data.dataPosition() - start >= 98304) break;
            if (!info.enabled || !pkg.packageName.equals(info.packageName)
                    || !pkg.applicationInfo.processName.equals(info.processName)
                    || info.applicationInfo.uid != pkg.applicationInfo.uid) continue;
            Parcel sample = Parcel.obtain();
            try {
                Intent query = new Intent().setComponent(new ComponentName(pkg.packageName, info.name));
                resolution(sample, query, kind, info, null);
                if (sample.dataSize() + data.dataPosition() - start > 98304) continue;
                data.appendFrom(sample, 0, sample.dataSize());
                ++count;
            } finally {
                sample.recycle();
            }
        }
        return count;
    }

    private void writeResolutions(Parcel data, PackageInfo pkg, ActivityInfo launcher) throws Exception {
        int at = data.dataPosition();
        data.writeInt(0);
        int count = 0;
        List<ActivityInfo> visible = TaskStage.destinations(pkg.activities, launcher);
        count += routes.write(data, visible);
        if (visible.stream().noneMatch(info -> launcher.name.equals(info.name))) visible.add(launcher);
        for (ActivityInfo activity : visible) {
            Intent query = new Intent().setComponent(new ComponentName(pkg.packageName, activity.name));
            resolution(data, query, ACTIVITY, activity, null);
            ++count;
        }
        // Let Android's IntentFilter perform category and data checks. An
        // explicitly selected MAIN component need not be a launcher icon.
        for (String category : new String[] {Intent.CATEGORY_INFO, Intent.CATEGORY_LAUNCHER}) {
            Intent query = new Intent(Intent.ACTION_MAIN).addCategory(category);
            for (IntentFilter filter : mainFilters) {
                if (filter.match(query.getAction(), null, null, null, query.getCategories(), "bndroid") < 0)
                    continue;
                resolution(data, query, ACTIVITY, launcher, filter);
                resolution(data, new Intent(query).setPackage(pkg.packageName), ACTIVITY, launcher, filter);
                count += 2;
                break;
            }
        }
        int start = data.dataPosition();
        count += components(data, start, PROVIDER, pkg.providers, pkg);
        count += components(data, start, SERVICE, pkg.services, pkg);
        count += components(data, start, RECEIVER, pkg.receivers, pkg);
        int end = data.dataPosition();
        data.setDataPosition(at);
        data.writeInt(count);
        data.setDataPosition(end);
    }

    // Only an explicit component may select a manifest receiver. Do not
    // infer implicit targets from the dynamic action registry or vice versa.
    private void writeReceivers(Parcel data, PackageInfo pkg) throws Exception {
        List<ActivityInfo> eligible = new ArrayList<>();
        if (screen && pkg.receivers != null) {
            for (ActivityInfo receiver : pkg.receivers) {
                if (receiver.enabled && receiver.permission == null
                        && receiver.targetActivity == null && receiver.name != null
                        && receiver.name.length() <= 255 && pkg.packageName.equals(receiver.packageName)
                        && pkg.applicationInfo.processName.equals(receiver.processName)
                        && pkg.applicationInfo.uid == receiver.applicationInfo.uid
                        && (receiver.flags & 0x60000000) == 0) { // system-only or single-user
                    eligible.add(receiver);
                    if (eligible.size() > 64)
                        throw new IllegalStateException("Too many eligible broadcast receivers");
                }
            }
        }
        data.writeInt(eligible.size());
        if (eligible.isEmpty()) return;
        PackageStage.writeItem(data, PackageStage.compatibility(pkg.applicationInfo, PackageStage.configuration()));
        for (ActivityInfo receiver : eligible) {
            data.writeString(receiver.name);
            PackageStage.writeItem(data, receiver);
            Intent target = new Intent().setComponent(new ComponentName(pkg.packageName, receiver.name));
            TaskStage.filter(data, target, false);
        }
    }

    // Metadata visibility does not grant startup rights. Only ordinary
    // services that use this exact app process may receive a lifecycle.
    private void writeLocalServices(Parcel data, PackageInfo pkg) throws Exception {
        List<Integer> local = new ArrayList<>();
        if (screen && pkg.services != null) {
            for (int i = 0; i < pkg.services.length; ++i) {
                ServiceInfo service = pkg.services[i];
                if (service.enabled && service.permission == null
                        && service.name != null && service.name.length() <= 255
                        && pkg.packageName.equals(service.packageName)
                        && pkg.applicationInfo.processName.equals(service.processName)
                        && pkg.applicationInfo.uid == service.applicationInfo.uid
                        && (service.flags & ~ServiceInfo.FLAG_STOP_WITH_TASK) == 0) {
                    local.add(i);
                }
            }
        }
        data.writeInt(local.size());
        if (local.isEmpty()) return;
        PackageStage.writeItem(data, PackageStage.compatibility(pkg.applicationInfo, PackageStage.configuration()));
        for (int index : local) {
            data.writeInt(index);
            Intent intent = new Intent().setComponent(new ComponentName(pkg.packageName, pkg.services[index].name));
            TaskStage.filter(data, intent, false);
        }
    }

    // Use Android's own parcelables for both StorageManager views. Public
    // paths are resolved by the guest kernel and never refer to the host.
    private static void writeDevice(Parcel data) throws Exception {
        File primary = new File("/storage/emulated/0");
        String id = "emulated;0";
        Parcelable storage = StorageVolume.class.getConstructor(String.class, File.class, File.class,
                String.class, boolean.class, boolean.class, boolean.class, boolean.class, boolean.class,
                long.class, UserHandle.class, UUID.class, String.class, String.class)
                .newInstance(id, primary, primary, "Bndroid", true, false, true, false, false, 0L,
                        Process.myUserHandle(), StorageManager.UUID_DEFAULT, null, Environment.MEDIA_MOUNTED);
        PackageStage.writeItem(data, storage);
        Class<?> type = Class.forName("android.os.storage.VolumeInfo");
        Object volume = type.getConstructor(String.class, int.class,
                Class.forName("android.os.storage.DiskInfo"), String.class)
                .newInstance(id, type.getField("TYPE_EMULATED").getInt(null), null, null);
        int flags = type.getField("MOUNT_FLAG_PRIMARY").getInt(null)
                | type.getField("MOUNT_FLAG_VISIBLE_FOR_READ").getInt(null)
                | type.getField("MOUNT_FLAG_VISIBLE_FOR_WRITE").getInt(null);
        type.getField("mountUserId").setInt(volume, 0);
        type.getField("mountFlags").setInt(volume, flags);
        type.getField("state").setInt(volume, type.getField("STATE_MOUNTED").getInt(null));
        type.getField("path").set(volume, primary.getParent());
        type.getField("internalPath").set(volume, primary.getParent());
        PackageStage.writeItem(data, (Parcelable)volume);

        // QEMU has a fixed power source and no battery or fuel gauge.
        Intent battery = new Intent(Intent.ACTION_BATTERY_CHANGED)
                .addFlags(Intent.FLAG_RECEIVER_REGISTERED_ONLY | Intent.FLAG_RECEIVER_REPLACE_PENDING)
                .putExtra(BatteryManager.EXTRA_PRESENT, false)
                .putExtra(BatteryManager.EXTRA_PLUGGED, BatteryManager.BATTERY_PLUGGED_AC)
                .putExtra(BatteryManager.EXTRA_STATUS, BatteryManager.BATTERY_STATUS_UNKNOWN)
                .putExtra(BatteryManager.EXTRA_HEALTH, BatteryManager.BATTERY_HEALTH_UNKNOWN)
                .putExtra(BatteryManager.EXTRA_LEVEL, -1)
                .putExtra(BatteryManager.EXTRA_SCALE, 100);
        PackageStage.writeItem(data, battery);
    }

    // Widget metadata grants no host or broadcast rights. Keep only
    // resource keys declared by a receiver with a default widget resource.
    private void writeWidgetResources(Parcel data, PackageInfo pkg) {
        String base = android.appwidget.AppWidgetManager.META_DATA_APPWIDGET_PROVIDER;
        List<ActivityInfo> providers = new ArrayList<>();
        if (screen && pkg.receivers != null) {
            for (ActivityInfo info : pkg.receivers) {
                if (info.enabled && info.metaData != null && info.metaData.getInt(base, 0) != 0
                        && pkg.packageName.equals(info.packageName) && components.contains(info.name)
                        && info.applicationInfo.uid == pkg.applicationInfo.uid)
                    providers.add(info);
            }
        }
        if (providers.size() > 64) throw new IllegalStateException("Too many widget providers");
        data.writeInt(providers.size());
        for (ActivityInfo info : providers) {
            data.writeString(info.name);
            List<String> keys = new ArrayList<>();
            keys.add(base);
            int resourceType = info.metaData.getInt(base) >>> 16;
            for (String key : info.metaData.keySet()) {
                // Use only nonzero resources with the default package/type.
                if (key == null || key.isEmpty() || key.length() > 127 || key.equals(base)) continue;
                Object item = info.metaData.get(key);
                if (item instanceof Integer && resourceType != 0 && ((Integer) item >>> 16) == resourceType)
                    keys.add(key);
            }
            if (keys.size() > 32) throw new IllegalStateException("Too many widget metadata keys");
            data.writeStringList(keys);
        }
    }

    void write(Parcel data, PackageInfo pkg, ActivityInfo launcher, List<Integer> boundaries) throws Exception {
        writeDevice(data);
        // The manager inserts one validated String8 in place of the null
        // action. Keep separate Android encodings for implicit and self.
        TaskStage.filter(data, new Intent(), true);
        TaskStage.filter(data, new Intent().setPackage(pkg.packageName), false);
        android.os.Bundle accounts = new android.os.Bundle();
        accounts.putParcelableArray(android.accounts.AccountManager.KEY_ACCOUNTS, new android.accounts.Account[0]);
        PackageStage.writeItem(data, accounts);
        data.writeInt(syncSettings ? 1 : 0);
        data.writeInt(syncStats ? 1 : 0);
        data.writeInt(loopback ? 1 : 0);
        data.writeInt(notifications ? 1 : 0);
        data.writeInt(mediaGrants);
        data.writeInt(contactGrants);
        if (contacts != null) PackageStage.writeItem(data, contacts);
        data.writeInt(components.size());
        for (String name : components) data.writeString(name);
        writeWidgetResources(data, pkg);
        data.writeInt(wakeLock ? 1 : 0);
        if (pkg.services != null && pkg.services.length > 64)
            throw new IllegalStateException("Too many declared services");
        data.writeInt(pkg.services == null ? 0 : pkg.services.length);
        if (pkg.services != null) {
            for (android.content.pm.ServiceInfo service : pkg.services) {
                data.writeString(service.name);
                PackageStage.writeItem(data, service);
            }
        }
        boundaries.add(data.dataPosition());
        writeLocalServices(data, pkg);
        writeReceivers(data, pkg);
        data.writeInt(networkState ? 1 : 0);
        if (networkState) networkRoutes = NetworkStage.write(data, tcpAddresses);
        boundaries.add(data.dataPosition());
        writeResolutions(data, pkg, launcher);
        boundaries.add(data.dataPosition());
        writeList(data, Collections.singletonList(pkg));
        boundaries.add(data.dataPosition());
        writeList(data, Collections.singletonList(pkg.applicationInfo));
        InstallSourceInfo origin = InstallSourceInfo.class.getConstructor(String.class, SigningInfo.class,
                String.class, String.class).newInstance(null, null, null, null);
        PackageStage.writeItem(data, origin);
        writeList(data, features);
        data.writeInt(features.size());
        for (FeatureInfo feature : features) {
            data.writeString(feature.name);
            data.writeInt(feature.version);
        }
        data.writeInt(history.length);
        for (Signature signature : history) {
            byte[] cert = signature.toByteArray();
            data.writeByteArray(cert);
            data.writeByteArray(digest(cert));
        }
        data.writeInt(permissions.size());
        for (PermissionInfo permission : permissions.values()) {
            data.writeString(permission.name);
            PackageStage.writeItem(data, permission);
        }
    }
}
