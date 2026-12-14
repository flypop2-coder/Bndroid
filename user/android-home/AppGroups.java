package org.bndroid.preview;

import android.content.pm.ApplicationInfo;
import android.graphics.Typeface;
import android.view.Gravity;
import android.view.View;
import android.widget.LinearLayout;
import android.widget.TextView;
import java.util.ArrayList;
import java.util.List;

/** No Usage Access or package history. Sort into shelves from the local launcher catalogue. */
final class AppGroups {
    private final HomeActivity home;
    private final LinearLayout parent;
    private final String[] names;
    private LinearLayout row;
    private int columns;

    AppGroups(HomeActivity home, LinearLayout parent, List<LaunchTarget> apps) {
        this.home = home;
        this.parent = parent;
        names = new String[] {
            home.t("Added", "已添加", "追加したアプリ", "추가한 앱"),
            home.t("Productivity", "效率", "仕事効率化", "생산성"),
            home.t("Social", "社交", "SNS", "소셜"),
            home.t("Photo & Video", "摄影与视频", "写真とビデオ", "사진 및 비디오"),
            home.t("Utilities", "工具", "ユーティリティ", "유틸리티"),
            home.t("Entertainment", "娱乐", "エンタメ", "엔터테인먼트"),
            home.t("Games", "游戏", "ゲーム", "게임"),
            home.t("Information", "信息", "情報", "정보"),
            home.t("Other", "其他", "その他", "기타")
        };
        List<List<LaunchTarget>> groups = new ArrayList<>();
        for (String name : names) groups.add(new ArrayList<>());
        for (LaunchTarget item : apps) groups.get(group(item)).add(item);
        // Keep sparse groups together to avoid a page of one-icon boxes.
        List<LaunchTarget> other = groups.get(names.length-1);
        for (int i = 1; i < names.length-1; i++) {
            if (groups.get(i).size() == 1) {
                other.addAll(groups.get(i));
                groups.get(i).clear();
            }
        }
        for (int i = 0; i < groups.size(); i++) {
            List<LaunchTarget> group = groups.get(i);
            if (!group.isEmpty()) box(names[i],group);
        }
    }

    private static int group(LaunchTarget item) {
        if (item.is(LaunchTarget.NOTES) || item.is(LaunchTarget.FILES) || item.is(LaunchTarget.CALENDAR)) return 1;
        if (item.installedByUser) return 0;
        if (item.is(LaunchTarget.CLOCK) || item.is(LaunchTarget.SETTINGS)
                || item.is("com.google.android.calculator","com.android.calculator","com.android.vending")) return 4;
        if (item.is("com.google.android.gm","com.google.android.apps.docs")) return 1;
        if (item.is("com.android.dialer","com.google.android.dialer","com.android.messaging",
                "com.google.android.apps.messaging","com.google.android.contacts","com.android.contacts")) return 2;
        if (item.is("com.google.android.apps.photos","com.android.camera","com.android.camera2",
                "com.google.android.GoogleCamera")) return 3;
        if (item.is("com.android.chrome","com.google.android.googlequicksearchbox","com.google.android.apps.maps")) return 7;
        switch (item.category) {
        case ApplicationInfo.CATEGORY_PRODUCTIVITY: return 1;
        case ApplicationInfo.CATEGORY_SOCIAL: return 2;
        case ApplicationInfo.CATEGORY_IMAGE: return 3;
        case ApplicationInfo.CATEGORY_VIDEO: case ApplicationInfo.CATEGORY_AUDIO: return 5;
        case ApplicationInfo.CATEGORY_GAME: return 6;
        case ApplicationInfo.CATEGORY_MAPS: case ApplicationInfo.CATEGORY_NEWS: return 7;
        default: return 8;
        }
    }

    private void box(String title,List<LaunchTarget> apps) {
        if (columns++ % 2 == 0) {
            row = new LinearLayout(home);
            row.setWeightSum(2);
            parent.addView(row,-1,-2);
        }
        LinearLayout column = new LinearLayout(home);
        column.setOrientation(LinearLayout.VERTICAL);
        LinearLayout.LayoutParams width = new LinearLayout.LayoutParams(0,-2,1);
        width.setMargins(home.px(4),home.px(3),home.px(4),home.px(5));
        row.addView(column,width);
        LinearLayout group = new LinearLayout(home);
        group.setOrientation(LinearLayout.VERTICAL);
        group.setGravity(Gravity.TOP);
        group.setPadding(home.px(5),home.px(5),home.px(5),home.px(5));
        group.setBackground(home.surface(0x3bcaddf7,31));
        column.addView(group,-1,home.px(144));
        build(group, title, apps, false);
        TextView caption = home.text(title,13);
        caption.setSingleLine();
        caption.setAccessibilityHeading(true);
        caption.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        column.addView(caption,-1,home.px(28));
        if (apps.size() > 4) {
            caption.setFocusable(true);
            caption.setOnClickListener(v -> build(group,title,apps,!group.isActivated()));
        }
    }

    private void build(LinearLayout group, String title, List<LaunchTarget> apps, boolean expanded) {
        group.setActivated(expanded);
        group.removeAllViews();
        int slots = expanded ? apps.size() : Math.min(4,apps.size());
        for (int y = 0; y < slots; y += 2) {
            LinearLayout pair = new LinearLayout(home);
            pair.setWeightSum(2);
            for (int i = y; i < Math.min(y+2,slots); ++i) {
                boolean more = i == 3 && !expanded && apps.size() > 4;
                View item = more ? preview(group,title,apps) : new LaunchTarget.Tile(home,apps.get(i),true);
                pair.addView(item,new LinearLayout.LayoutParams(0,-1,1));
            }
            group.addView(pair,-1,home.px(67));
        }
        group.getLayoutParams().height = home.px(10+67*Math.max(2,(slots+1)/2));
        group.requestLayout();
        if (expanded) {
            group.announceForAccessibility(title);
            group.post(() -> group.requestRectangleOnScreen(
                    new android.graphics.Rect(0,0,group.getWidth(),home.px(185)),false));
        }
    }

    private View preview(LinearLayout group, String title, List<LaunchTarget> apps) {
        LinearLayout button = new LinearLayout(home);
        button.setOrientation(LinearLayout.VERTICAL);
        button.setGravity(Gravity.CENTER);
        button.setPadding(home.px(2),home.px(4),home.px(2),home.px(4));
        button.setContentDescription(title+" · "+apps.size());
        button.setFocusable(true);
        button.setOnClickListener(v -> build(group,title,apps,true));
        for (int y=3; y<7; y+=2) {
            LinearLayout pair = new LinearLayout(home);
            pair.setWeightSum(2);
            for (int i=y; i<Math.min(apps.size(), y+2); i++) {
                View icon = new LaunchTarget.Tile(home,apps.get(i),true);
                icon.setClickable(false);
                icon.setLongClickable(false);
                icon.setFocusable(false);
                icon.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
                icon.setContentDescription(null);
                pair.addView(icon,new LinearLayout.LayoutParams(0,-1,1));
            }
            button.addView(pair,new LinearLayout.LayoutParams(-1,0,1));
        }
        return button;
    }
}
