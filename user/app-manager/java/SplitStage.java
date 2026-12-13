import android.content.pm.ApplicationInfo;
import android.content.pm.ComponentInfo;
import android.content.pm.PackageInfo;

import java.io.File;
import java.io.InputStream;
import java.util.Arrays;
import java.util.Enumeration;
import java.util.Locale;
import java.util.Properties;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;

/** Verify the Framework's parsed module graph before publishing any application paths. */
final class SplitStage {
    private static void require(boolean ok, String message) {
        if (!ok) throw new IllegalStateException(message);
    }

    private static void dexFiles(File file, boolean code) throws Exception {
        try (ZipFile archive = new ZipFile(file)) {
            int count = 0;
            Enumeration<? extends ZipEntry> entries = archive.entries();
            while (entries.hasMoreElements()) {
                ZipEntry entry = entries.nextElement();
                if (entry.getName().toLowerCase(Locale.ROOT).endsWith(".dex")) ++count;
            }
            require(code == (count > 0), "split code flag");
            for (int i = 1; i <= count; ++i) {
                ZipEntry entry = archive.getEntry(i == 1 ? "classes.dex" : "classes" + i + ".dex");
                require(entry != null, "nonstandard feature DEX");
                try (InputStream dex = archive.getInputStream(entry)) {
                    require(dex.read() == 'd' && dex.read() == 'e' && dex.read() == 'x'
                            && dex.read() == '\n', "feature DEX header");
                }
            }
        }
    }

    private static int parent(String name, String[] names, boolean[] features) {
        if (name == null) return -1;
        int index = Arrays.binarySearch(names, name);
        require(index >= 0 && features[index], "missing feature dependency");
        return index;
    }

    // Only publish component callbacks for the installed code features.
    // verify() has already checked every receipt name, path, digest and
    // code flag against PackageParser. ActivityThread consumes splitName
    // directly to create its class loader and split-specific Context.
    private static void components(ComponentInfo[] entries, PackageInfo pkg, Properties spec) {
        if (entries == null) return;
        for (ComponentInfo entry : entries) {
            if (!entry.enabled || entry.splitName == null) continue;
            int index = pkg.splitNames == null ? -1 : Arrays.binarySearch(pkg.splitNames, entry.splitName);
            require(index >= 0 && "code".equals(spec.getProperty("split." + index + ".kind"))
                    && pkg.packageName.equals(entry.packageName) && entry.applicationInfo != null
                    && entry.applicationInfo.uid == pkg.applicationInfo.uid
                    && Arrays.equals(pkg.splitNames, entry.applicationInfo.splitNames)
                    && Arrays.equals(pkg.applicationInfo.splitSourceDirs, entry.applicationInfo.splitSourceDirs),
                    "invalid component split");
        }
    }

    static void checkComponents(PackageInfo pkg, Properties spec) {
        components(pkg.services, pkg, spec);
        components(pkg.receivers, pkg, spec);
        components(pkg.providers, pkg, spec);
    }

    static String verify(File dir, ApplicationInfo app, String[] paths, int[] flags, Properties spec,
                         StringBuilder receipt) throws Exception {
        Class<?> parser = Class.forName("android.content.pm.PackageParser");
        Object lite = parser.getMethod("parsePackageLite", File.class, int.class).invoke(null, dir, 0);
        Class<?> type = lite.getClass();
        String[] names = (String[]) type.getField("splitNames").get(lite);
        boolean[] features = (boolean[]) type.getField("isFeatureSplits").get(lite);
        String[] uses = (String[]) type.getField("usesSplitNames").get(lite);
        String[] configs = (String[]) type.getField("configForSplit").get(lite);
        boolean isolated = type.getField("isolatedSplits").getBoolean(lite);
        boolean modules = spec.containsKey("isolated_splits");
        int count = paths.length;
        require(Arrays.equals(names, app.splitNames)
                && Arrays.equals(paths, (String[]) type.getField("splitCodePaths").get(lite))
                && features.length == count && uses.length == count && configs.length == count,
                "inconsistent parsed splits");
        if (modules) {
            require((isolated ? "1" : "0").equals(spec.getProperty("isolated_splits"))
                    && isolated == (Boolean) ApplicationInfo.class.getMethod("requestsIsolatedSplitLoading")
                    .invoke(app) && isolated == (ApplicationInfo.class.getField("splitDependencies").get(app) != null),
                    "split loading policy");
            receipt.append("modules-v1=").append(isolated ? 1 : 0).append('\n');
        }
        int featureCount = 0;
        for (int i = 0; i < count; ++i) {
            String name = names[i];
            String key = "split." + i;
            File file = new File(dir, "split_" + i + ".apk");
            require(file.getPath().equals(paths[i]) && name.equals(spec.getProperty(key + ".name"))
                    && (i == 0 || names[i - 1].compareTo(name) < 0), "split paths or order");
            String hash = PackageStage.sha256(file);
            require(hash.equals(spec.getProperty(key + ".sha256")), "split digest mismatch");
            boolean code = (flags[i] & ApplicationInfo.FLAG_HAS_CODE) != 0;
            String kind = features[i] ? (code ? "code" : "resources") : "config";
            String owner = features[i] ? uses[i] : configs[i];
            if (features[i]) {
                ++featureCount;
                require(modules && configs[i] == null && name.matches("[A-Za-z][A-Za-z0-9_]{0,63}")
                        && !name.equals("config") && !name.equals("base"), "feature name");
            } else {
                String prefix = owner == null ? "" : owner + ".";
                require(!code && uses[i] == null && name.startsWith(prefix)
                        && name.substring(prefix.length()).matches("config\\.[A-Za-z0-9_]{1,96}"),
                        "configuration split");
            }
            int hops = 0;
            for (int j = parent(owner, names, features); j != -1; j = parent(uses[j], names, features))
                require(++hops < count, "cyclic split dependency");
            dexFiles(file, code);
            receipt.append(name).append('=').append(hash);
            if (modules) {
                if (owner == null) owner = "";
                require(kind.equals(spec.getProperty(key + ".kind"))
                        && owner.equals(spec.getProperty(key + ".parent")), "split dependency mismatch");
                receipt.append(':').append(kind).append(':').append(owner);
            }
            receipt.append('\n');
        }
        require(modules == (featureCount > 0), "unexpected feature count");
        return modules ? " modules=" + featureCount + " isolated=" + (isolated ? 1 : 0) : "";
    }
}
