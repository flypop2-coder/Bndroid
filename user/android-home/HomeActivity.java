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
import android.view.animation.DecelerateInterpolator;
import android.view.WindowInsets;
import android.view.inputmethod.InputMethodManager;
import android.window.OnBackInvokedDispatcher;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;

import java.text.SimpleDateFormat;
import java.util.Date;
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
    PreviewLanguage language;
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
        language = new PreviewLanguage(prefs.getString("language",
                getResources().getConfiguration().getLocales().get(0).toLanguageTag()));
        atlas = Wallpaper.image(this, "launcher_icons.png");
        root = new FrameLayout(this);
        wall = new Wallpaper(this, worker);
        root.addView(wall);
        customWall = PhotoWall.read(this);
        int current = prefs.getInt("wall", 0);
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
            return bars;
        });
        setContentView(root);
        launcher.registerCallback(changes);
        getOnBackInvokedDispatcher().registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                () -> { if (panel != null) dismiss(true); else desktop.first(); });
        refresh();
    }

    @Override protected void onResume() {
        super.onResume();
        active = true;
        desktop.animate().alpha(1f).scaleX(1).scaleY(1).setDuration(225).start();
    }

    @Override protected void onPause() {
        active = false;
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
        if (panel != null) dismiss(false);
        else if (active) desktop.first();
    }

    @Override public boolean dispatchKeyEvent(KeyEvent event) {
        if (event.getAction() == KeyEvent.ACTION_DOWN) {
            if (event.getKeyCode() == KeyEvent.KEYCODE_ESCAPE) {
                if (panel != null) dismiss(true); else desktop.first();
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
            ActivityOptions options = ActivityOptions.makeScaleUpAnimation(button, 0, 0, button.getWidth(), button.getHeight());
            launcher.startMainActivity(target.component, Process.myUserHandle(), null, options.toBundle());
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
        desktop.pages.setScaleX(.93f);
        desktop.pages.setScaleY(.93f);
        desktop.pages.animate().scaleX(1).scaleY(1).setDuration(220).start();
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
        desktop.invalidateDock();
        dismiss(true);
    }

    void show(int kind, boolean keyboard) {
        if (writingPhoto) return;
        if (panel != null) dismiss(false);
        panel = new HomeSheet(this, kind);
        panel.insets(top, Math.max(bottom, ime));
        root.addView(panel);
        panel.appear(keyboard);
        desktop.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
        desktop.setVisibility(View.INVISIBLE);
    }

    void dismiss(boolean animate) {
        if (panel == null || (writingPhoto && panel.kind == LaunchTarget.PREVIEW)) return;
        HomeSheet old = panel;
        if (old.kind == LaunchTarget.PREVIEW) candidate = null;
        panel = null;
        getSystemService(InputMethodManager.class).hideSoftInputFromWindow(root.getWindowToken(), 0);
        desktop.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_AUTO);
        desktop.setVisibility(View.VISIBLE);
        if (!animate) root.removeView(old);
        else old.animate().alpha(0).translationY(px(22)).setDuration(165).withEndAction(() -> root.removeView(old)).start();
    }

    /** A fixed hero and dock leave the centre of the wallpaper unobstructed. */
    private final class Desktop extends ViewGroup {
        private final ArrayList<LaunchTarget> pinned = new ArrayList<>();
        private final ArrayList<LaunchTarget> fixed = new ArrayList<>();
        private View time, date, glass, dock, search, tools, pages, dots;
        private int current;
        private float startX, startY;
        private static final int IDLE = 0, HORIZONTAL = 1, VERTICAL = 2;
        private int tracking;
        private View adjacent;
        private int neighbor = -1;
        private final DecelerateInterpolator decelerate = new DecelerateInterpolator(1.7f);

        Desktop() {
            super(HomeActivity.this);
            setClipChildren(false);
            setOnLongClickListener(v -> { show(LaunchTarget.WALL, false); return true; });
        }

        private TextView clock(String pattern, int size, boolean light) {
            // TextClock's localized month and weekday can follow Android's
            // process locale even when only the Home language was changed.
            TextView label = new TextView(HomeActivity.this) {
                private final Runnable tick = new Runnable() {
                    @Override public void run() {
                        long now = System.currentTimeMillis();
                        SimpleDateFormat format = new SimpleDateFormat(pattern, language.locale);
                        setText(format.format(new Date(now)));
                        postDelayed(this, 60030L - now % 60000L);
                    }
                };
                @Override protected void onAttachedToWindow() {
                    super.onAttachedToWindow();
                    removeCallbacks(tick);
                    tick.run();
                }
                @Override protected void onDetachedFromWindow() {
                    removeCallbacks(tick);
                    super.onDetachedFromWindow();
                }
                @Override protected void onWindowVisibilityChanged(int visibility) {
                    super.onWindowVisibilityChanged(visibility);
                    if (tick != null) {
                        removeCallbacks(tick);
                        if (visibility == VISIBLE && isAttachedToWindow()) tick.run();
                    }
                }
            };
            label.setTextSize(size);
            label.setTextColor(Color.WHITE);
            label.setShadowLayer(px(5), 0, px(1), 0x44031236);
            label.setGravity(Gravity.CENTER);
            label.setIncludeFontPadding(false);
            label.setTypeface(Typeface.create(light ? "sans-serif-light" : "sans-serif-medium", Typeface.NORMAL));
            if (light) label.setLetterSpacing(-.034f);
            return label;
        }

        void update() {
            clearMotion();
            removeAllViews();
            time = clock("HH:mm", 58, true);
            date = clock(android.text.format.DateFormat.getBestDateTimePattern(language.locale, "MMMMEEEEd"), 16, false);
            addView(time);
            addView(date);
            List<LaunchTarget> grid = new ArrayList<>();
            List<LaunchTarget> favorites = new ArrayList<>();
            LaunchTarget calendar = LaunchTarget.find(applications, LaunchTarget.CALENDAR);
            LaunchTarget timer = LaunchTarget.find(applications, LaunchTarget.CLOCK);
            if (calendar != null) {
                grid.add(calendar);
                date.setOnClickListener(v -> open(calendar, v));
            }
            if (timer != null) {
                grid.add(timer);
                time.setOnClickListener(v -> open(timer, v));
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
                    if (app != null) pinned.add(app);
                    if (pinned.size() == 4) break;
                }
            }
            current = Math.min(current, Math.max(0, (pinned.size() - 1)/4));
            tools = row(grid, false);
            addView(tools);
            pages = rowAt(current);
            addView(pages);
            dots = indicators();
            addView(dots);
            TextView finder = text("  " + t("Search", "搜索", "検索", "검색"), 13);
            finder.setPadding(px(15), 0, px(15), 0);
            finder.setBackground(surface(0x6a24344e, 18));
            finder.setCompoundDrawablesWithIntrinsicBounds(new HomeSheet.Lens(px(14)), null, null, null);
            finder.setOnClickListener(v -> show(LaunchTarget.LIBRARY, true));
            search = finder;
            addView(search);
            glass = wall.glass();
            addView(glass);
            dock = row(favorites, true);
            addView(dock);
        }

        private LinearLayout row(List<LaunchTarget> apps, boolean dock) {
            LinearLayout layout = new LinearLayout(HomeActivity.this);
            layout.setGravity(Gravity.CENTER);
            for (LaunchTarget app : apps)
                layout.addView(new LaunchTarget.Tile(HomeActivity.this, app, dock),
                        new LinearLayout.LayoutParams(0, -1, 1));
            layout.setWeightSum(4);
            return layout;
        }

        private View rowAt(int position) {
            int start = position * 4;
            return row(pinned.subList(start, Math.min(start+4, pinned.size())), false);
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
                    LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(px(i == current ? 16 : 6), px(6));
                    params.setMargins(px(3), 0, px(3), 0);
                    bar.addView(dot, params);
                }
            }
            return bar;
        }

        void invalidateDock() { if (glass != null) glass.invalidate(); }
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
            pages.animate().translationX(0).setDuration(240).setInterpolator(decelerate).start();
            if (adjacent != null) {
                View outgoing = adjacent;
                outgoing.animate().translationX(Math.signum(neighbor-current)*getWidth()).setDuration(240)
                        .setInterpolator(decelerate).withEndAction(() -> {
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
                startX = e.getX();
                startY = e.getY();
            }
            if (e.getActionMasked() != MotionEvent.ACTION_MOVE || e.getPointerCount() != 1 ||
                    startY <= getPaddingTop() + px(12) || startY >= getHeight() - getPaddingBottom() - px(26)) return;
            float dx = Math.abs(e.getX()-startX), dy = Math.abs(e.getY()-startY);
            if (tracking == IDLE) {
                if (pinned.size() > 4 && dx > px(16) && dx > dy * 1.6f) tracking = HORIZONTAL;
                else if (dy > px(22) && dy > dx*1.65f) tracking = VERTICAL;
            }
            if (tracking == HORIZONTAL) pull(e.getX() - startX);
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
            if (e.getActionMasked() == MotionEvent.ACTION_CANCEL) {
                clearMotion();
            } else if (e.getActionMasked() == MotionEvent.ACTION_UP && swiped) {
                float dx = e.getX() - startX, dy = e.getY() - startY;
                int gesture = tracking;
                tracking = IDLE;
                if (panel == null && gesture == HORIZONTAL) {
                    boolean change = Math.abs(dx) > px(42) && Math.abs(dx) > Math.abs(dy) * 1.3f;
                    page(change ? (dx > 0 ? -1 : 1) : 0);
                } else if (panel == null && Math.abs(dy) > px(60) && Math.abs(dy) > Math.abs(dx)*1.5f) {
                    show(LaunchTarget.LIBRARY, dy > 0);
                }
            }
            return handled || swiped;
        }

        @Override protected void onMeasure(int widthSpec, int heightSpec) {
            int w = MeasureSpec.getSize(widthSpec), h = MeasureSpec.getSize(heightSpec);
            setMeasuredDimension(w, h);
            if (time == null) return;
            int rail = Math.min(px(86), Math.round(.125f * h));
            int icon = Math.min(px(92), Math.round(.136f * h));
            fit(time, w, Math.min(px(78), Math.round(h*.11f)));
            fit(date, w, px(31));
            fit(tools, w - px(24), icon);
            fit(pages, w - px(24), icon);
            if (adjacent != null) fit(adjacent, w - px(24), icon);
            fit(search, px(96), px(32));
            fit(dots, w, px(16));
            fit(glass, w - px(22), rail);
            fit(dock, w - px(32), rail);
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
            if (time == null) return;
            int height = getHeight() - getPaddingTop() - getPaddingBottom();
            int start = getPaddingTop() + Math.round(height*.055f);
            center(time, start);
            center(date, time.getBottom() - px(2));
            center(tools, date.getBottom() + Math.round(height*.036f));
            int bottom = getHeight() - getPaddingBottom() - px(9);
            center(glass, bottom-glass.getMeasuredHeight());
            center(dock, glass.getTop());
            center(search, dock.getTop() - px(50));
            center(dots, search.getTop() - px(19));
            center(pages, dots.getTop() - px(5) - pages.getMeasuredHeight());
            if (adjacent != null) center(adjacent, pages.getTop());
        }
    }
}
