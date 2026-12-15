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
import android.view.View;
import android.view.WindowInsets;
import android.view.inputmethod.InputMethodManager;
import android.window.OnBackInvokedDispatcher;
import android.widget.FrameLayout;
import android.widget.TextView;
import android.widget.Toast;

import java.util.Collections;
import java.util.List;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** Home role for a single temporary SDK device. Android owns system bars, tasks and application processes. */
public final class HomeActivity extends Activity {
    final DeskIcons icons = new DeskIcons();
    final ToolArtwork artwork = new ToolArtwork();
    final ExecutorService worker = Executors.newSingleThreadExecutor();
    Bitmap atlas;
    Bitmap customWall;
    private Bitmap candidate;
    private boolean writingPhoto;
    private android.net.Uri cameraOutput;
    SharedPreferences prefs;
    Appearance appearance;
    final Motion motion = new Motion(this);
    private PullPanel controls;
    RecentApps recent;
    private final java.util.ArrayList<String> opened=new java.util.ArrayList<>();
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
        if (saved!=null) cameraOutput=saved.getParcelable("cameraOutput");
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
        desktop = new Desktop(this);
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
            if (recent!=null) recent.setPadding(0,top,0,bottom);
            return bars;
        });
        setContentView(root);
        try { launcher.registerCallback(changes); }
        catch (RuntimeException unavailable) { /* Some launchers restrict app changes to the Home role. */ }
        if (android.os.Build.VERSION.SDK_INT >= 34) registerPredictiveBack();
        else if (android.os.Build.VERSION.SDK_INT >= 33) registerBack();
        refresh();
    }

    @Override public void onBackPressed() { back(); }

    private void registerBack() {
        getOnBackInvokedDispatcher().registerOnBackInvokedCallback(
                OnBackInvokedDispatcher.PRIORITY_DEFAULT,this::back);
    }

    private void registerPredictiveBack() {
        getOnBackInvokedDispatcher().registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                new android.window.OnBackAnimationCallback() {
                    @Override public void onBackProgressed(android.window.BackEvent event) {
                        if (panel != null) panel.dragBack(event.getProgress(), event.getSwipeEdge() == 0 ? 1 : -1);
                        if (controls != null) controls.pull(1f-event.getProgress());
                        if (recent!=null && !motion.reduced()) {
                            recent.setAlpha(1f-event.getProgress()*.75f);
                            recent.setScaleX(1f-event.getProgress()*.11f);
                            recent.setScaleY(recent.getScaleX());
                        }
                    }
                    @Override public void onBackCancelled() {
                        if (panel != null) panel.cancelBack();
                        if (controls != null) controls.settle(true);
                        if (recent!=null) recent.animate().alpha(1).scaleX(1).scaleY(1)
                                .setDuration(motion.duration(310)).setInterpolator(Motion.SPRING).start();
                    }
                    @Override public void onBackInvoked() { back(); }
                });
    }

    @Override public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        if (focused && controls instanceof NotificationCenter) controls.update();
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
        if (desktop.edit.active()) desktop.edit.finish();
        if (panel == null && controls == null && recent==null) leavingHome = true;
        super.onPause();
    }

    @Override protected void onDestroy() {
        ++revision;
        if (actions != null) actions.dismiss();
        try { launcher.unregisterCallback(changes); }
        catch (RuntimeException unavailable) { /* Callback was unavailable. */ }
        root.removeCallbacks(reload);
        if (controls != null) controls.stop();
        if (recent!=null) recent.stop();
        worker.shutdownNow();
        super.onDestroy();
    }

    @Override protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        if (actions != null) actions.dismiss();
        if (recent!=null) closeRecent(false);
        else if (controls != null) closeControls(false);
        else if (panel != null) dismiss(false);
        else if (desktop.edit.active()) desktop.edit.finish();
        else if (active) desktop.first();
    }

    @Override public boolean dispatchKeyEvent(KeyEvent event) {
        if (event.getAction() == KeyEvent.ACTION_DOWN) {
            if (event.getKeyCode() == KeyEvent.KEYCODE_ESCAPE) {
                back();
                return true;
            }
            if (recent!=null) {
                if (event.getKeyCode()==KeyEvent.KEYCODE_DPAD_LEFT) {recent.step(1);return true;}
                if (event.getKeyCode()==KeyEvent.KEYCODE_DPAD_RIGHT) {recent.step(-1);return true;}
                return super.dispatchKeyEvent(event);
            }
            if (controls != null) return super.dispatchKeyEvent(event);
            if (event.isCtrlPressed() && event.getKeyCode()==KeyEvent.KEYCODE_TAB && panel==null) {
                showRecent();return true;
            }
            if (event.isCtrlPressed() && event.getKeyCode() == KeyEvent.KEYCODE_N) {
                pullPanel(true).settle(true);
                return true;
            }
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
            if (Thread.currentThread().isInterrupted()) return;
            List<LaunchTarget> items = LaunchTarget.query(getApplicationContext(), launcher, pref);
            root.post(() -> {
                if (token != revision || isDestroyed()) return;
                applications = items;
                if (!items.isEmpty()) opened.removeIf(id->LaunchTarget.byId(items,id)==null);
                if (recent!=null) recent.update(opened);
                desktop.update();
                if (controls instanceof NotificationCenter) controls.update();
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
        if (desktop.edit.active()) {
            desktop.edit.finish();
            return;
        }
        if (target.component == null) {
            if (target.kind >= LaunchTarget.TIMER && target.kind <= LaunchTarget.UNITS) {
                tools.select(target.kind - LaunchTarget.TIMER);
                show(LaunchTarget.TOOLS, false);
                return;
            }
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
            if (previewOnly()) {
                Intent launch = Intent.makeMainActivity(target.component);
                launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_RESET_TASK_IF_NEEDED);
                launch.setSourceBounds(icon);
                startActivity(launch,options.toBundle());
            } else {
                launcher.startMainActivity(target.component, Process.myUserHandle(), icon, options.toBundle());
            }
            remember(target);
            if (recent!=null) closeRecent(false);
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
        if (actions != null || !active || recent!=null) return false;
        boolean fixed = desktop.apps.fixed.contains(target);
        actions = new AppActions(this, target, fixed, desktop.apps.pinned.indexOf(target));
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
        if (!desktop.apps.change(item, keep)) return;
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
        remember(target);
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
        if (recent!=null) closeRecent(false);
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

    @Override protected void onSaveInstanceState(Bundle state) {
        if (cameraOutput!=null) state.putParcelable("cameraOutput",cameraOutput);
        super.onSaveInstanceState(state);
    }
    void takePhoto() {
        if (writingPhoto || cameraOutput!=null || !active) return;
        try {
            cameraOutput=CameraOutput.prepare(this);
            startActivityForResult(CameraOutput.intent(cameraOutput),CameraOutput.CAPTURE);
        } catch (java.io.IOException | RuntimeException failed) {
            CameraOutput.discard(this,cameraOutput);
            cameraOutput=null;
            Toast.makeText(this,t("Camera unavailable","相机不可用","カメラを使用できません","카메라를 사용할 수 없습니다"),
                    Toast.LENGTH_SHORT).show();
        }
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
        boolean fromCamera=request==CameraOutput.CAPTURE;
        final android.net.Uri uri;
        if (fromCamera) {
            uri=cameraOutput;
            cameraOutput=null;
            if (uri==null) return;
            if (result!=RESULT_OK) {
                CameraOutput.discard(this,uri);
                return;
            }
        } else {
            if (request!=PhotoWall.PICK || result!=RESULT_OK || data==null) return;
            uri=data.getData();
        }
        writingPhoto=true;
        worker.execute(() -> {
            try {
                Bitmap decoded = fromCamera ? PhotoWall.decode(CameraOutput.read(this,uri))
                                            : PhotoWall.decode(this,uri);
                root.post(() -> {
                    if (isDestroyed() || isFinishing()) return;
                    writingPhoto=false;
                    candidate = decoded;
                    show(LaunchTarget.PREVIEW, false);
                });
            } catch (java.io.IOException | RuntimeException failure) {
                root.post(this::photoError);
            } finally {
                if (fromCamera) CameraOutput.discard(this,uri);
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

    boolean previewOnly() {
        return checkSelfPermission(android.Manifest.permission.SET_WALLPAPER)
                != android.content.pm.PackageManager.PERMISSION_GRANTED;
    }

    void remember(LaunchTarget app) {
        if(app==null || app.component==null) return;
        opened.remove(app.id());opened.add(0,app.id());
        if(opened.size()>12) opened.remove(opened.size()-1);
    }
    void forget(String id) {
        opened.remove(id);
        if(opened.isEmpty()) closeRecent(true);
        else if (recent!=null) {
            recent.update(opened);
            motion.arrive(recent,.96f,320);
        }
    }
    void showRecent() {
        if(!active || recent!=null || controls!=null || panel!=null || desktop.edit.active() || actions!=null) return;
        recent=new RecentApps(this);
        recent.setPadding(0,top,0,bottom);
        recent.update(opened);
        desktop.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
        desktop.animate().cancel();
        desktop.setVisibility(View.INVISIBLE);
        root.addView(recent);
        motion.arrive(recent,.84f,425);
        recent.requestFocus();
    }
    void closeRecent(boolean animate) {
        if(recent==null) return;
        RecentApps old=recent;recent=null;
        old.stop();old.animate().cancel();
        desktop.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_AUTO);
        desktop.setVisibility(View.VISIBLE);
        desktop.setAlpha(1);desktop.setScaleX(1);desktop.setScaleY(1);
        if(!animate || motion.reduced()) {root.removeView(old);return;}
        old.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
        old.animate().alpha(0).translationY(px(55)).scaleX(.89f).scaleY(.89f)
                .setInterpolator(Motion.EASE).setDuration(220).withEndAction(()->root.removeView(old)).start();
        motion.arrive(desktop,.94f,360);
    }

    private void back() {
        if (recent!=null) closeRecent(true);
        else if (controls != null) controls.settle(false);
        else if (panel != null) dismiss(true);
        else if (desktop.edit.active()) desktop.edit.finish();
        else if (desktop.current == 0 && previewOnly()) finish();
        else desktop.first();
    }

    PullPanel controlCenter() { return pullPanel(false); }

    PullPanel pullPanel(boolean notifications) {
        if (desktop.edit.active()) desktop.edit.finish();
        if (controls != null) return controls;
        if (panel != null) dismiss(false);
        controls = notifications ? new NotificationCenter(this) : new ControlCenter(this);
        controls.insets(top, bottom);
        root.addView(controls);
        desktop.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
        return controls;
    }

    void closeControls(boolean animate) {
        if (controls == null) return;
        if (animate) controls.settle(false);
        else {
            PullPanel old = controls;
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
        if (desktop.edit.active()) desktop.edit.finish();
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
}
