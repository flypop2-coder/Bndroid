package org.bndroid.preview;

import android.app.Activity;
import android.app.ActivityOptions;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.LauncherApps;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Bundle;
import android.os.Process;
import android.os.UserHandle;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.WindowInsets;
import android.view.inputmethod.InputMethodManager;
import android.window.OnBackInvokedDispatcher;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** Home role for a single temporary SDK device. Android owns system bars, tasks and application processes. */
public final class HomeActivity extends Activity {
    final DeskIcons icons = new DeskIcons();
    final ExecutorService worker = Executors.newSingleThreadExecutor();
    Bitmap atlas;
    Bitmap customWall;
    private Bitmap candidate;
    private boolean writingPhoto;
    SharedPreferences prefs;
    Appearance appearance;
    final Motion motion = new Motion(this);
    private ControlCenter controls;
    private boolean leavingHome;
    PreviewLanguage language;
    DeskTools tools;
    LauncherApps launcher;
    Wallpaper wall;
    FrameLayout root;
    Desktop desktop;
    HomeSheet panel;
    private AppActions actions;
    List<LaunchTarget> applications = Collections.emptyList();
    private int revision;
    private boolean active;
    private int top, bottom, ime;
    private final Runnable reload = () -> refresh();
    private final LauncherApps.Callback changes = new LauncherApps.Callback() {
        @Override public void onPackageAdded(String name, UserHandle who) { changed(); }
        @Override public void onPackageRemoved(String name, UserHandle who) { changed(); }
        @Override public void onPackageChanged(String name, UserHandle who) { changed(); }
        @Override public void onPackagesAvailable(String[] names, UserHandle who, boolean replacing) { changed(); }
        @Override public void onPackagesUnavailable(String[] names, UserHandle who, boolean replacing) { changed(); }
        private void changed() {
            root.removeCallbacks(reload);
            root.postDelayed(reload, 360);
        }
    };

    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        getWindow().setDecorFitsSystemWindows(false);
        getWindow().setNavigationBarContrastEnforced(false);
        getWindow().setStatusBarContrastEnforced(false);
        launcher = getSystemService(LauncherApps.class);
        prefs = getSharedPreferences("home", MODE_PRIVATE);
        appearance = new Appearance(prefs);
        language = new PreviewLanguage(prefs.getString("language",
                getResources().getConfiguration().getLocales().get(0).toLanguageTag()));
        tools = new DeskTools(language, value -> {
            try {
                android.content.ClipboardManager clipboard = getSystemService(android.content.ClipboardManager.class);
                clipboard.setPrimaryClip(android.content.ClipData.newPlainText("",value));
                return true;
            } catch (RuntimeException failure) { return false; }
        });
        atlas = Wallpaper.image(this, "launcher_icons.png");
        root = new FrameLayout(this);
        wall = new Wallpaper(this, worker);
        root.addView(wall);
        brightness(prefs.getInt("light", 100));
        customWall = PhotoWall.read(this);
        int current = prefs.getInt("wall", Wallpaper.PRISM);
        wall.select(current, prefs.getInt("published", -1) != current);
        desktop = new Desktop();
        root.addView(desktop);
        root.setOnApplyWindowInsetsListener((view, bars) -> {
            android.graphics.Insets areas = bars.getInsets(WindowInsets.Type.systemBars()
                    | WindowInsets.Type.displayCutout());
            top = areas.top;
            bottom = areas.bottom;
            ime = bars.getInsets(WindowInsets.Type.ime()).bottom;
            desktop.setPadding(0, top, 0, bottom);
            if (panel != null) panel.insets(top, Math.max(ime, bottom));
            if (controls != null) controls.insets(top, bottom);
            return bars;
        });
        setContentView(root);
        launcher.registerCallback(changes);
        getOnBackInvokedDispatcher().registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                new android.window.OnBackAnimationCallback() {
                    @Override public void onBackProgressed(android.window.BackEvent event) {
                        if (panel != null) panel.dragBack(event.getProgress(), event.getSwipeEdge() == 0 ? 1 : -1);
                        if (controls != null) controls.pull(1f-event.getProgress());
                    }
                    @Override public void onBackCancelled() {
                        if (panel != null) panel.cancelBack();
                        if (controls != null) controls.settle(true);
                    }
                    @Override public void onBackInvoked() { back(); }
                });
        refresh();
    }

    @Override protected void onResume() {
        super.onResume();
        active = true;
        if (leavingHome) {
            leavingHome = false;
            motion.arrive(desktop, 1.105f, 455);
            motion.arrive(wall, 1.044f, 510);
        }
        if (controls != null) controls.update();
    }

    @Override protected void onPause() {
        active = false;
        if (panel == null && controls == null) leavingHome = true;
        super.onPause();
    }

    @Override protected void onDestroy() {
        ++revision;
        if (actions != null) actions.dismiss();
        launcher.unregisterCallback(changes);
        root.removeCallbacks(reload);
        worker.shutdownNow();
        super.onDestroy();
    }

    @Override protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        if (actions != null) actions.dismiss();
        if (controls != null) closeControls(false);
        else if (panel != null) dismiss(false);
        else if (active) desktop.first();
    }

    @Override public boolean dispatchKeyEvent(KeyEvent event) {
        if (event.getAction() == KeyEvent.ACTION_DOWN) {
            if (event.getKeyCode() == KeyEvent.KEYCODE_ESCAPE) {
                back();
                return true;
            }
            if (controls != null) return super.dispatchKeyEvent(event);
            if (event.isCtrlPressed() && event.getKeyCode() == KeyEvent.KEYCODE_SPACE) {
                controlCenter().settle(true);
                return true;
            }
            if (event.getKeyCode() == KeyEvent.KEYCODE_SEARCH ||
                (event.isCtrlPressed() && event.getKeyCode() == KeyEvent.KEYCODE_F)) {
                show(LaunchTarget.LIBRARY, true);
                return true;
            }
            if (panel == null && event.getKeyCode() == KeyEvent.KEYCODE_PAGE_DOWN) {
                desktop.page(1);
                return true;
            }
            if (panel == null && event.getKeyCode() == KeyEvent.KEYCODE_PAGE_UP) {
                desktop.page(-1);
                return true;
            }
        }
        return super.dispatchKeyEvent(event);
    }

    void refresh() {
        int token = ++revision;
        final PreviewLanguage pref = new PreviewLanguage(language.locale.toLanguageTag());
        worker.execute(() -> {
            List<LaunchTarget> items = LaunchTarget.query(getApplicationContext(), launcher, pref);
            root.post(() -> {
                if (token != revision || isDestroyed()) return;
                applications = items;
                desktop.update();
                if (panel != null && panel.kind == LaunchTarget.LIBRARY) panel.filter();
            });
        });
    }

    String t(String en, String zh, String ja, String ko) { return language.text(en, zh, ja, ko); }
    int px(float dp) { return Math.round(dp * getResources().getDisplayMetrics().density); }

    TextView text(String line, int size) {
        TextView label = new TextView(this);
        label.setText(line);
        label.setTextColor(Color.WHITE);
        label.setGravity(Gravity.CENTER);
        label.setTextSize(size);
        label.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        return label;
    }

    GradientDrawable surface(int color, int radius) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(color);
        d.setCornerRadius(px(radius));
        d.setStroke(1, 0x49ffffff);
        return d;
    }

    void open(LaunchTarget target, View button) {
        if (target.component == null) {
            show(target.kind, false);
            return;
        }
        try {
            android.graphics.Rect icon = button instanceof LaunchTarget.Tile ?
                    ((LaunchTarget.Tile) button).iconBounds() :
                    new android.graphics.Rect(0, 0, button.getWidth(), button.getHeight());
            ActivityOptions options = motion.reduced() ? ActivityOptions.makeBasic() :
                    ActivityOptions.makeScaleUpAnimation(button, icon.left, icon.top, icon.width(), icon.height());
            int[] xy = new int[2];
            button.getLocationOnScreen(xy);
            icon.offset(xy[0], xy[1]);
            launcher.startMainActivity(target.component, Process.myUserHandle(), icon, options.toBundle());
            if (controls != null) closeControls(false);
            if (!motion.reduced()) {
                desktop.setPivotX(icon.centerX());
                desktop.setPivotY(icon.centerY());
                desktop.animate().scaleX(1.09f).scaleY(1.09f).alpha(.6f)
                        .setDuration(245).setInterpolator(Motion.EASE).start();
                desktop.postDelayed(() -> {
                    if (active && !isDestroyed()) motion.arrive(desktop, 1.07f, 330);
                }, 580);
            }
            if (panel != null) dismiss(false);
        } catch (RuntimeException failure) {
            unavailable();
        }
    }

    boolean actions(LaunchTarget target) {
        if (actions != null || !active) return false;
        boolean fixed = desktop.fixed.contains(target);
        actions = new AppActions(this, target, fixed, desktop.pinned.indexOf(target));
        actions.setOnDismissListener(d -> actions = null);
        actions.show();
        return true;
    }

    void favorite(LaunchTarget target, boolean keep) {
        // Package changes may arrive while the action sheet is open.
        LaunchTarget item = LaunchTarget.byId(applications, target.id());
        if (item == null) {
            unavailable();
            return;
        }
        if (desktop.fixed.contains(item)) return;
        desktop.pinned.remove(item);
        if (keep) desktop.pinned.add(0, item);
        org.json.JSONArray ids = new org.json.JSONArray();
        for (LaunchTarget app : desktop.pinned) ids.put(app.id());
        // Remember every package the user has already arranged. A new app
        // can join this row without reviving previously removed shortcuts.
        java.util.Set<String> known = new java.util.HashSet<>(
                prefs.getStringSet("arranged", Collections.emptySet()));
        for (LaunchTarget app : applications) if (app.installedByUser)
            known.add(app.component.getPackageName());
        prefs.edit().putString("favorites", ids.toString()).putStringSet("arranged", known).apply();
        dismiss(false);
        if (keep) desktop.current = 0;
        desktop.update();
        motion.arrive(desktop.pages, .91f, 410);
    }

    void shortcut(LaunchTarget target, QuickActions.Action shortcut) {
        if (!active || !QuickActions.open(launcher, target.component, shortcut)) {
            unavailable();
            return;
        }
        if (panel != null) dismiss(false);
    }

    void details(LaunchTarget target) {
        try {
            launcher.startAppDetailsActivity(target.component, Process.myUserHandle(), null, null);
        } catch (RuntimeException failure) {
            unavailable();
        }
    }

    private void unavailable() {
        Toast.makeText(this, t("App unavailable", "无法打开应用", "アプリを開けません", "앱을 열 수 없습니다"),
                Toast.LENGTH_SHORT).show();
        refresh();
    }

    void setLanguage(int index) {
        language.select(index);
        prefs.edit().putString("language", language.locale.toLanguageTag()).apply();
        dismiss(true);
        desktop.update();
        refresh();
    }

    void choosePhoto() {
        if (writingPhoto) return;
        try {
            startActivityForResult(PhotoWall.pick(), PhotoWall.PICK);
        } catch (RuntimeException unavailable) {
            photoError();
        }
    }

    @Override protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request != PhotoWall.PICK || result != RESULT_OK || data == null) return;
        final android.net.Uri uri = data.getData();
        worker.execute(() -> {
            try {
                Bitmap decoded = PhotoWall.decode(this, uri);
                root.post(() -> {
                    if (isDestroyed() || isFinishing()) return;
                    candidate = decoded;
                    show(LaunchTarget.PREVIEW, false);
                });
            } catch (java.io.IOException | RuntimeException failure) {
                root.post(this::photoError);
            }
        });
    }

    private void photoError() {
        if (isDestroyed() || isFinishing()) return;
        writingPhoto = false;
        Toast.makeText(this, t("Choose a local photo up to 12 MiB", "请选择不超过 12 MiB 的本地图片",
                "12 MiB 以下のローカル画像を選択してください", "12 MiB 이하의 로컬 사진을 선택하세요"),
                Toast.LENGTH_LONG).show();
    }

    Bitmap candidate() { return candidate; }

    void usePreview() {
        if (writingPhoto || candidate == null) return;
        Bitmap selected = candidate;
        writingPhoto = true;
        worker.execute(() -> {
            try {
                PhotoWall.save(this, selected);
                root.post(() -> {
                    if (isDestroyed() || isFinishing()) return;
                    writingPhoto = false;
                    customWall = selected;
                    setWall(PhotoWall.PHOTO);
                });
            } catch (java.io.IOException | RuntimeException failure) {
                root.post(this::photoError);
            }
        });
    }

    void setWall(int index) {
        prefs.edit().putInt("wall", index).apply();
        wall.select(index, true);
        desktop.update();
        dismiss(true);
    }

    void brightness(int value) {
        // Software dimming belongs to Home alone, never another app or the host display.
        value = Math.max(0, Math.min(100, value));
        root.setForeground(value == 100 ? null :
                new android.graphics.drawable.ColorDrawable((Math.round((100-value)*1.59f)) << 24));
        if (prefs.getInt("light", 100) != value) prefs.edit().putInt("light", value).apply();
    }

    void styleChanged(boolean layout) {
        appearance.save();
        if (layout) desktop.update();
        else desktop.repaint();
    }

    private void back() {
        if (controls != null) controls.settle(false);
        else if (panel != null) dismiss(true);
        else desktop.first();
    }

    private ControlCenter controlCenter() {
        if (controls != null) return controls;
        if (panel != null) dismiss(false);
        controls = new ControlCenter(this);
        controls.insets(top, bottom);
        root.addView(controls);
        desktop.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
        return controls;
    }

    void closeControls(boolean animate) {
        if (controls == null) return;
        if (animate) controls.settle(false);
        else {
            ControlCenter old = controls;
            controls = null;
            old.stop();
            root.removeView(old);
            desktop.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_AUTO);
            desktop.setVisibility(View.VISIBLE);
            desktop.setAlpha(1);
            desktop.setScaleX(1);
            desktop.setScaleY(1);
        }
    }

    void covered(boolean complete) {
        if (controls != null) desktop.setVisibility(complete ? View.INVISIBLE : View.VISIBLE);
    }

    void controlScale(float scale) {
        if (motion.reduced()) return;
        desktop.setPivotX(root.getWidth()*.5f);
        desktop.setPivotY(root.getHeight()*.5f);
        desktop.setScaleX(scale);
        desktop.setScaleY(scale);
    }

    void show(int kind, boolean keyboard) {
        if (writingPhoto) return;
        if (controls != null) closeControls(false);
        if (panel != null) dismiss(false);
        panel = new HomeSheet(this, kind);
        panel.insets(top, Math.max(bottom, ime));
        root.addView(panel);
        panel.appear(keyboard);
        // UIAutomator can include non-important views. A covered launcher
        // must not expose actionable tiles behind its app library.
        if (kind != LaunchTarget.STYLE) desktop.setVisibility(View.INVISIBLE);
        desktop.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
        if (!motion.reduced()) {
            desktop.setPivotX(root.getWidth()*.5f);
            desktop.setPivotY(root.getHeight()*.5f);
            desktop.animate().scaleX(.944f).scaleY(.944f).setInterpolator(Motion.EASE).setDuration(335).start();
        }
    }

    void dismiss(boolean animate) {
        if (panel == null || (writingPhoto && panel.kind == LaunchTarget.PREVIEW)) return;
        HomeSheet old = panel;
        if (old.kind == LaunchTarget.PREVIEW) candidate = null;
        panel = null;
        getSystemService(InputMethodManager.class).hideSoftInputFromWindow(root.getWindowToken(), 0);
        desktop.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_AUTO);
        old.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
        desktop.setVisibility(View.VISIBLE);
        desktop.animate().cancel();
        if (!animate || motion.reduced()) {
            desktop.setScaleX(1);
            desktop.setScaleY(1);
            root.removeView(old);
        } else {
            desktop.animate().scaleX(1).scaleY(1).setInterpolator(Motion.SPRING).setDuration(420).start();
            old.depart(() -> root.removeView(old));
        }
    }

    /** Page contents travel as one unit while the dock remains anchored. */
    private final class Desktop extends ViewGroup {
        private final ArrayList<LaunchTarget> pinned = new ArrayList<>();
        private final ArrayList<LaunchTarget> fixed = new ArrayList<>();
        private final ArrayList<LaunchTarget> tools = new ArrayList<>();
        private final ArrayList<LaunchTarget> utilities = new ArrayList<>();
        private LaunchTarget calendar, timer;
        private View glass, dock, search, pages, dots, grip;
        private int current;
        private float startX, startY;
        private long began;
        private static final int IDLE = 0, HORIZONTAL = 1, VERTICAL = 2, CONTROL = 3;
        private int tracking;
        private View adjacent;
        private int neighbor = -1;
        private final Runnable finder = () -> {
            if (search != null) search.animate().alpha(1).setDuration(motion.duration(215)).start();
            if (dots != null) dots.animate().alpha(0).setDuration(motion.duration(175)).start();
        };

        Desktop() {
            super(HomeActivity.this);
            setClipChildren(false);
            setOnLongClickListener(v -> { show(LaunchTarget.STYLE, false); return true; });
        }

        private void extra(List<LaunchTarget> row, String... names) {
            LaunchTarget app = LaunchTarget.find(applications, names);
            if (app != null && !row.contains(app) && !pinned.contains(app) && !fixed.contains(app)) {
                row.add(app);
                fixed.add(app);
            }
        }

        void update() {
            clearMotion();
            removeAllViews();
            removeCallbacks(finder);
            tools.clear();
            utilities.clear();
            List<LaunchTarget> grid = tools;
            List<LaunchTarget> favorites = new ArrayList<>();
            calendar = LaunchTarget.find(applications, LaunchTarget.CALENDAR);
            timer = LaunchTarget.find(applications, LaunchTarget.CLOCK);
            boolean widgets = appearance.widgets && calendar != null && timer != null;
            if (widgets) {
                LaunchTarget contacts = LaunchTarget.find(applications,"com.google.android.contacts","com.android.contacts");
                LaunchTarget messages = LaunchTarget.find(applications,"com.google.android.apps.messaging","com.android.messaging");
                grid.add(messages == null ? calendar : messages);
                grid.add(contacts == null ? timer : contacts);
            } else {
                if (calendar != null) grid.add(calendar);
                if (timer != null) grid.add(timer);
            }
            grid.add(new LaunchTarget(LaunchTarget.WALL, t("Wallpaper", "壁纸", "壁紙", "배경화면")));
            grid.add(new LaunchTarget(LaunchTarget.LANGUAGE, t("Language", "语言", "言語", "언어")));
            String library = t("App Library", "应用库", "アプリ一覧", "앱 보관함");
            LaunchTarget notes = LaunchTarget.find(applications, LaunchTarget.NOTES);
            LaunchTarget files = LaunchTarget.find(applications, LaunchTarget.FILES);
            LaunchTarget settings = LaunchTarget.find(applications, LaunchTarget.SETTINGS);
            if (notes != null) favorites.add(notes);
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
                if (app != null && !fixed.contains(app)) pinned.add(app);
            }
            // A running device can receive new installs after this APK
            // was built. Keep the command-line order, then add at most
            // one launchable shortcut per additional user package.
            java.util.Set<String> seen = new java.util.HashSet<>();
            if (customized) seen.addAll(prefs.getStringSet("arranged", Collections.emptySet()));
            for (LaunchTarget app : pinned) seen.add(app.component.getPackageName());
            for (LaunchTarget app : fixed) if (app.component != null) seen.add(app.component.getPackageName());
            for (LaunchTarget app : applications) {
                if (app.installedByUser && seen.add(app.component.getPackageName())) pinned.add(app);
            }
            if (!customized && pinned.isEmpty()) {
                for (String group : new String[]{"com.google.android.calculator", "com.android.calculator",
                        "com.google.android.contacts", "com.google.android.apps.photos", "com.google.android.dialer",
                        "com.google.android.apps.messaging"}) {
                    LaunchTarget app = LaunchTarget.find(applications, group);
                    if (app != null && !fixed.contains(app)) pinned.add(app);
                    if (pinned.size() == 4) break;
                }
            }
            current = Math.min(current, Math.max(0, (pinned.size() - 1)/4));
            extra(utilities, "com.android.camera2", "com.google.android.GoogleCamera", "com.android.camera");
            extra(utilities, "com.google.android.apps.photos");
            extra(utilities, "com.google.android.apps.maps");
            extra(utilities, "com.android.chrome", "com.android.browser");
            if (utilities.size() < 4) extra(utilities, "com.google.android.gm");
            if (utilities.size() < 4) extra(utilities, "com.google.android.dialer","com.android.dialer");
            pages = rowAt(current);
            addView(pages);
            dots = indicators();
            addView(dots);
            dots.setAlpha(0);
            FrameLayout pill = new FrameLayout(HomeActivity.this);
            pill.addView(wall.glass(18, 0xff111e38, 47));
            TextView label = text(t("Search", "搜索", "検索", "검색"), 12);
            label.setCompoundDrawablePadding(px(3));
            label.setCompoundDrawablesWithIntrinsicBounds(new HomeSheet.Lens(px(13)), null, null, null);
            pill.addView(label, new FrameLayout.LayoutParams(-2, -2, Gravity.CENTER));
            pill.setOnClickListener(v -> show(LaunchTarget.LIBRARY, true));
            pill.setFocusable(true);
            pill.setContentDescription(label.getText());
            label.setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
            search = pill;
            addView(search);
            glass = wall.glass(35, 0xff334274, 21);
            addView(glass);
            dock = row(favorites, true);
            addView(dock);
            grip = new View(HomeActivity.this) {
                private final android.graphics.Paint paint = new android.graphics.Paint(1);
                @Override protected void onDraw(android.graphics.Canvas c) {
                    paint.setColor(0x99ffffff);
                    c.drawRoundRect(getWidth()-px(66), px(4), getWidth()-px(18), px(6), px(1), px(1), paint);
                }
            };
            grip.setContentDescription(t("Control Center", "控制中心", "コントロールセンター", "제어 센터"));
            grip.setFocusable(true);
            grip.setOnClickListener(v -> controlCenter().settle(true));
            addView(grip);
        }

        private void repaint(View v) {
            v.invalidate();
            if (v instanceof ViewGroup) {
                ViewGroup g = (ViewGroup)v;
                for (int i = 0; i < g.getChildCount(); i++) repaint(g.getChildAt(i));
            }
        }

        void repaint() { repaint(this); }

        private LinearLayout row(List<LaunchTarget> apps, boolean dock) {
            LinearLayout layout = new LinearLayout(HomeActivity.this);
            layout.setGravity(Gravity.CENTER);
            for (LaunchTarget app : apps)
                layout.addView(new LaunchTarget.Tile(HomeActivity.this, app, dock, true),
                        new LinearLayout.LayoutParams(0, -1, 1));
            layout.setWeightSum(4);
            return layout;
        }

        private View rowAt(int position) {
            LinearLayout result = new LinearLayout(HomeActivity.this);
            result.setOrientation(LinearLayout.VERTICAL);
            int start = position * 4;
            if (position == 0) {
                if (appearance.widgets && calendar != null && timer != null) {
                    LinearLayout pair = new LinearLayout(HomeActivity.this);
                    pair.addView(new HomeWidgets(HomeActivity.this, calendar, false),
                            new LinearLayout.LayoutParams(0, -1, 1));
                    pair.addView(new HomeWidgets(HomeActivity.this, timer, true),
                            new LinearLayout.LayoutParams(0, -1, 1));
                    result.addView(pair, new LinearLayout.LayoutParams(-1, 0, 2));
                }
                result.addView(row(tools, false), new LinearLayout.LayoutParams(-1, 0, 1));
            }
            result.addView(row(pinned.subList(start, Math.min(start+4, pinned.size())), false),
                    new LinearLayout.LayoutParams(-1, 0, 1));
            if (position == 0 && !utilities.isEmpty())
                result.addView(row(utilities, false), new LinearLayout.LayoutParams(-1, 0, 1));
            float used = 0;
            for (int i = 0; i < result.getChildCount(); ++i)
                used += ((LinearLayout.LayoutParams)result.getChildAt(i).getLayoutParams()).weight;
            result.setWeightSum(Math.max(5.28f, used));
            return result;
        }

        private View indicators() {
            LinearLayout bar = new LinearLayout(HomeActivity.this);
            bar.setGravity(Gravity.CENTER);
            if (pinned.size() > 4) {
                int count = (pinned.size()+3)/4;
                int start = Math.max(0, Math.min(current-4, count-9));
                for (int i = start; i < Math.min(count, start+9); ++i) {
                    View dot = new View(HomeActivity.this);
                    dot.setBackground(surface(i == current ? Color.WHITE : 0x66ffffff, 4));
                    LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(px(6), px(6));
                    params.setMargins(px(3), 0, px(3), 0);
                    bar.addView(dot, params);
                }
            }
            return bar;
        }

        void first() { page(-current); }

        private int clamp(int position) {
            return Math.max(0, Math.min(position, Math.max(0, (pinned.size()-1)/4)));
        }

        private void removeNeighbor() {
            if (adjacent != null) {
                adjacent.animate().cancel();
                removeView(adjacent);
                adjacent = null;
            }
            neighbor = -1;
        }

        private void clearMotion() {
            tracking = IDLE;
            removeNeighbor();
            if (pages != null) {
                pages.animate().cancel();
                pages.setTranslationX(0);
            }
        }

        private void prepareNeighbor(int to) {
            if (to == neighbor) return;
            removeNeighbor();
            if (to == current || pages == null) return;
            neighbor = to;
            adjacent = rowAt(to);
            adjacent.setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
            ((ViewGroup)adjacent).setDescendantFocusability(FOCUS_BLOCK_DESCENDANTS);
            adjacent.setTranslationX(Math.signum(to-current)*getWidth());
            addView(adjacent);
        }

        private void showDots() {
            if (pinned.size() <= 4) return;
            removeCallbacks(finder);
            dots.animate().alpha(1).setDuration(motion.duration(125)).start();
            search.animate().alpha(0).setDuration(motion.duration(110)).start();
        }

        private void pull(float dx) {
            pages.animate().cancel();
            int to = clamp(current + (dx > 0 ? -1 : 1));
            prepareNeighbor(to);
            if (to == current) {
                // Resist an outward pull on the first or last page.
                pages.setTranslationX(Math.copySign(Math.min(px(29), Math.abs(dx)*.18f), dx));
            } else {
                float distance = Math.max(-getWidth(), Math.min(getWidth(), dx));
                pages.setTranslationX(distance);
                adjacent.setTranslationX(distance + (to-current)*getWidth());
            }
        }

        void page(int add) {
            if (pages == null) return;
            int to = clamp(current + add);
            if (to != current) {
                prepareNeighbor(to);
                View previous = pages;
                pages = adjacent;
                adjacent = previous;
                neighbor = current;
                current = to;
                pages.setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_AUTO);
                ((ViewGroup)pages).setDescendantFocusability(FOCUS_AFTER_DESCENDANTS);
                adjacent.setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
                ((ViewGroup)adjacent).setDescendantFocusability(FOCUS_BLOCK_DESCENDANTS);
                removeView(dots);
                dots = indicators();
                addView(dots);
                sendAccessibilityEvent(android.view.accessibility.AccessibilityEvent.TYPE_VIEW_SCROLLED);
            }
            showDots();
            postDelayed(finder, 1000);
            pages.animate().translationX(0).setDuration(motion.duration(390)).setInterpolator(Motion.SPRING).start();
            if (adjacent != null) {
                View outgoing = adjacent;
                outgoing.animate().translationX(Math.signum(neighbor-current)*getWidth()).setDuration(motion.duration(390))
                        .setInterpolator(Motion.SPRING).withEndAction(() -> {
                            if (adjacent == outgoing) removeNeighbor();
                        }).start();
            }
        }

        @Override public void onInitializeAccessibilityNodeInfo(AccessibilityNodeInfo info) {
            super.onInitializeAccessibilityNodeInfo(info);
            info.setScrollable(pinned.size() > 4);
            if (current != 0) info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_BACKWARD);
            if (current < clamp(current+1)) info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_FORWARD);
        }

        @Override public boolean performAccessibilityAction(int action, Bundle arguments) {
            int add = action == AccessibilityNodeInfo.ACTION_SCROLL_FORWARD ? 1
                    : action == AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD ? -1 : 0;
            if (add != 0 && clamp(current + add) != current) {
                page(add);
                return true;
            }
            return super.performAccessibilityAction(action, arguments);
        }

        private void trackSwipe(MotionEvent e) {
            if (e.getActionMasked() == MotionEvent.ACTION_DOWN) {
                clearMotion();
                began = e.getEventTime();
                startX = e.getX();
                startY = e.getY();
            }
            if (e.getActionMasked() != MotionEvent.ACTION_MOVE || e.getPointerCount() != 1 ||
                    startY >= getHeight() - getPaddingBottom() - px(10)) return;
            float dx = Math.abs(e.getX()-startX), dy = Math.abs(e.getY()-startY);
            if (tracking == IDLE) {
                if (startX > getWidth()*.62f && startY < getPaddingTop()+px(52)
                        && dy > px(10) && dy > dx*1.25f && e.getY() > startY) tracking = CONTROL;
                else if (dx > px(14) && dx > dy * 1.45f) {
                    tracking = HORIZONTAL;
                    showDots();
                }
                else if (dy > px(22) && dy > dx*1.65f) tracking = VERTICAL;
            }
            if (tracking == HORIZONTAL) pull(e.getX() - startX);
            else if (tracking == CONTROL) controlCenter().pull((e.getY()-startY)/(getHeight()*.49f));
        }

        @Override public boolean onInterceptTouchEvent(MotionEvent e) {
            trackSwipe(e);
            return tracking != IDLE;
        }

        @Override public boolean onTouchEvent(MotionEvent e) {
            // ViewGroup stops calling intercept when no child took DOWN.
            trackSwipe(e);
            boolean swiped = tracking != IDLE;
            if (swiped) cancelLongPress();
            boolean handled = super.onTouchEvent(e);
            if (e.getActionMasked() == MotionEvent.ACTION_CANCEL || e.getActionMasked() == MotionEvent.ACTION_POINTER_DOWN) {
                if (tracking == CONTROL && controls != null) controls.settle(false);
                clearMotion();
                finder.run();
            } else if (e.getActionMasked() == MotionEvent.ACTION_UP && swiped) {
                float dx = e.getX() - startX, dy = e.getY() - startY;
                int gesture = tracking;
                tracking = IDLE;
                if (gesture == CONTROL) {
                    if (controls != null) controls.settle(dy > px(64));
                } else if (panel == null && gesture == HORIZONTAL) {
                    boolean flick = e.getEventTime()-began < 325;
                    boolean change = Math.abs(dx) > (flick ? px(35) : getWidth()*.26f)
                            && Math.abs(dx) > Math.abs(dy) * 1.22f;
                    if (change && dx < 0 && current == clamp(current+1)) {
                        page(0);
                        show(LaunchTarget.LIBRARY, false);
                    } else page(change ? (dx > 0 ? -1 : 1) : 0);
                } else if (panel == null && Math.abs(dy) > px(60) && Math.abs(dy) > Math.abs(dx)*1.5f) {
                    show(LaunchTarget.LIBRARY, dy > 0);
                }
            }
            return handled || swiped;
        }

        @Override protected void onMeasure(int widthSpec, int heightSpec) {
            int w = MeasureSpec.getSize(widthSpec), h = MeasureSpec.getSize(heightSpec);
            setMeasuredDimension(w, h);
            if (pages == null) return;
            int available = h-getPaddingTop()-getPaddingBottom();
            int rail = Math.min(px(87), Math.round(.126f*available));
            int gridH = Math.max(px(100), available-rail-px(89));
            fit(pages, w - px(21), gridH);
            if (adjacent != null) fit(adjacent, w - px(21), gridH);
            fit(search, px(81), px(30));
            fit(dots, w, px(16));
            fit(glass, w - px(18), rail);
            fit(dock, w - px(24), rail);
            fit(grip, px(86), px(28));
        }
        private void fit(View view, int w, int h) {
            view.measure(MeasureSpec.makeMeasureSpec(w, MeasureSpec.EXACTLY),
                    MeasureSpec.makeMeasureSpec(h, MeasureSpec.EXACTLY));
        }
        private void center(View view, int y) {
            int x = (getWidth()-view.getMeasuredWidth())/2;
            view.layout(x, y, x+view.getMeasuredWidth(), y+view.getMeasuredHeight());
        }
        @Override protected void onLayout(boolean changed, int l, int t, int r, int b) {
            if (pages == null) return;
            int bottom = getHeight() - getPaddingBottom() - px(7);
            center(glass, bottom-glass.getMeasuredHeight());
            center(dock, glass.getTop());
            center(search, dock.getTop() - px(53));
            center(dots, search.getTop() + px(7));
            center(pages, getPaddingTop()+px(15));
            if (adjacent != null) center(adjacent, pages.getTop());
            grip.layout(getWidth()-grip.getMeasuredWidth(), getPaddingTop(), getWidth(),
                    getPaddingTop()+grip.getMeasuredHeight());
        }
    }
}
