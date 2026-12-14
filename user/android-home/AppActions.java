package org.bndroid.preview;

import android.app.Dialog;
import android.content.res.ColorStateList;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Typeface;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.RippleDrawable;
import android.text.TextUtils;
import android.view.Gravity;
import android.view.View;
import android.view.Window;
import android.view.WindowManager;
import android.widget.LinearLayout;
import android.widget.FrameLayout;
import android.widget.ScrollView;
import android.widget.ImageView;
import android.widget.TextView;

/** A long press identifies the exact app and offers reversible launcher actions. */
final class AppActions extends Dialog {
    private final HomeActivity home;
    private final LinearLayout body;
    private static final int ADD = 0, FIRST = 1, REMOVE = 2, INFO = 3, OPEN = 4, EDIT = 5;

    AppActions(HomeActivity owner, LaunchTarget app, boolean fixed, int index) {
        super(owner, android.R.style.Theme_Material_Dialog_NoActionBar);
        home = owner;
        requestWindowFeature(Window.FEATURE_NO_TITLE);
        setCanceledOnTouchOutside(true);
        Window window = getWindow();
        window.setBackgroundDrawable(new ColorDrawable(Color.TRANSPARENT));
        window.setDimAmount(.32f);
        window.addFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND);
        window.setGravity(Gravity.CENTER);
        body = new LinearLayout(owner);
        body.setOrientation(LinearLayout.VERTICAL);
        body.setPadding(px(10), px(11), px(10), px(10));
        body.setAccessibilityPaneTitle(app.label);
        LinearLayout header = new LinearLayout(home);
        header.setGravity(Gravity.CENTER_VERTICAL);
        View tile = new LaunchTarget.Tile(home, app, true);
        tile.setFocusable(false);
        tile.setClickable(false);
        tile.setLongClickable(false);
        tile.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        header.addView(tile, px(70), px(73));
        LinearLayout title = new LinearLayout(home);
        title.setOrientation(LinearLayout.VERTICAL);
        title.setPadding(px(4), 0, px(6), 0);
        TextView label = line(app.label, 18);
        label.setTypeface(Typeface.DEFAULT_BOLD);
        label.setSingleLine();
        label.setEllipsize(TextUtils.TruncateAt.END);
        title.addView(label, -1, -2);
        TextView pkg = line(app.component.getPackageName(), 12);
        pkg.setTextColor(0xffc8d6f1);
        pkg.setMaxLines(3);
        pkg.setEllipsize(TextUtils.TruncateAt.MIDDLE);
        pkg.setPadding(0, px(1), 0, 0);
        title.addView(pkg, -1, -2);
        header.addView(title, new LinearLayout.LayoutParams(0, -2, 1));
        body.addView(header, -1, -2);
        if (!fixed && index != 0) {
            action(index < 0 ? ADD : FIRST, index < 0
                    ? home.t("Add to Home", "添加到桌面", "ホームに追加", "홈에 추가")
                    : home.t("Move to front", "移到最前", "先頭に移動", "맨 앞으로 이동"),
                    () -> home.favorite(app, true));
        }
        if (!fixed && index >= 0) {
            action(EDIT, home.t("Edit Home Screen", "编辑主屏幕", "ホーム画面を編集", "홈 화면 편집"),
                    () -> home.desktop.edit.begin(app));
            action(REMOVE, home.t("Remove from Home", "从桌面移除", "ホームから削除", "홈에서 삭제"),
                    () -> home.favorite(app, false));
        }
        action(INFO, home.t("App info", "应用信息", "アプリ情報", "앱 정보"), () -> home.details(app));
        action(OPEN, home.t("Open", "打开", "開く", "열기"), () -> home.open(app, owner.root));
        ScrollView menu = new ScrollView(owner);
        menu.setClipToOutline(true);
        menu.setBackground(home.surface(0xf322304a, 27));
        menu.setOverScrollMode(View.OVER_SCROLL_IF_CONTENT_SCROLLS);
        menu.addView(body, new FrameLayout.LayoutParams(-1, -2));
        setContentView(menu);
        // Append below the stable launcher controls. Package lookups and icon
        // decoding run on Home's worker and never outlive the visible dialog.
        home.worker.execute(() -> {
            java.util.List<QuickActions.Action> shortcuts = QuickActions.query(home.launcher, app.component);
            home.runOnUiThread(() -> {
                if (!isShowing() || home.isDestroyed() || shortcuts.isEmpty()) return;
                TextView heading = line(home.t("App shortcuts", "应用快捷操作", "ショートカット", "앱 바로가기"), 13);
                heading.setTextColor(0xffb8cbed);
                heading.setPadding(px(12), px(15), px(12), px(5));
                heading.setAccessibilityHeading(true);
                body.addView(heading, -1, -2);
                for (QuickActions.Action item : shortcuts) shortcut(app, item);
            });
        });
    }

    private void shortcut(LaunchTarget app, QuickActions.Action item) {
        LinearLayout row = new LinearLayout(home);
        row.setGravity(Gravity.CENTER_VERTICAL);
        row.setPadding(px(10), 0, px(14), 0);
        row.setContentDescription(item.label);
        row.setFocusable(true);
        row.setBackground(new RippleDrawable(ColorStateList.valueOf(0x35e0f8ff),
                home.surface(0x1a9ebafb, 16), null));
        if (item.icon != null) {
            ImageView image = new ImageView(home);
            image.setImageBitmap(item.icon);
            image.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
            row.addView(image, px(32), px(32));
        } else {
            TextView glyph = home.text("↗", 19);
            glyph.setBackground(home.surface(0x556a91e9, 10));
            glyph.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
            row.addView(glyph, px(32), px(32));
        }
        TextView text = line(item.label, 16);
        text.setSingleLine();
        text.setEllipsize(TextUtils.TruncateAt.END);
        text.setPadding(px(12), 0, 0, 0);
        text.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        row.addView(text, new LinearLayout.LayoutParams(0, -1, 1));
        row.setOnClickListener(v -> {
            dismiss();
            home.shortcut(app, item);
        });
        LinearLayout.LayoutParams box = new LinearLayout.LayoutParams(-1, px(52));
        box.topMargin = px(5);
        body.addView(row, box);
    }

    private int px(float dp) { return home.px(dp); }

    @Override protected void onStart() {
        super.onStart();
        int width = home.getWindowManager().getCurrentWindowMetrics().getBounds().width();
        getWindow().setLayout(Math.min(width - px(40), px(316)), WindowManager.LayoutParams.WRAP_CONTENT);
    }

    private TextView line(String value, int size) {
        TextView line = home.text(value, size);
        line.setGravity(Gravity.START | Gravity.CENTER_VERTICAL);
        return line;
    }

    private void action(int kind, String value, Runnable run) {
        LinearLayout row = new LinearLayout(home);
        row.setGravity(Gravity.CENTER_VERTICAL);
        row.setContentDescription(value);
        row.setFocusable(true);
        row.setPadding(px(16), 0, px(14), 0);
        row.setBackground(new RippleDrawable(ColorStateList.valueOf(0x3ccee9ff),
                home.surface(kind == OPEN ? 0xe33468ce : 0x14d6e5ff, 16), null));
        row.setOnClickListener(v -> {
            dismiss();
            run.run();
        });
        int ink = kind == REMOVE ? 0xffffa49c : Color.WHITE;
        TextView title = line(value, 16);
        title.setTextColor(ink);
        title.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        row.addView(title, new LinearLayout.LayoutParams(0, -1, 1));
        row.addView(new View(home) {
            final Paint brush = new Paint(Paint.ANTI_ALIAS_FLAG);
            @Override protected void onDraw(Canvas c) {
                c.scale(getWidth()/24f, getHeight()/24f);
                brush.setStyle(Paint.Style.STROKE);
                brush.setStrokeCap(Paint.Cap.ROUND);
                brush.setStrokeJoin(Paint.Join.ROUND);
                brush.setStrokeWidth(2);
                brush.setColor(ink);
                if (kind == OPEN) {
                    c.drawLine(6, 18, 18, 6, brush);
                    c.drawLine(6, 6, 18, 6, brush);
                    c.drawLine(18, 6, 18, 18, brush);
                } else if (kind == EDIT) {
                    for (int y = 4; y <= 14; y += 10) for (int x = 4; x <= 14; x += 10)
                        c.drawRoundRect(x, y, x+6, y+6, 2, 2, brush);
                } else if (kind == FIRST) {
                    c.drawLine(12, 20, 12, 8, brush);
                    c.drawLine(6, 14, 12, 8, brush);
                    c.drawLine(18, 14, 12, 8, brush);
                    c.drawLine(5, 3.5f, 19, 3.5f, brush);
                } else {
                    c.drawCircle(12, 12, 9, brush);
                    if (kind == INFO) {
                        c.drawPoint(12, 8, brush);
                        c.drawLine(12, 12, 12, 16, brush);
                    } else {
                        c.drawLine(8, 12, 16, 12, brush);
                        if (kind == ADD) c.drawLine(12, 8, 12, 16, brush);
                    }
                }
            }
        }, px(22), px(22));
        LinearLayout.LayoutParams box = new LinearLayout.LayoutParams(-1, px(51));
        box.topMargin = px(5);
        body.addView(row, box);
    }
}
