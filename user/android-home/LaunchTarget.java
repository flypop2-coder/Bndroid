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
    static final String DEVICE = "org.bndroid.device";
    static final String NOTES = "org.bndroid.notes";
    static final String SETTINGS = "com.android.settings";
    static final String[] CLOCK = {"com.google.android.deskclock", "com.android.deskclock"};
    static final String[] CALENDAR = {"com.google.android.calendar", "com.android.calendar"};
    static final String[] CAMERA = {"com.android.camera2", "com.google.android.GoogleCamera", "com.android.camera"};
    static final String[] FILES = {"com.android.fileexplorer","com.mi.android.globalFileexplorer",
                                   "com.google.android.documentsui", "com.android.documentsui",
                                   "com.google.android.apps.nbu.files"};
    static final int SYSTEM = -1, WALL = 2, LANGUAGE = 3, LIBRARY = 4, PREVIEW = 5, STYLE = 6, TOOLS = 7;
    static final int TIMER = 8, WORLD = 9, UNITS = 10;

    final ComponentName component;
    final String label;
    final int kind;
    final AppSearch search;
    final boolean installedByUser;
    final int category;
    private Bitmap icon;

    LaunchTarget(int kind, String label) {
        this.component = null;
        String keyword;
        switch (kind) {
            case WALL: keyword = "wallpaper"; break;
            case LANGUAGE: keyword = "language"; break;
            case STYLE: keyword = "customize"; break;
            case TIMER: keyword = "timer"; break;
            case WORLD: keyword = "world"; break;
            case UNITS: keyword = "convert"; break;
            default: keyword = "library";
        }
        this.search = new AppSearch(label, keyword);
        this.installedByUser = false;
        this.category = android.content.pm.ApplicationInfo.CATEGORY_UNDEFINED;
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
        category = info.getApplicationInfo().category;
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
        if (name.equals(DEVICE)) title = component.getClassName().equals(DEVICE+".CameraActivity")
                ? language.text("Camera", "相机", "カメラ", "카메라")
                : language.text("Essentials", "随身工具", "ツール", "도구");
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
        List<LauncherActivityInfo> visible;
        try { visible = service.getActivityList(null, Process.myUserHandle()); }
        catch (RuntimeException denied) { return apps; }
        for (LauncherActivityInfo item : visible) {
            if (Thread.currentThread().isInterrupted()) break;
            try {
                if (item.getComponentName().getPackageName().equals("org.bndroid.home")) continue;
                apps.add(new LaunchTarget(context, item, language));
            } catch (RuntimeException removed) { /* Package changed during refresh. */ }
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
        for (String name : packages) for (LaunchTarget item : apps)
            if (item.is(name) && (!name.equals(DEVICE)
                    || item.component.getClassName().equals(DEVICE+".DeviceActivity"))) return item;
        return null;
    }

    static LaunchTarget camera(List<LaunchTarget> apps, boolean preview) {
        LaunchTarget own = byId(apps, DEVICE+"/"+DEVICE+".CameraActivity");
        return own != null || preview ? own : find(apps, CAMERA);
    }

    int atlasSlot() {
        if (kind == LIBRARY) return 4;
        if (is("com.google.android.dialer", "com.android.dialer", "com.android.contacts")) return 0;
        if (is("com.google.android.apps.messaging", "com.android.messaging", "com.android.mms")) return 1;
        if (is(SETTINGS)) return 3;
        if (is("com.google.android.calculator", "com.android.calculator", "com.miui.calculator")) return 2;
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
        private final boolean dock, desktop;
        private final Paint layer = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final int[] position = new int[2];
        private LinearGradient rim, sheen;
        private float previousSide;
        private final Paint p = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
        private final Path mask = new Path();
        private final RectF box = new RectF();
        private final Rect source = new Rect();
        private final android.text.TextPaint text = new android.text.TextPaint(Paint.ANTI_ALIAS_FLAG);
        private final Date now = new Date();
        private String caption;
        private int lastWidth = -1;
        boolean editing;

        Tile(HomeActivity home, LaunchTarget target, boolean dock) {
            this(home, target, dock, false);
        }

        Tile(HomeActivity home, LaunchTarget target, boolean dock, boolean desktop) {
            super(home);
            this.desktop = desktop;
            this.home = home;
            this.target = target;
            this.dock = dock;
            setContentDescription(target.label);
            setFocusable(true);
            setOnClickListener(v -> home.open(target, v));
            if (target.component != null) setOnLongClickListener(v -> home.actions(target));
            else if (desktop) setOnLongClickListener(v -> { home.show(STYLE, false); return true; });
            text.setTextAlign(Paint.Align.CENTER);
            text.setTextSize(home.px(12));
            text.setColor(Color.WHITE);
            text.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
            text.setShadowLayer(home.px(2), 0, home.px(.7f), 0xe800061e);
        }

        Rect iconBounds() {
            if (box.isEmpty()) return new Rect(0, 0, getWidth(), getHeight());
            Rect r = new Rect();
            box.round(r);
            return r;
        }

        @Override public CharSequence getAccessibilityClassName() { return Button.class.getName(); }

        @Override protected void drawableStateChanged() {
            super.drawableStateChanged();
            if (home != null) home.motion.press(this, isPressed());
            invalidate();
        }

        @Override protected void onDraw(Canvas c) {
            boolean large = desktop && home.appearance.large;
            boolean label = !dock && !large;
            float side = Math.min(home.px(large ? 69 : 59), Math.min(getWidth() - home.px(large ? 6 : 10),
                    getHeight() - home.px(label ? 23 : 8)));
            if (side <= 1) return;
            float cx = getWidth() * .5f;
            float y = (getHeight() - side - home.px(label ? 19 : 0)) * .5f;
            float radius = side * .239f;
            box.set(cx - side / 2, y, cx + side / 2, y + side);
            p.setStyle(Paint.Style.FILL);
            p.setShader(null);
            Glass.shape(mask, box, radius);
            p.setColor(0x39030b28);
            c.save();
            c.translate(0, home.px(2));
            c.drawPath(mask, p);
            c.restore();
            c.save();
            c.clipPath(mask);
            p.setColor(Color.WHITE);
            if (home.appearance.style == Appearance.CLEAR) {
                getLocationInWindow(position);
                home.wall.drawGlass(c, box, radius, position[0], position[1], 0xff1d2c5a, 27);
            }
            if (home.appearance.style != Appearance.LIGHT) {
                home.appearance.finish(layer);
                c.saveLayer(box, layer);
            }
            int slot = target.atlasSlot();
            if (slot >= 0) {
                source.set(128*slot, 0, 128*slot+128, 128);
                c.drawBitmap(home.atlas, source, box, p);
            } else if (target.kind == STYLE || target.kind >= TIMER && target.kind <= UNITS) {
                int id = target.kind == STYLE ? ToolArtwork.STYLE : target.kind - TIMER;
                home.artwork.draw(c, id, cx, y + side / 2, side);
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
            if (home.appearance.style != Appearance.LIGHT) c.restore();
            if (side != previousSide || rim == null) {
                previousSide = side;
                rim = new LinearGradient(box.left, y, box.right, y+side,
                        new int[]{0xeaffffff, 0x59ffffff, 0x2bffffff, 0x72e7ebff, 0xb3ffffff},
                        new float[]{0, .28f, .52f, .84f, 1}, Shader.TileMode.CLAMP);
                sheen = new LinearGradient(cx, y, cx, y + side,
                        new int[]{0x37ffffff, 0x09ffffff, 0x00000000, 0x08032550, 0x19ffffff},
                        new float[]{0, .28f, .56f, .95f, 1}, Shader.TileMode.CLAMP);
            }
            p.setColor(Color.WHITE);
            p.setShader(sheen);
            c.drawRect(box, p);
            c.restore();
            p.setStyle(Paint.Style.STROKE);
            p.setStrokeWidth(Math.max(1, side*(isFocused() ? .045f : .012f)));
            p.setShader(isFocused() ? null : rim);
            c.drawPath(mask, p);
            p.setShader(null);
            if (editing) {
                float unit = home.px(1), r = 10*unit;
                float x = box.left + 3*unit, top = box.top + 3*unit;
                p.setStyle(Paint.Style.FILL);
                p.setColor(0x500d1931);
                c.drawCircle(x, top + 1.5f*unit, r, p);
                p.setColor(0xf5f2f5fc);
                c.drawCircle(x, top, r, p);
                p.setColor(0xff313949);
                for (int row = -1; row <= 1; row++)
                    for (int col = -1; col <= 1; col += 2)
                        c.drawCircle(x + col*2.2f*unit, top + row*4.1f*unit, 1.35f*unit, p);
            }
            if (label) {
                if (getWidth() != lastWidth) {
                    lastWidth = getWidth();
                    float width = Math.max(1, lastWidth-home.px(4));
                    int base = home.px(12.5f);
                    text.setTextSize(base);
                    float full = text.measureText(target.label);
                    if (full > width) text.setTextSize(Math.max(home.px(10), base*width/full));
                    caption = TextUtils.ellipsize(target.label, text, width,
                            TextUtils.TruncateAt.END).toString();
                }
                // A narrow second shadow protects thin strokes over bright surf and snow.
                text.setColor(0x59041330);
                c.drawText(caption, cx, y + side + home.px(16.4f), text);
                text.setColor(Color.WHITE);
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
