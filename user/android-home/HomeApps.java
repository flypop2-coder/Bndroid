package org.bndroid.preview;

import android.content.SharedPreferences;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/** Maps Android launcher identities to the four fixed groups and one
 * ordered collection of shortcuts. No views, timers or gesture state. */
final class HomeApps {
    private final HomeActivity home;
    private final SharedPreferences prefs;
    private List<LaunchTarget> applications;
    final ArrayList<LaunchTarget> dock = new ArrayList<>();
    final ArrayList<LaunchTarget> locals = new ArrayList<>();
    final ArrayList<LaunchTarget> pinned = new ArrayList<>();
    final ArrayList<LaunchTarget> fixed = new ArrayList<>();
    final ArrayList<LaunchTarget> tools = new ArrayList<>();
    final ArrayList<LaunchTarget> utilities = new ArrayList<>();
    LaunchTarget calendar, timer;

    HomeApps(HomeActivity owner) {
        home = owner;
        prefs = owner.prefs;
    }

    private void extra(List<LaunchTarget> row, String... names) {
        LaunchTarget app = LaunchTarget.find(applications, names);
        if (app != null && !row.contains(app) && !pinned.contains(app) && !fixed.contains(app)) {
            row.add(app);
            fixed.add(app);
        }
    }

    void load(List<LaunchTarget> applications) {
        this.applications = applications;
        dock.clear();
        tools.clear();
        locals.clear();
        utilities.clear();
        List<LaunchTarget> grid = tools;
        List<LaunchTarget> favorites = dock;
        calendar = LaunchTarget.find(applications, LaunchTarget.CALENDAR);
        timer = LaunchTarget.find(applications, LaunchTarget.CLOCK);
        boolean widgets = home.appearance.widgets && calendar != null && timer != null;
        if (widgets) {
            LaunchTarget contacts = LaunchTarget.find(applications,"com.google.android.contacts","com.android.contacts");
            LaunchTarget messages = LaunchTarget.find(applications,"com.google.android.apps.messaging","com.android.messaging","com.android.mms");
            grid.add(messages == null ? calendar : messages);
            grid.add(contacts == null ? timer : contacts);
        } else {
            if (calendar != null) grid.add(calendar);
            if (timer != null) grid.add(timer);
        }
        grid.add(new LaunchTarget(LaunchTarget.WALL, home.t("Wallpaper", "壁纸", "壁紙", "배경화면")));
        grid.add(new LaunchTarget(LaunchTarget.LANGUAGE, home.t("Language", "语言", "言語", "언어")));
        String library = home.t("App Library", "应用库", "アプリ一覧", "앱 보관함");
        LaunchTarget notes = LaunchTarget.find(applications, LaunchTarget.NOTES);
        LaunchTarget files = LaunchTarget.find(applications, LaunchTarget.FILES);
        LaunchTarget settings = LaunchTarget.find(applications, LaunchTarget.SETTINGS);
        if (home.previewOnly()) {
            LaunchTarget device = LaunchTarget.find(applications,LaunchTarget.DEVICE);
            if (device != null) favorites.add(device);
            else if (notes != null) favorites.add(notes);
        } else if (notes != null) favorites.add(notes);
        if (files != null) favorites.add(files);
        favorites.add(new LaunchTarget(LaunchTarget.LIBRARY, library));
        if (settings != null) favorites.add(settings);
        fixed.clear();
        fixed.addAll(favorites);
        fixed.addAll(grid);
        pinned.clear();
        boolean customized = false;
        String stored = prefs.getString("favorites", null);
        if (stored != null) {
            try {
                org.json.JSONArray ids = new org.json.JSONArray(stored);
                for (int i = 0; i < ids.length(); i++) {
                    LaunchTarget item = LaunchTarget.byId(applications, ids.optString(i));
                    if (item != null && !fixed.contains(item) && !pinned.contains(item)) pinned.add(item);
                }
                customized = true;
            } catch (org.json.JSONException invalid) {
                prefs.edit().remove("favorites").apply();
            }
        }
        if (!customized) for (String packageName : Installed.PINNED) {
            LaunchTarget app = LaunchTarget.find(applications, packageName);
            if (app != null && !fixed.contains(app) && !pinned.contains(app)) pinned.add(app);
        }
        // A running device can receive new installs after this APK
        // was built. Keep the command-line order, then add at most
        // one launchable shortcut per additional user package.
        java.util.Set<String> seen = new java.util.HashSet<>();
        if (customized) seen.addAll(prefs.getStringSet("arranged", Collections.emptySet()));
        for (LaunchTarget app : pinned) seen.add(app.component.getPackageName());
        for (LaunchTarget app : fixed) if (app.component != null) seen.add(app.component.getPackageName());
        for (LaunchTarget app : applications) {
            // A preview can see hundreds of launcher entries. Keep them in
            // the library until the user chooses which ones to put on Home.
            if (!home.previewOnly() && app.installedByUser && seen.add(app.component.getPackageName())) pinned.add(app);
        }
        if (!customized && pinned.isEmpty()) {
            for (String group : new String[]{"com.google.android.calculator", "com.android.calculator",
                    "com.google.android.contacts", "com.google.android.apps.photos", "com.google.android.dialer",
                    "com.google.android.apps.messaging"}) {
                LaunchTarget app = LaunchTarget.find(applications, group);
                if (app != null && !fixed.contains(app) && !pinned.contains(app)) pinned.add(app);
                if (pinned.size() == 4) break;
            }
        }
        LaunchTarget camera = LaunchTarget.camera(applications,home.previewOnly());
        if (camera != null && !fixed.contains(camera) && !pinned.contains(camera)) utilities.add(camera);
        extra(utilities, "com.google.android.apps.photos", "com.miui.gallery");
        extra(utilities, "com.google.android.apps.maps", "com.autonavi.minimap", "com.baidu.BaiduMap");
        extra(utilities, "com.android.chrome", "com.android.browser", "com.mi.globalbrowser");
        if (utilities.size() < 4) extra(utilities, "com.google.android.gm", "com.android.email");
        if (utilities.size() < 4) extra(utilities, "com.miui.notes");
        if (utilities.size() < 4) extra(utilities, "com.google.android.dialer","com.android.dialer");
        for (int i = 0; i < 3; ++i) {
            locals.add(new LaunchTarget(LaunchTarget.TIMER + i, home.tools.title(i)));
        }
        locals.add(new LaunchTarget(LaunchTarget.STYLE, home.t("Customize", "自定", "カスタマイズ", "사용자화")));
    }

    int last() { return Handset.page(pinned.size()-1); }

    boolean change(LaunchTarget item, boolean keep) {
        if (fixed.contains(item)) return false;
        pinned.remove(item);
        if (keep) pinned.add(0, item);
        save();
        return true;
    }

    boolean move(int from, int destination) {
        if (from < 0 || destination < 0 || from >= pinned.size()
                || destination >= pinned.size() || from == destination) return false;
        LaunchTarget target = pinned.remove(from);
        pinned.add(destination, target);
        save();
        return true;
    }

    private void save() {
        org.json.JSONArray ids = new org.json.JSONArray();
        for (LaunchTarget app : pinned) ids.put(app.id());
        // Remember every package the user has already arranged. A new app
        // can join this row without reviving previously removed shortcuts.
        java.util.Set<String> known = new java.util.HashSet<>(
                prefs.getStringSet("arranged", Collections.emptySet()));
        for (LaunchTarget app : applications) if (app.installedByUser)
            known.add(app.component.getPackageName());
        prefs.edit().putString("favorites", ids.toString()).putStringSet("arranged", known).apply();
    }
}
