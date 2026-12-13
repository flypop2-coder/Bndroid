import android.content.ComponentName;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ActivityInfo;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.content.pm.ProviderInfo;
import android.content.res.Configuration;
import android.os.Binder;
import android.os.Build;
import android.os.Bundle;
import android.os.IBinder;
import android.os.Parcel;
import android.os.Parcelable;
import android.os.Process;
import android.os.flagging.AconfigPackage;
import android.system.Os;
import android.util.Log;

import java.io.BufferedReader;
import java.io.File;
import java.io.FileDescriptor;
import java.io.FileInputStream;
import java.io.InputStreamReader;
import java.lang.reflect.Method;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collection;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Properties;

/**
 * Short-lived package parser. Only this platform process sees the staging DEX.
 * The app starts in another VM, with the APK as its only application code.
 */
public final class PackageStage {
    private static final String TAG = "bndroid-package";
    private static Locale sessionLocale;
    private static String splitProof = "";
    static final String CONTROL = "org.bndroid.core.IApplicationControl";

    private static void require(boolean condition, String problem) {
        if (!condition) throw new IllegalStateException(problem);
    }

    static String sha256(File apk) throws Exception {
        MessageDigest digest = MessageDigest.getInstance("SHA-256");
        try (FileInputStream input = new FileInputStream(apk)) {
            byte[] buffer = new byte[32768];
            int n;
            while ((n = input.read(buffer)) != -1) digest.update(buffer, 0, n);
        }
        return hex(digest.digest());
    }

    private static String hex(byte[] hash) {
        StringBuilder result = new StringBuilder();
        for (byte b : hash) result.append(Integer.toHexString((b & 255) | 256).substring(1));
        return result.toString();
    }

    // Directory parsing sorts by the split name inside each binary manifest.
    // Match it against the host receipt and never use names as file paths.
    private static void installSplits(Object parsed, ApplicationInfo app, File base,
                                      Properties spec, int count) throws Exception {
        Class<?> type = parsed.getClass();
        String[] paths = (String[])type.getField("splitCodePaths").get(parsed);
        int[] flags = (int[])type.getField("splitFlags").get(parsed);
        require(base.getPath().equals(type.getField("baseCodePath").get(parsed))
                && app.splitNames != null && app.splitNames.length == count
                && flags != null && flags.length == count && paths != null && paths.length == count,
                "unexpected cluster layout");
        StringBuilder receipt = new StringBuilder(spec.getProperty("sha256")).append('\n');
        splitProof = SplitStage.verify(base.getParentFile(), app, paths, flags, spec, receipt);
        String digest = hex(MessageDigest.getInstance("SHA-256").digest(receipt.toString().getBytes("US-ASCII")));
        require(digest.equals(spec.getProperty("install_sha256")), "package set digest mismatch");
        app.splitSourceDirs = paths.clone();
        app.splitPublicSourceDirs = paths.clone();
    }

    private static Intent entryIntent(Properties spec) throws Exception {
        if (!spec.containsKey("entry_wire")) {
            require(!spec.containsKey("entry_sha256"), "missing entry payload");
            return null;
        }
        String encoded = spec.getProperty("entry_wire");
        require(spec.containsKey("screen") && !spec.containsKey("explicit_main")
                && encoded.length() <= 11000, "bad entry mode");
        byte[] raw = android.util.Base64.decode(encoded, android.util.Base64.NO_WRAP);
        require(raw.length <= 8192 && hex(MessageDigest.getInstance("SHA-256").digest(raw))
                .equals(spec.getProperty("entry_sha256")), "entry payload mismatch");
        String[] fields = new String(raw, java.nio.charset.StandardCharsets.UTF_8).split("\0", -1);
        require(fields.length == 3 && !fields[2].isEmpty(), "invalid entry fields");
        String type = fields[1], value = fields[2];
        if (fields[0].equals("view")) {
            android.net.Uri uri = android.net.Uri.parse(value);
            String scheme = uri.getScheme();
            require(scheme != null && scheme.matches("[a-z][a-z0-9+.-]*")
                    && !Arrays.asList("file", "intent", "javascript", "data", "android.resource").contains(scheme)
                    && uri.getUserInfo() == null && (type.isEmpty() || type.matches(
                        "[a-z0-9][a-z0-9!#$&^_.+-]{0,62}/[a-z0-9][a-z0-9!#$&^_.+-]{0,62}")), "invalid URI");
            return new Intent(Intent.ACTION_VIEW).setDataAndType(uri, type.isEmpty() ? null : type);
        }
        require(type.isEmpty(), "unexpected MIME type");
        if (fields[0].equals("send"))
            return new Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, value);
        require(fields[0].equals("search"), "unknown launch action");
        return new Intent(Intent.ACTION_SEARCH).putExtra(android.app.SearchManager.QUERY, value);
    }

    private static PackageInfo parse(Properties spec, File apk, List<IntentFilter> mainFilters,
                                     java.util.Set<String> components, ActivityRoutes routes, Intent entry) throws Exception {
        Class<?> parser = Class.forName("android.content.pm.PackageParser");
        int count = Integer.parseInt(spec.getProperty("split_count", "0"));
        require(count >= 0 && count <= 16, "split count");
        Object parsed = parser.getMethod(count == 0 ? "parseMonolithicPackage" : "parsePackage",
                        File.class, int.class)
                .invoke(parser.getConstructor().newInstance(), count == 0 ? apk : apk.getParentFile(), 0);
        Class<?> type = parsed.getClass();
        String name = spec.getProperty("package");
        String launcher = spec.getProperty("launcher");
        ApplicationInfo app = (ApplicationInfo) type.getField("applicationInfo").get(parsed);
        require(name.equals(type.getField("packageName").get(parsed)) && name.equals(app.packageName)
                && app.targetSdkVersion == Integer.parseInt(spec.getProperty("target"))
                && app.enabled && (app.flags & ApplicationInfo.FLAG_HAS_CODE) != 0, "manifest identity");
        // The legacy manifest parser leaves defaults unset. Install them
        // explicitly just as an installed package record would.
        if (app.processName == null) app.processName = name;
        require(name.equals(app.processName), "unsupported global process " + app.processName);
        // Include disabled declarations in the component settings directory.
        // This creates no execution template or capability for those entries.
        for (String kind : new String[] {"activities", "receivers", "services", "providers"}) {
            for (Object value : (List<?>) type.getField(kind).get(parsed)) {
                android.content.pm.ComponentInfo info = (android.content.pm.ComponentInfo)
                        value.getClass().getField("info").get(value);
                require(name.equals(info.packageName) && info.name != null && !info.name.isEmpty()
                        && info.name.length() <= 255, "invalid component owner or class");
                if (info.processName == null) info.processName = app.processName;
                components.add(info.name);
                require(components.size() <= 512, "too many component declarations");
            }
        }
        boolean explicitMain = Boolean.parseBoolean(spec.getProperty("explicit_main"));
        boolean launchable = false;
        int receive = 0;
        Class<?> component = Class.forName("android.content.pm.PackageParser$Component");
        for (Object activity : (List<?>) type.getField("activities").get(parsed)) {
            ActivityInfo info = (ActivityInfo) activity.getClass().getField("info").get(activity);
            for (Object item : (List<?>) component.getField("intents").get(activity)) {
                IntentFilter filter = (IntentFilter) item;
                routes.collect(info, filter);
                if (!launcher.equals(info.name) || !info.enabled || !info.exported
                        || info.permission != null || !name.equals(info.processName)) continue;
                if (spec.containsKey("peer") && info.targetActivity == null
                        && (info.launchMode == ActivityInfo.LAUNCH_MULTIPLE
                            || info.launchMode == ActivityInfo.LAUNCH_SINGLE_TOP)
                        && filter.hasCategory(Intent.CATEGORY_DEFAULT)) {
                    for (int i = 0; i < TaskStage.SHARE_TYPES.length; ++i)
                        if (filter.match(Intent.ACTION_SEND, TaskStage.SHARE_TYPES[i],
                                null, null, null, TAG) >= 0) receive |= 1 << i;
                }
                if (entry != null && filter.hasCategory(Intent.CATEGORY_DEFAULT)
                        && filter.match(entry.getAction(), entry.getType(), entry.getScheme(),
                            entry.getData(), entry.getCategories(), TAG) >= 0)
                    launchable = true;
                if (filter.hasAction(Intent.ACTION_MAIN)) {
                    if (entry == null && (explicitMain || filter.hasCategory(Intent.CATEGORY_LAUNCHER)))
                        launchable = true;
                    mainFilters.add(new IntentFilter(filter));
                }
            }
        }
        spec.setProperty("receive_types", Integer.toString(receive));
        require(launchable, "no enabled, public, permission-free activity matches the requested intent");

        app.uid = Integer.parseInt(spec.getProperty("uid"));
        app.flags |= ApplicationInfo.FLAG_INSTALLED;
        app.nativeLibraryDir = apk.getParent() + "/lib/arm64";
        if (Boolean.parseBoolean(spec.getProperty("native")))
            ApplicationInfo.class.getField("primaryCpuAbi").set(app, "arm64-v8a");
        for (String method : new String[] {"setCodePath", "setResourcePath"})
            ApplicationInfo.class.getMethod(method, String.class).invoke(app, apk.getParent());
        for (String method : new String[] {"setBaseCodePath", "setBaseResourcePath"})
            ApplicationInfo.class.getMethod(method, String.class).invoke(app, apk.getPath());
        if (count > 0) installSplits(parsed, app, apk, spec, count);
        ApplicationInfo.class.getMethod("initForUser", int.class).invoke(app, 0);
        // PackageParser expects the direct-boot match flags normally supplied
        // by the system package service. User 0 starts unlocked here.
        // The original verifier checks base.apk and each split, including signer equality.
        parser.getMethod("collectCertificates", type, boolean.class).invoke(null, parsed, false);
        int flags = PackageManager.GET_SIGNING_CERTIFICATES | PackageManager.GET_SIGNATURES
                | PackageManager.MATCH_DIRECT_BOOT_AWARE | PackageManager.MATCH_DIRECT_BOOT_UNAWARE
                | PackageManager.GET_ACTIVITIES | PackageManager.GET_META_DATA | PackageManager.GET_PROVIDERS
                | PackageManager.GET_PERMISSIONS | PackageManager.GET_SERVICES | PackageManager.GET_RECEIVERS;
        PackageInfo pkg = (PackageInfo) parser.getMethod("generatePackageInfo", type,
                Class.forName("android.apex.ApexInfo"), int.class).invoke(null, parsed, null, flags);
        require(pkg != null && pkg.getLongVersionCode() == Long.parseLong(spec.getProperty("version"))
                && pkg.applicationInfo.uid == app.uid && apk.getPath().equals(pkg.applicationInfo.sourceDir)
                && pkg.applicationInfo.dataDir != null, "installed package metadata");
        if (count > 0) {
            require(Arrays.equals(app.splitNames, pkg.splitNames)
                    && Arrays.equals(app.splitSourceDirs, pkg.applicationInfo.splitSourceDirs)
                    && Arrays.equals(app.splitPublicSourceDirs, pkg.applicationInfo.splitPublicSourceDirs),
                    "incomplete installed splits");
        }
        // The legacy generator drops implicitPermissions. Preserve the
        // parser's decisions, including chained splits and explicit overrides.
        if (pkg.requestedPermissions != null) {
            HashSet<?> implicit = new HashSet<>((List<?>) type.getField("implicitPermissions").get(parsed));
            for (int i = 0; i < pkg.requestedPermissions.length; ++i) {
                if (implicit.contains(pkg.requestedPermissions[i]))
                    pkg.requestedPermissionsFlags[i] |= PackageInfo.REQUESTED_PERMISSION_IMPLICIT;
            }
        }
        SplitStage.checkComponents(pkg, spec);
        require(pkg.activities != null, "no installed launchable activities for user 0");
        return pkg;
    }

    // The unlocked user has one process. Default process providers start in
    // descending initOrder, with manifest order preserved for equal priorities.
    private static List<ProviderInfo> localProviders(PackageInfo pkg) {
        List<ProviderInfo> result = new ArrayList<>();
        if (pkg.providers == null) return result;
        HashSet<String> components = new HashSet<>();
        HashSet<String> authorities = new HashSet<>();
        authorities.add("settings");
        for (ProviderInfo info : pkg.providers) {
            if (!info.enabled) continue;
            require(pkg.packageName.equals(info.packageName)
                    && pkg.packageName.equals(info.processName)
                    && info.applicationInfo.uid == pkg.applicationInfo.uid
                    // multiprocess permits a local copy in each caller.
                    // There is exactly one application process and no
                    // cross-process provider handle in this session.
                    && info.name != null && info.name.length() <= 255 && components.add(info.name)
                    && info.authority != null && info.authority.length() <= 511
                    && result.size() < 16, "unsupported provider identity or process");
            for (String authority : info.authority.split(";", -1)) {
                require(authority.matches("[A-Za-z0-9_.-]{1,255}") && authorities.add(authority),
                        "invalid or conflicting provider authority");
            }
            result.add(info);
        }
        result.sort((a, b) -> Integer.compare(b.initOrder, a.initOrder));
        return result;
    }

    static Configuration configuration() {
        Configuration c = new Configuration();
        c.setToDefaults();
        c.setLocale(sessionLocale);
        c.densityDpi = 320;
        c.screenWidthDp = 360;
        c.screenHeightDp = 800;
        c.smallestScreenWidthDp = 360;
        c.orientation = Configuration.ORIENTATION_PORTRAIT;
        c.screenLayout = Configuration.SCREENLAYOUT_SIZE_NORMAL | Configuration.SCREENLAYOUT_LONG_YES
                | Configuration.SCREENLAYOUT_LAYOUTDIR_LTR;
        c.uiMode = Configuration.UI_MODE_TYPE_NORMAL | Configuration.UI_MODE_NIGHT_NO;
        c.touchscreen = Configuration.TOUCHSCREEN_FINGER;
        c.keyboard = Configuration.KEYBOARD_QWERTY;
        c.keyboardHidden = Configuration.KEYBOARDHIDDEN_NO;
        c.hardKeyboardHidden = Configuration.HARDKEYBOARDHIDDEN_NO;
        c.navigation = Configuration.NAVIGATION_NONAV;
        return c;
    }

    static Parcelable compatibility(ApplicationInfo app, Configuration config) throws Exception {
        return (Parcelable)Class.forName("android.content.res.CompatibilityInfo")
                .getConstructor(ApplicationInfo.class, int.class, int.class, boolean.class)
                .newInstance(app, config.screenLayout, config.smallestScreenWidthDp, false);
    }

    static void writeItem(Parcel target, Parcelable value) {
        int size = target.dataPosition();
        target.writeInt(0);
        target.writeTypedObject(value, 0);
        int end = target.dataPosition();
        target.setDataPosition(size);
        target.writeInt(end - size - 4);
        target.setDataPosition(end);
    }

    // Let the frozen AIDL proxy encode the complete platform-specific body.
    // Carry the real file descriptor through both Binder hops. The native
    // manager provides the two final start times after the parser is reaped.
    static final class ThreadWriter extends Binder {
        private final Parcel target;
        private final int expectedCode;
        private boolean written;
        private boolean binding;

        ThreadWriter(Parcel target, int code) {
            this.target = target;
            expectedCode = code;
        }

        @Override protected boolean onTransact(int code, Parcel data, Parcel reply, int flags) {
            require(!written && code == expectedCode && flags == IBinder.FLAG_ONEWAY, "bind contract");
            data.enforceInterface("android.app.IApplicationThread");
            int start = data.dataPosition();
            int length = data.dataSize() - start - (binding ? 16 : 0);
            require(length > 0 && data.hasFileDescriptors() == binding, "thread parcel descriptors");
            target.writeInt(length);
            target.appendFrom(data, start, length);
            written = true;
            return true;
        }

        private Object proxy() throws Exception {
            return Class.forName("android.app.IApplicationThread$Stub")
                    .getMethod("asInterface", IBinder.class).invoke(null, this);
        }

        void schedule(Object transaction) throws Exception {
            Class.forName("android.app.IApplicationThread")
                    .getMethod("scheduleTransaction", transaction.getClass()).invoke(proxy(), transaction);
            require(written, "client transaction serialization");
        }

        void encode(ApplicationInfo app, List<ProviderInfo> installed, FileDescriptor fd,
                    Bundle preview) throws Exception {
            binding = true;
            Configuration config = configuration();
            Object compat = compatibility(app, config);
            Object providers = Class.forName("android.content.pm.ProviderInfoList")
                    .getMethod("fromList", List.class).invoke(null, installed);
            Bundle settings = new Bundle();
            settings.putBundle("0", new Bundle());
            Object proxy = proxy();
            ComponentName instrumentation = preview == null ? null :
                    new ComponentName("org.bndroid.preview", "org.bndroid.preview.Preview");
            for (Method method : Class.forName("android.app.IApplicationThread").getMethods()) {
                if (!method.getName().equals("bindApplication")) continue;
                method.invoke(proxy, app.processName, app, null, null, false, providers,
                        instrumentation, null, preview, null, null, 0, false, false, false, false,
                        config, compat, null, settings, Build.UNKNOWN, null, null,
                        new long[0], new long[0], false, null, fd, 0L, 0L);
                break;
            }
            require(written && target.hasFileDescriptors(), "bind serialization");
        }
    }

    // The platform Binder window is shared with other transactions. Split large
    // catalogs only at complete record boundaries, never inside an FD or Binder.
    private static final int HANDOFF_VERSION = 27;
    private static final int PART_BYTES = 512 * 1024;

    private static void publishParts(IBinder manager, Parcel data, List<Integer> boundaries) throws Exception {
        int base = boundaries.get(0), total = data.dataSize() - base;
        require(total <= 4 * PART_BYTES, "package handoff exceeds 2 MiB");
        boundaries.add(data.dataSize());
        int offset = 0, count = 0;
        while (offset < total) {
            int end = offset;
            for (int boundary : boundaries) {
                if (boundary - base - offset > PART_BYTES) break;
                end = boundary - base;
            }
            require(end > offset && ++count <= 8, "package record exceeds Binder window");
            Parcel part = Parcel.obtain(manager);
            Parcel response = Parcel.obtain();
            try {
                part.writeInterfaceToken(CONTROL);
                part.writeInt(HANDOFF_VERSION);
                part.writeInt(total);
                part.writeInt(offset);
                part.appendFrom(data, base + offset, end - offset);
                require(manager.transact(5, part, response, 0), "package handoff part");
                response.readException();
                require(response.dataAvail() == 0, "unexpected part reply");
            } finally {
                response.recycle();
                part.recycle();
            }
            offset = end;
        }
    }

    private static void album(Properties spec, PackageInfo pkg, List<ProviderInfo> providers,
                              Bundle preview, int grants) throws Exception {
        int count = Integer.parseInt(spec.getProperty("album_count"));
        require(count >= 1 && count <= 8 && preview != null && (grants & 1) != 0
                && !spec.containsKey("entry_wire") && !spec.containsKey("document_sha256")
                && !spec.containsKey("picker_count") && !spec.containsKey("peer")
                && !spec.containsKey("tcp_addresses"), "album mode");
        ProviderInfo info = new ProviderInfo();
        info.packageName = pkg.packageName;
        info.processName = pkg.applicationInfo.processName;
        info.applicationInfo = pkg.applicationInfo;
        info.authority = "media";
        info.name = "org.bndroid.preview.LocalAlbum";
        info.exported = false;
        for (ProviderInfo provider : providers)
            require(!info.name.equals(provider.name) && !Arrays.asList(provider.authority.split(";"))
                    .contains(info.authority), "media provider conflict");
        String[] paths = new String[count], types = new String[count];
        long[] sizes = new long[count];
        long total = 0;
        for (int i = 0; i < count; i++) {
            String key = "photo_" + i + "_";
            types[i] = spec.getProperty(key + "mime");
            String extension;
            switch (types[i]) {
                case "image/png": extension = "png"; break;
                case "image/jpeg": extension = "jpg"; break;
                case "image/webp": extension = "webp"; break;
                case "image/gif": extension = "gif"; break;
                default: throw new IllegalStateException("Unknown photo type");
            }
            paths[i] = "/storage/emulated/0/Pictures/Bndroid/Photo_0" + (i + 1) + "." + extension;
            File file = new File(paths[i]);
            sizes[i] = file.length();
            total += sizes[i];
            require(sizes[i] > 0 && sizes[i] <= 8388608 && total <= 16777216
                    && sizes[i] == Long.parseLong(spec.getProperty(key + "size"))
                    && sha256(file).equals(spec.getProperty(key + "sha256")), "photo snapshot mismatch");
        }
        preview.putParcelable("album", info);
        preview.putInt("mediaGrants", grants);
        preview.putStringArray("photoPaths", paths);
        preview.putStringArray("photoTypes", types);
        preview.putLongArray("photoSizes", sizes);
    }

    private static void picker(Properties spec, PackageInfo pkg, List<ProviderInfo> providers,
                               Bundle preview) throws Exception {
        int count = Integer.parseInt(spec.getProperty("picker_count"));
        boolean create = "1".equals(spec.getProperty("create_document"));
        require((count > 0 || (count == 0 && create)) && count <= 8 && preview != null && !spec.containsKey("entry_wire")
                && !spec.containsKey("tcp_addresses") && !spec.containsKey("peer"), "picker mode");
        ProviderInfo info = new ProviderInfo();
        info.packageName = pkg.packageName;
        info.processName = pkg.applicationInfo.processName;
        info.applicationInfo = pkg.applicationInfo;
        info.authority = "org.bndroid.session.picker";
        info.name = "org.bndroid.preview.PickedFiles";
        info.exported = false;
        for (ProviderInfo provider : providers)
            require(!info.name.equals(provider.name) && !Arrays.asList(provider.authority.split(";"))
                    .contains(info.authority), "picker conflict");
        String[] labels = new String[count], types = new String[count];
        long[] lengths = new long[count];
        long total = 0;
        for (int i = 0; i < count; ++i) {
            String key = "pick_" + i + "_";
            File file = new File("/system/etc/bndroid-pick-" + i + ".bin");
            long size = file.length();
            total += size;
            require(size > 0 && size <= 8388608 && total <= 16777216
                    && size == Long.parseLong(spec.getProperty(key + "size"))
                    && sha256(file).equals(spec.getProperty(key + "sha256")), "picker snapshot mismatch");
            byte[] raw = android.util.Base64.decode(spec.getProperty(key + "name"), android.util.Base64.NO_WRAP);
            String label = new String(raw, java.nio.charset.StandardCharsets.UTF_8);
            String mime = spec.getProperty(key + "mime");
            require(raw.length > 0 && raw.length <= 255 && !label.contains("/") && !label.contains("\\")
                    && !".".equals(label) && !"..".equals(label) && !label.matches("(?s).*\\p{C}.*")
                    && hex(MessageDigest.getInstance("SHA-256").digest(raw)).equals(spec.getProperty(key + "name_sha256"))
                    && mime.matches("[a-z0-9][a-z0-9!#$&^_.+-]{0,62}/[a-z0-9][a-z0-9!#$&^_.+-]{0,62}"),
                    "picker metadata mismatch");
            labels[i] = label;
            types[i] = mime;
            lengths[i] = size;
        }
        boolean edit = "1".equals(spec.getProperty("edit_copy"));
        require(!edit || (create && count == 1 && lengths[0] <= 6*1024*1024), "invalid edit source");
        preview.putBoolean("editCopy", edit);
        preview.putBoolean("createDocument", create);
        preview.putBoolean("saveTo", "1".equals(spec.getProperty("save_to")));
        preview.putBoolean("verifyWrites", "capture".equals(spec.getProperty("screen"))
                && "1".equals(spec.getProperty("verify_writes")));
        preview.putParcelable("picker", info);
        preview.putStringArray("pickLabels", labels);
        preview.putStringArray("pickTypes", types);
        preview.putLongArray("pickSizes", lengths);
    }

    private static void publish(Properties spec, PackageInfo pkg, SessionCatalog catalog, FileDescriptor fd, Intent entry)
            throws Exception {
        IBinder manager = (IBinder) Class.forName("android.os.ServiceManager")
                .getMethod("checkService", String.class).invoke(null, "bndroid.application");
        require(manager != null, "application manager unavailable");
        Parcel data = Parcel.obtain(manager);
        Parcel reply = Parcel.obtain();
        try {
            List<Integer> boundaries = new ArrayList<>();
            data.writeInterfaceToken(CONTROL);
            boundaries.add(data.dataPosition());
            data.writeInt(HANDOFF_VERSION);
            data.writeString(pkg.packageName);
            data.writeString(spec.getProperty("launcher"));
            data.writeString(spec.getProperty("sha256"));
            data.writeInt(pkg.applicationInfo.uid);
            data.writeInt(pkg.applicationInfo.targetSdkVersion);
            data.writeLong(pkg.getLongVersionCode());
            writeItem(data, pkg.applicationInfo);
            writeItem(data, pkg);
            boundaries.add(data.dataPosition());
            ActivityInfo launcher = null;
            for (ActivityInfo activity : pkg.activities)
                if (activity.name.equals(spec.getProperty("launcher"))) launcher = activity;
            require(launcher != null, "missing installed activity");
            writeItem(data, launcher);
            catalog.write(data, pkg, launcher, boundaries);
            boundaries.add(data.dataPosition());
            writeItem(data, new Intent(Intent.ACTION_TIME_TICK)
                    .addFlags(Intent.FLAG_RECEIVER_REGISTERED_ONLY | Intent.FLAG_RECEIVER_FOREGROUND));
            List<ProviderInfo> providers = localProviders(pkg);
            data.writeInt(providers.size());
            for (ProviderInfo info : providers) {
                data.writeString(info.name);
                data.writeString(info.authority);
                writeItem(data, info);
            }
            int receive = Integer.parseInt(spec.getProperty("receive_types"));
            String inbox = null;
            Bundle preview = spec.containsKey("screen") ? ActivityStage.preview(manager) : null;
            if (preview != null) {
                preview.putString("locale", sessionLocale.toLanguageTag());
                if (spec.containsKey("peer")) {
                    preview.putString("peer", spec.getProperty("peer"));
                    byte[] label = android.util.Base64.decode(spec.getProperty("peer_title"), android.util.Base64.NO_WRAP);
                    preview.putString("peerTitle", new String(label, java.nio.charset.StandardCharsets.UTF_8));
                }
                preview.putBoolean("shareOut", "1".equals(spec.getProperty("share_out")));
                ArrayList<String> authorities = new ArrayList<>();
                for (ProviderInfo provider : providers)
                    authorities.addAll(Arrays.asList(provider.authority.split(";")));
                preview.putStringArrayList("shareAuthorities", authorities);
                if ((receive & ~1) != 0) {
                    String authority = "org.bndroid.session.inbox";
                    if (pkg.providers != null) for (ProviderInfo provider : pkg.providers) {
                        if (Arrays.asList(provider.authority.split(";")).contains(authority))
                            receive &= 1;
                    }
                    if ((receive & ~1) != 0) {
                        ProviderInfo info = new ProviderInfo();
                        info.packageName = pkg.packageName;
                        info.processName = pkg.applicationInfo.processName;
                        info.applicationInfo = pkg.applicationInfo;
                        info.authority = authority;
                        info.name = "org.bndroid.preview.ShareInbox";
                        info.exported = false;
                        inbox = "content://" + authority + "/" + java.util.UUID.randomUUID() + "/";
                        preview.putParcelable("inbox", info);
                        preview.putString("inboxPrefix", inbox);
                        preview.putStringArray("shareTypes", TaskStage.SHARE_TYPES);
                        preview.putStringArray("shareExtensions", TaskStage.EXTENSIONS);
                    }
                }
                preview.putBoolean("notifications", catalog.notifications);
                boolean bars = "1".equals(spec.getProperty("system_bars"));
                preview.putBoolean("gestures", bars);
                if (bars) {
                    preview.putInt("statusHeight", ActivityStage.STATUS_HEIGHT);
                    preview.putInt("handleHeight", ActivityStage.HANDLE_HEIGHT);
                }
            }
            if (spec.containsKey("album_count")) album(spec, pkg, providers, preview, catalog.mediaGrants);
            if (spec.containsKey("picker_count")) picker(spec, pkg, providers, preview);
            if (entry != null) preview.putString("entryDigest", spec.getProperty("entry_sha256"));
            if (spec.containsKey("document_sha256")) {
                String authority = "org.bndroid.session.files";
                String digest = spec.getProperty("document_sha256");
                File snapshot = new File("/system/etc/bndroid-document.bin");
                long size = Long.parseLong(spec.getProperty("document_size"));
                require(size > 0 && size <= 8 * 1024 * 1024 && snapshot.length() == size
                        && sha256(snapshot).equals(digest), "document input mismatch");
                require(entry != null && Intent.ACTION_VIEW.equals(entry.getAction()) && entry.getType() != null
                        && entry.getDataString().matches("content://org\\.bndroid\\.session\\.files/inbox/"
                            + digest + "/item\\.[a-z0-9]+") && !spec.containsKey("tcp_addresses"),
                        "invalid read-only document request");
                byte[] name = android.util.Base64.decode(spec.getProperty("document_name"), android.util.Base64.NO_WRAP);
                String label = new String(name, java.nio.charset.StandardCharsets.UTF_8);
                require(name.length > 0 && name.length <= 255 && !label.contains("/") && !label.contains("\\")
                        && !".".equals(label) && !"..".equals(label)
                        && !label.matches("(?s).*\\p{Cc}.*")
                        && hex(MessageDigest.getInstance("SHA-256").digest(name))
                                .equals(spec.getProperty("document_name_sha256")), "invalid document label");
                ProviderInfo document = new ProviderInfo();
                document.packageName = pkg.packageName;
                document.processName = pkg.applicationInfo.processName;
                document.applicationInfo = pkg.applicationInfo;
                document.authority = catalog.mediaGrants == 0 ? authority : authority + ";media";
                document.name = "org.bndroid.preview.LocalDocument";
                document.exported = false;
                for (ProviderInfo provider : providers)
                    require(!provider.name.equals(document.name) &&
                            java.util.Collections.disjoint(Arrays.asList(provider.authority.split(";")),
                                    Arrays.asList(document.authority.split(";"))),
                            "document provider conflict");
                preview.putParcelable("document", document);
                preview.putInt("mediaGrants", catalog.mediaGrants);
                preview.putString("documentUri", entry.getDataString());
                preview.putString("documentType", entry.getType());
                preview.putString("documentName", label);
                preview.putString("documentDigest", digest);
                preview.putLong("documentSize", size);
            }
            if (catalog.contacts != null) {
                for (ProviderInfo provider : providers) {
                    require(!provider.name.equals(catalog.contacts.name)
                            && !Arrays.asList(provider.authority.split(";")).contains(catalog.contacts.authority),
                            "temporary contacts conflict with a declared provider");
                }
                preview.putParcelable("contacts", catalog.contacts);
                preview.putInt("contactGrants", catalog.contactGrants);
                if (spec.containsKey("vcard_sha256")) {
                    String digest = spec.getProperty("vcard_sha256");
                    File dataFile = new File("/system/etc/bndroid-contacts.bin");
                    require(dataFile.length() > 7 && dataFile.length() <= 96 * 1024
                            && sha256(dataFile).equals(digest), "address book input mismatch");
                    preview.putString("vcard", digest);
                    preview.putBoolean("contactSearch", "1".equals(spec.getProperty("contact_search")));
                }
            }
            if (preview != null && "capture".equals(spec.getProperty("screen")) && spec.containsKey("flow"))
                preview.putString("flow", spec.getProperty("flow"));
            boundaries.add(data.dataPosition());
            new ThreadWriter(data, Integer.parseInt(spec.getProperty("bind")))
                    .encode(pkg.applicationInfo, providers, fd, preview);
            boundaries.add(data.dataPosition());
            if (Boolean.parseBoolean(spec.getProperty("activity"))) {
                ActivityStage.write(manager, data, pkg.activities, launcher,
                        Integer.parseInt(spec.getProperty("transaction")), preview != null,
                        preview != null && preview.getBoolean("gestures"),
                        Boolean.parseBoolean(spec.getProperty("explicit_main")), entry, boundaries,
                        spec.getProperty("peer"), receive, inbox);
            }
            if (data.dataSize() > PART_BYTES) {
                publishParts(manager, data, boundaries);
                return;
            }
            require(manager.transact(2, data, reply, 0), "package handoff");
            reply.readException();
            require(reply.dataAvail() == 0, "unexpected handoff reply");
        } finally {
            reply.recycle();
            data.recycle();
        }
    }

    // Verify Android's own lookup and the host's independently decoded SDK
    // defaults agree. A missing flag must not pass via the default argument.
    private static String verifyFlags(Properties spec) throws Exception {
        File probe = new File("/system/etc/bndroid-aconfig.tsv");
        String hash = spec.getProperty("aconfig_sha256");
        require(probe.length() > 0 && probe.length() <= 65536 && sha256(probe).equals(hash),
                "Invalid feature flag sample digest");
        int count = 0;
        try (BufferedReader reader = new BufferedReader(new InputStreamReader(
                new FileInputStream(probe), "US-ASCII"))) {
            for (String line; (line = reader.readLine()) != null;) {
                String[] fields = line.split("\\t", -1);
                require(fields.length == 3 && ("0".equals(fields[2]) || "1".equals(fields[2])),
                        "Invalid feature flag sample");
                boolean expected = "1".equals(fields[2]);
                AconfigPackage flags = AconfigPackage.load(fields[0]);
                require(flags.getBooleanFlagValue(fields[1], !expected) == expected,
                        "Inconsistent feature flag " + fields[0] + "." + fields[1]);
                ++count;
            }
        }
        require(count > 0 && count == Integer.parseInt(spec.getProperty("aconfig_count")),
                "Incomplete feature flag sample");
        return count + "/" + hash;
    }

    public static void main(String[] args) throws Exception {
        try {
            Properties spec = new Properties();
            try (FileInputStream input = new FileInputStream("/system/etc/bndroid-package.properties")) {
                spec.load(input);
            }
            String flags = verifyFlags(spec);
            sessionLocale = Locale.forLanguageTag(spec.getProperty("locale"));
            require(sessionLocale.equals(Locale.US) || sessionLocale.equals(Locale.SIMPLIFIED_CHINESE)
                    || sessionLocale.equals(Locale.JAPAN) || sessionLocale.equals(Locale.KOREA),
                    "Unsupported session locale");
            String zone = java.util.TimeZone.getDefault().getID();
            require(zone.equals(spec.getProperty("timezone")), "Android time zone mismatch " + zone);
            File apk = new File("/data/app/" + spec.getProperty("package") + "/base.apk");
            require(sha256(apk).equals(spec.getProperty("sha256")), "APK digest mismatch");
            Log.i(TAG, "Parsing " + apk);
            List<IntentFilter> mainFilters = new ArrayList<>();
            java.util.Set<String> declared = new java.util.LinkedHashSet<>();
            ActivityRoutes routes = new ActivityRoutes();
            Intent entry = entryIntent(spec);
            PackageInfo pkg = parse(spec, apk, mainFilters, declared, routes, entry);
            Log.i(TAG, "Parsed " + pkg.packageName + " data_dir=" + pkg.applicationInfo.dataDir);
            Class<?> features = Class.forName("android.content.pm.SystemFeaturesCache");
            SessionCatalog catalog = new SessionCatalog(pkg, spec.containsKey("screen"),
                    spec.getProperty("signer_sha256"), mainFilters, declared, routes,
                    "1".equals(spec.getProperty("temporary_contacts")), spec.getProperty("tcp_addresses"));
            if ("1".equals(spec.getProperty("notifications"))) catalog.enableNotifications(pkg);
            if (spec.containsKey("media_grants")) {
                catalog.enableMedia(pkg, Integer.parseInt(spec.getProperty("media_grants")), spec.containsKey("album_count"));
                if (spec.containsKey("album_count")) {
                    require(entry == null && (catalog.mediaGrants & 1) != 0, "missing album permission");
                } else {
                    require(spec.containsKey("document_sha256") && entry != null && entry.getType() != null,
                            "missing media snapshot");
                    require((entry.getType().startsWith("image/") && (catalog.mediaGrants & 1) != 0)
                            || (entry.getType().startsWith("video/") && (catalog.mediaGrants & 2) != 0),
                            "missing matching media permission");
                }
            }
            Object cache = features.getConstructor(Collection.class).newInstance(catalog.features);
            int[] versions = (int[]) features.getMethod("getSdkFeatureVersions").invoke(cache);
            Class<?> memory = Class.forName("com.android.internal.os.ApplicationSharedMemory");
            try (AutoCloseable shared = (AutoCloseable) memory.getMethod("create").invoke(null)) {
                memory.getMethod("writeSystemFeaturesCache", int[].class).invoke(shared, versions);
                FileDescriptor fd = (FileDescriptor) memory.getMethod("getReadOnlyFileDescriptor").invoke(shared);
                try {
                    publish(spec, pkg, catalog, fd, entry);
                } finally {
                    Os.close(fd);
                }
            }
            Log.i(TAG, "PACKAGE_STAGE_OK pid=" + Process.myPid() + " uid=" + Process.myUid()
                    + " package=" + pkg.packageName + " sha256=" + spec.getProperty("sha256")
                    + " signers=" + catalog.signers + " features=" + catalog.features.size()
                    + (entry == null ? "" : " entry_intent=" + spec.getProperty("entry_sha256"))
                    + " aconfig=" + flags
                    + " network_state=" + (catalog.networkState ? 1 : 0)
                    + (spec.containsKey("tcp_addresses") ? " network_routes=" + catalog.networkRoutes : "")
                    + " loopback=" + (catalog.loopback ? 1 : 0)
                    + (catalog.notifications ? " notifications=1" : "")
                    + " contact_grants=" + catalog.contactGrants
                    + (catalog.mediaGrants == 0 ? "" : " media_grants=" + catalog.mediaGrants)
                    + (spec.containsKey("vcard_sha256") ? " vcard=" + spec.getProperty("vcard_sha256") : "")
                    + (spec.containsKey("document_sha256") ? " document=" + spec.getProperty("document_sha256") : "")
                    + (spec.containsKey("album_count") ? " album=" + spec.getProperty("album_count") : "")
                    + (spec.containsKey("picker_count") ? " picker=" + spec.getProperty("picker_count") : "")
                    + (spec.containsKey("create_document") ? " create_document=1" : "")
                    + (spec.containsKey("edit_copy") ? " edit_copy=1" : "")
                    + " wake_lock=" + (catalog.wakeLock ? 1 : 0)
                    + " sync_settings=" + (catalog.syncSettings ? 1 : 0)
                    + " sync_stats=" + (catalog.syncStats ? 1 : 0)
                    + " timezone=" + zone + " locale=" + sessionLocale.toLanguageTag()
                    + (spec.containsKey("split_count") ? " splits=" + pkg.splitNames.length
                            + " install=" + spec.getProperty("install_sha256") + splitProof : ""));
        } catch (Exception | Error failure) {
            Log.e(TAG, "Package preparation failed", failure);
            throw failure;
        }
    }
}
