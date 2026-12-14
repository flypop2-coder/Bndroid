package org.bndroid.preview;

import android.content.ComponentName;
import android.content.Context;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.content.pm.LauncherActivityInfo;
import android.content.pm.LauncherApps;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.Shader;
import android.graphics.Typeface;
import android.graphics.drawable.AdaptiveIconDrawable;
import android.graphics.drawable.Drawable;
import android.os.Process;
import android.text.TextUtils;
import android.view.View;
import android.widget.Button;

import java.text.Collator;
import java.util.ArrayList;
import java.util.Date;
import java.util.List;

/** A user-visible activity or one of the two local desktop controls. */
final class LaunchTarget {
    static final String NOTES = "org.bndroid.notes";
    static final String SETTINGS = "com.android.settings";
    static final String[] CLOCK = {"com.google.android.deskclock", "com.android.deskclock"};
    static final String[] CALENDAR = {"com.google.android.calendar", "com.android.calendar"};
    static final String[] FILES = {"com.google.android.documentsui", "com.android.documentsui",
                                   "com.google.android.apps.nbu.files"};
    static final int SYSTEM = -1, WALL = 2, LANGUAGE = 3, LIBRARY = 4, PREVIEW = 5;

    final ComponentName component;
    final String label;
    final int kind;
    final AppSearch search;
    final boolean installedByUser;
    private Bitmap icon;

    LaunchTarget(int kind, String label) {
        this.component = null;
        this.search = null;
        this.installedByUser = false;
        this.kind = kind;
        this.label = label;
    }

    private static CharSequence localLabel(Context context, LauncherActivityInfo info, PreviewLanguage language) {
        android.content.pm.ActivityInfo activity = info.getActivityInfo();
        if (activity.nonLocalizedLabel != null) return activity.nonLocalizedLabel;
        int labelId = activity.labelRes != 0 ? activity.labelRes : info.getApplicationInfo().labelRes;
        if (labelId != 0) {
            try {
                // Load resources only. Never load another app's executable code.
                Context owner = context.createPackageContext(info.getComponentName().getPackageName(), 0);
                Configuration config = new Configuration(owner.getResources().getConfiguration());
                config.setLocale(language.locale);
                return owner.createConfigurationContext(config).getText(labelId);
            } catch (PackageManager.NameNotFoundException | RuntimeException unavailable) {
                // Some Activities are aliases or have non-resource labels.
            }
        }
        return info.getLabel();
    }

    private LaunchTarget(Context context, LauncherActivityInfo info, PreviewLanguage language) {
        component = info.getComponentName();
        installedByUser = (info.getApplicationInfo().flags
                & android.content.pm.ApplicationInfo.FLAG_SYSTEM) == 0;
        String name = component.getPackageName();
        if (is(CLOCK)) kind = 1;
        else if (is(CALENDAR)) kind = 0;
        else kind = SYSTEM;
        String title = null;
        try {
            CharSequence display = localLabel(context, info, language);
            if (display != null) title = display.toString().replaceAll("[\\p{Cntrl}\\p{Cf}]", "").trim();
        } catch (RuntimeException ignored) {}
        if (name.equals("org.bndroid.bill")) title = language.text("Split", "一起算", "割り勘", "정산");
        if (name.equals(NOTES)) title = language.text("Notes", "随手记", "メモ", "메모");
        if (name.equals("com.maxistar.textpad")) title = "TextPad";
        if (name.equals("com.darkempire78.opencalculator")) title = "OpenCalc";
        if (name.equals(SETTINGS)) title = language.text("Settings", "设置", "設定", "설정");
        if (is(CLOCK)) title = language.text("Clock", "时钟", "時計", "시계");
        if (is(CALENDAR)) title = language.text("Calendar", "日历", "カレンダー", "캘린더");
        if (is(FILES)) title = language.text("Files", "文件", "ファイル", "파일");
        if (name.equals("org.fossify.gallery")) title = language.text("Gallery", "图库", "ギャラリー", "갤러리");
        label = TextUtils.isEmpty(title) ? name : title;
        search = new AppSearch(label, name);
        if (kind == SYSTEM && atlasSlot() < 0 && !is(NOTES)) {
            icon = AppArtwork.forApp(name);
            if (icon == null) icon = load(info);
        }
    }

    static List<LaunchTarget> query(Context context, LauncherApps service, PreviewLanguage language) {
        List<LaunchTarget> apps = new ArrayList<>();
        for (LauncherActivityInfo item : service.getActivityList(null, Process.myUserHandle())) {
            if (item.getComponentName().getPackageName().equals("org.bndroid.home")) continue;
            apps.add(new LaunchTarget(context, item, language));
        }
        Collator sort = Collator.getInstance(language.locale);
        apps.sort((a, b) -> sort.compare(a.label, b.label));
        return apps;
    }

    String id() { return component.flattenToString(); }

    static LaunchTarget byId(List<LaunchTarget> apps, String id) {
        for (LaunchTarget item : apps) if (item.id().equals(id)) return item;
        return null;
    }

    boolean is(String... packages) {
        if (component != null)
            for (String name : packages) if (component.getPackageName().equals(name)) return true;
        return false;
    }

    static LaunchTarget find(List<LaunchTarget> apps, String... packages) {
        for (String name : packages) for (LaunchTarget item : apps) if (item.is(name)) return item;
        return null;
    }

    int atlasSlot() {
        if (kind == LIBRARY) return 4;
        if (is("com.google.android.dialer", "com.android.dialer")) return 0;
        if (is("com.google.android.apps.messaging", "com.android.messaging")) return 1;
        if (is(SETTINGS)) return 3;
        if (is("com.google.android.calculator", "com.android.calculator")) return 2;
        return -1;
    }

    private Bitmap load(LauncherActivityInfo item) {
        try {
            Drawable d = item.getIcon(320);
            if (d == null) return null;
            Bitmap out = Bitmap.createBitmap(144, 144, Bitmap.Config.ARGB_8888);
            Canvas c = new Canvas(out);
            c.drawColor(0xfffafbff);
            if (d instanceof AdaptiveIconDrawable) {
                AdaptiveIconDrawable layers = (AdaptiveIconDrawable)d;
                int inset = Math.round(144f * AdaptiveIconDrawable.getExtraInsetFraction());
                for (Drawable layer : new Drawable[]{layers.getBackground(), layers.getForeground()}) {
                    if (layer == null) continue;
                    layer.setBounds(-inset, -inset, 144 + inset, 144 + inset);
                    layer.draw(c);
                }
            } else {
                int w = Math.max(1, d.getIntrinsicWidth()), h = Math.max(1, d.getIntrinsicHeight());
                boolean full = is("org.bndroid.bill", "org.bndroid.counter", "org.bndroid.address",
                        "org.bndroid.relay", "org.bndroid.expansion");
                float fit = (full ? 148f : 119f) / Math.max(w, h);
                int x = Math.round(w * fit / 2), y = Math.round(h * fit / 2);
                d.setBounds(72 - x, 72 - y, 72 + x, 72 + y);
                d.draw(c);
            }
            return out;
        } catch (RuntimeException ignored) {
            return null;
        }
    }

    /** Each icon is a standard focusable view with an accessible name and actions. */
    static final class Tile extends View {
        private final HomeActivity home;
        private final LaunchTarget target;
        private final boolean dock;
        private final Paint p = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
        private final Path mask = new Path();
        private final RectF box = new RectF();
        private final Rect source = new Rect();
        private final android.text.TextPaint text = new android.text.TextPaint(Paint.ANTI_ALIAS_FLAG);
        private final Date now = new Date();
        private String caption;
        private int lastWidth = -1;

        Tile(HomeActivity home, LaunchTarget target, boolean dock) {
            super(home);
            this.home = home;
            this.target = target;
            this.dock = dock;
            setContentDescription(target.label);
            setFocusable(true);
            setOnClickListener(v -> home.open(target, v));
            if (target.component != null) setOnLongClickListener(v -> home.actions(target));
            text.setTextAlign(Paint.Align.CENTER);
            text.setTextSize(home.px(12));
            text.setColor(Color.WHITE);
            text.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
            text.setShadowLayer(home.px(4), 0, home.px(1), 0xc000081b);
        }

        @Override public CharSequence getAccessibilityClassName() { return Button.class.getName(); }

        @Override protected void drawableStateChanged() {
            super.drawableStateChanged();
            float scale = isPressed() ? .88f : 1f;
            animate().scaleX(scale).scaleY(scale).setDuration(isPressed() ? 85 : 165).start();
            invalidate();
        }

        @Override protected void onDraw(Canvas c) {
            float side = Math.min(home.px(dock ? 57 : 56), Math.min(getWidth() - home.px(10),
                    getHeight() - home.px(dock ? 6 : 25)));
            if (side <= 1) return;
            float cx = getWidth() * .5f;
            float y = (getHeight() - side - home.px(dock ? 0 : 19)) * .5f;
            float radius = side * .251f;
            box.set(cx - side / 2, y, cx + side / 2, y + side);
            p.setStyle(Paint.Style.FILL);
            p.setShader(null);
            p.setColor(0x2c0b1025);
            c.save();
            c.translate(0, home.px(2));
            c.drawRoundRect(box, radius, radius, p);
            c.restore();
            mask.reset();
            mask.addRoundRect(box, radius, radius, Path.Direction.CW);
            c.save();
            c.clipPath(mask);
            p.setColor(Color.WHITE);
            int slot = target.atlasSlot();
            if (slot >= 0) {
                source.set(128*slot, 0, 128*slot+128, 128);
                c.drawBitmap(home.atlas, source, box, p);
            } else if (target.kind >= 0) {
                now.setTime(System.currentTimeMillis());
                home.icons.glyph(c, target.kind, cx, y + side / 2, side, now, home.language, home.atlas);
                if (target.kind <= 1) postInvalidateDelayed(target.kind == 1 ? 1000 : 30000);
            } else if (target.is(NOTES)) {
                drawNotebook(c, side);
            } else if (target.icon != null) {
                c.drawBitmap(target.icon, null, box, p);
            } else {
                String title = target.label;
                int hue = Math.floorMod(target.component.hashCode(), 360);
                p.setShader(new LinearGradient(0, y, 0, y + side,
                        Color.HSVToColor(new float[]{hue, .6f, .98f}),
                        Color.HSVToColor(new float[]{hue, .88f, .66f}), Shader.TileMode.CLAMP));
                c.drawRect(box, p);
                p.setShader(null);
                p.setTextSize(side * .49f);
                p.setTextAlign(Paint.Align.CENTER);
                p.setTypeface(Typeface.DEFAULT_BOLD);
                c.drawText(title.substring(0, title.offsetByCodePoints(0, 1)), cx, y + side * .67f, p);
            }
            c.restore();
            p.setStyle(Paint.Style.STROKE);
            p.setStrokeWidth(home.px(isFocused() ? 2 : .5f));
            p.setColor(isFocused() ? Color.WHITE : 0x44ffffff);
            c.drawRoundRect(box, radius, radius, p);
            if (!dock) {
                if (getWidth() != lastWidth) {
                    lastWidth = getWidth();
                    float width = Math.max(1, lastWidth-home.px(4));
                    int base = home.px(12);
                    text.setTextSize(base);
                    float full = text.measureText(target.label);
                    if (full > width) text.setTextSize(Math.max(home.px(10), base*width/full));
                    caption = TextUtils.ellipsize(target.label, text, width,
                            TextUtils.TruncateAt.END).toString();
                }
                c.drawText(caption, cx, y + side + home.px(16), text);
            }
        }

        private void drawNotebook(Canvas c, float side) {
            c.save();
            c.translate(box.left, box.top);
            c.scale(side/128, side/128);
            p.setColor(0xfffffdf7);
            c.drawRect(0, 0, 128, 128, p);
            p.setShader(new LinearGradient(0, 0, 0, 34, 0xffffdf63, 0xffffac25, Shader.TileMode.CLAMP));
            c.drawRect(0, 0, 128, 34, p);
            p.setShader(null);
            p.setColor(0xfffbdadd);
            c.drawRect(23, 34, 25, 128, p);
            p.setColor(0xffd4dae5);
            for (int y = 51; y < 119; y += 17) c.drawRect(0, y, 128, y+2, p);
            c.restore();
        }
    }
}
