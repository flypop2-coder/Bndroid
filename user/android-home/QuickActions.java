package org.bndroid.preview;

import android.content.ComponentName;
import android.content.pm.LauncherApps;
import android.content.pm.ShortcutInfo;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.drawable.Drawable;
import android.os.Process;
import android.os.UserHandle;

import java.util.ArrayList;
import java.util.Collections;
import java.util.HashSet;
import java.util.List;
import java.util.Set;

/** Android owns the shortcut intents. Home renders metadata and starts opaque ids through LauncherApps. */
final class QuickActions {
    private static final int KINDS = LauncherApps.ShortcutQuery.FLAG_MATCH_MANIFEST
            | LauncherApps.ShortcutQuery.FLAG_MATCH_DYNAMIC | LauncherApps.ShortcutQuery.FLAG_MATCH_PINNED;
    private static final int MAX = 4;

    static final class Action {
        final String label, id;
        final Bitmap icon;

        Action(String label, String id, Bitmap icon) {
            this.label = label;
            this.id = id;
            this.icon = icon;
        }
    }

    private static boolean eligible(ShortcutInfo item, ComponentName owner, UserHandle user) {
        return item != null && item.isEnabled() && (item.isDeclaredInManifest() || item.isDynamic() || item.isPinned())
                && owner.equals(item.getActivity()) && user.equals(item.getUserHandle())
                && owner.getPackageName().equals(item.getPackage()) && item.getId() != null
                && !item.getId().isEmpty() && item.getId().length() <= 1024 && item.getShortLabel() != null;
    }

    private static List<ShortcutInfo> entries(LauncherApps launcher, ComponentName owner, UserHandle user) {
        if (owner == null || !launcher.hasShortcutHostPermission()) return Collections.emptyList();
        LauncherApps.ShortcutQuery query = new LauncherApps.ShortcutQuery().setQueryFlags(KINDS)
                .setActivity(owner).setPackage(owner.getPackageName());
        List<ShortcutInfo> values = launcher.getShortcuts(query, user);
        List<ShortcutInfo> result = new ArrayList<>();
        if (values != null) {
            for (ShortcutInfo value : values) if (eligible(value, owner, user)) result.add(value);
        }
        result.sort((a, b) -> {
            int first = Boolean.compare(b.isDeclaredInManifest(), a.isDeclaredInManifest());
            return first != 0 ? first : Integer.compare(a.getRank(), b.getRank());
        });
        return result;
    }

    private static Bitmap icon(LauncherApps launcher, ShortcutInfo item) {
        try {
            Drawable source = launcher.getShortcutIconDrawable(item, 320);
            if (source != null) {
                Bitmap graphic = Bitmap.createBitmap(80, 80, Bitmap.Config.ARGB_8888);
                source.setBounds(0, 0, 80, 80);
                source.draw(new Canvas(graphic));
                return graphic;
            }
        } catch (RuntimeException unavailable) {
            // A removed package or an invalid resource must not break the launcher's own actions.
        }
        return null;
    }

    private static String label(ShortcutInfo item) {
        return item.getShortLabel().toString().replaceAll("[\\p{Cntrl}\\p{Cf}]", " ").trim();
    }

    static List<Action> query(LauncherApps launcher, ComponentName owner) {
        try {
            List<Action> result = new ArrayList<>();
            Set<String> ids = new HashSet<>();
            for (ShortcutInfo item : entries(launcher, owner, Process.myUserHandle())) {
                String title = label(item);
                if (title.isEmpty() || title.length() > 160 || !ids.add(item.getId())) continue;
                result.add(new Action(title, item.getId(), icon(launcher, item)));
                if (result.size() == MAX) break;
            }
            return result;
        } catch (RuntimeException unavailable) {
            return Collections.emptyList();
        }
    }

    static boolean open(LauncherApps launcher, ComponentName owner, Action action) {
        try {
            for (ShortcutInfo item : entries(launcher, owner, Process.myUserHandle())) {
                if (action.id.equals(item.getId()) && action.label.equals(label(item))) {
                    launcher.startShortcut(item, null, null);
                    return true;
                }
            }
        } catch (RuntimeException unavailable) {
            // Restarting an unresolvable shortcut as the main activity would hide the failure.
        }
        return false;
    }
}
