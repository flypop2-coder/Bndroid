package org.bndroid.preview;

import android.content.res.ColorStateList;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.Shader;
import android.graphics.Typeface;
import android.view.Gravity;
import android.view.View;
import android.widget.LinearLayout;
import android.widget.SeekBar;
import android.widget.Switch;
import android.widget.TextView;

/** Live preview of the system surfaces with the icons on Home left visible. */
final class Customize {
    private final HomeActivity home;
    private final Appearance options;
    private final LinearLayout body;
    private final LinearLayout[] buttons = new LinearLayout[4];
    private View tint;

    Customize(HomeActivity home, LinearLayout body) {
        this.home = home;
        this.body = body;
        options = home.appearance;
        LinearLayout group = new LinearLayout(home);
        String[] titles = {home.t("Light", "浅色", "ライト", "라이트"), home.t("Dark", "深色", "ダーク", "다크"),
                home.t("Clear", "透明", "クリア", "투명"), home.t("Tinted", "着色", "色合い", "색조")};
        for (int i = 0; i < titles.length; i++) {
            final int mode = i;
            LinearLayout item = new LinearLayout(home);
            item.setOrientation(LinearLayout.VERTICAL);
            item.setGravity(Gravity.CENTER);
            item.setContentDescription(titles[i]);
            item.setFocusable(true);
            item.setOnClickListener(v -> {
                options.style = mode;
                select();
                home.styleChanged(false);
            });
            View example = new Sample(mode);
            item.addView(example, home.px(45), home.px(45));
            TextView label = home.text(titles[i], 12);
            label.setSingleLine();
            label.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
            item.addView(label, -1, home.px(22));
            LinearLayout.LayoutParams size = new LinearLayout.LayoutParams(0, home.px(81), 1);
            size.setMargins(home.px(2), 0, home.px(2), 0);
            buttons[i] = item;
            group.addView(item, size);
        }
        body.addView(group, -1, -2);
        tint = slider(home.t("Hue", "色调", "色相", "색상"), 359, options.hue, true);
        slider(home.t("Glass tint", "玻璃浓度", "ガラスの濃さ", "유리 농도"), 100, options.density, false);
        select();
        toggle(home.t("Large icons", "大图标", "大きいアイコン", "큰 아이콘"), options.large,
                v -> { options.large = v; home.styleChanged(true); });
        toggle(home.t("Widgets", "小组件", "ウィジェット", "위젯"), options.widgets,
                v -> { options.widgets = v; home.styleChanged(true); });
        toggle(home.t("Reduce motion", "减弱动态效果", "視差効果を減らす", "동작 줄이기"), options.reduced,
                v -> { options.reduced = v; home.styleChanged(false); });
        TextView wallpaper = home.text(home.t("Change wallpaper", "更换壁纸", "壁紙を変更", "배경화면 변경"), 16);
        wallpaper.setBackground(home.surface(0x35e5efff, 25));
        wallpaper.setOnClickListener(v -> home.show(LaunchTarget.WALL, false));
        body.addView(wallpaper, -1, home.px(48));
    }

    private void select() {
        for (int i = 0; i < 4; ++i) {
            buttons[i].setSelected(i == options.style);
            buttons[i].setBackground(i == options.style ? home.surface(0x485ba1ff, 22) : null);
        }
        tint.setVisibility(options.style == Appearance.TINTED ? View.VISIBLE : View.GONE);
    }

    private View slider(String title, int max, int start, boolean hue) {
        LinearLayout row = new LinearLayout(home);
        row.setGravity(Gravity.CENTER_VERTICAL);
        TextView label = home.text(title, 14);
        label.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        row.addView(label, home.px(109), -2);
        SeekBar bar = new SeekBar(home);
        bar.setMax(max);
        bar.setProgress(start);
        bar.setContentDescription(title);
        bar.setThumbTintList(ColorStateList.valueOf(Color.WHITE));
        bar.setProgressTintList(ColorStateList.valueOf(hue
                ? Color.HSVToColor(new float[]{start, .75f, 1f}) : Color.WHITE));
        bar.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
            @Override public void onProgressChanged(SeekBar control, int value, boolean user) {
                if (!user) return;
                if (hue) {
                    options.hue = value;
                    control.setProgressTintList(ColorStateList.valueOf(Color.HSVToColor(new float[]{value,.75f,1f})));
                    buttons[3].getChildAt(0).invalidate();
                } else options.density = value;
                home.styleChanged(false);
            }
            @Override public void onStartTrackingTouch(SeekBar bar) {}
            @Override public void onStopTrackingTouch(SeekBar bar) {}
        });
        row.addView(bar, new LinearLayout.LayoutParams(0, -1, 1));
        body.addView(row, -1, home.px(48));
        return row;
    }

    private interface Change { void apply(boolean value); }

    private void toggle(String title, boolean checked, Change change) {
        Switch toggle = new Switch(home);
        toggle.setText(title);
        toggle.setTextSize(16);
        toggle.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        toggle.setTextColor(Color.WHITE);
        toggle.setThumbTintList(ColorStateList.valueOf(Color.WHITE));
        toggle.setTrackTintList(new ColorStateList(new int[][]{{android.R.attr.state_checked}, {}},
                new int[]{0xff31ce6b, 0x5adfe4fa}));
        toggle.setSwitchMinWidth(home.px(49));
        toggle.setChecked(checked);
        toggle.setPadding(home.px(10), 0, home.px(10), 0);
        toggle.setOnCheckedChangeListener((view, value) -> change.apply(value));
        body.addView(toggle, -1, home.px(49));
    }

    private final class Sample extends View {
        final int mode;
        final Paint pen = new Paint(Paint.ANTI_ALIAS_FLAG);
        Sample(int mode) { super(home); this.mode = mode; }
        @Override protected void onDraw(Canvas c) {
            c.save();
            c.scale(getWidth()/48f, getHeight()/48f);
            int[] top = {0xfffdffff, 0xff444858, 0x69f5faff, 0xff354253};
            int[] bottom = {0xffdae9fa, 0xff0b0b14, 0x22aac9f4, 0xff0b131c};
            pen.setShader(new LinearGradient(24, 1, 24, 47, top[mode], bottom[mode], Shader.TileMode.CLAMP));
            pen.setColor(Color.WHITE);
            pen.setStyle(Paint.Style.FILL);
            c.drawRoundRect(2,2,46,46,12,12,pen);
            pen.setShader(null);
            pen.setStyle(Paint.Style.STROKE);
            pen.setStrokeWidth(.95f);
            pen.setColor(0xa2ffffff);
            c.drawRoundRect(2,2,46,46,12,12,pen);
            pen.setStyle(Paint.Style.FILL);
            for (int i = 0; i < 8; i++) {
                pen.setColor(mode == 2 ? (i % 2 == 0 ? 0xd3ffffff : 0x93ffffff)
                        : Color.HSVToColor(198, new float[]{mode == 3 ? options.hue : i*45, .82f, 1f}));
                c.drawRoundRect(19,7,29,22,5,5,pen);
                c.rotate(45,24,24);
            }
            c.restore();
        }
    }
}
