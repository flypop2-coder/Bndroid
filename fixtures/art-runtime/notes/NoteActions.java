package org.bndroid.notes;

import android.content.Intent;
import android.content.pm.ShortcutInfo;
import android.content.pm.ShortcutManager;
import android.graphics.drawable.Icon;
import android.os.Build;

import java.util.ArrayList;

/** Publish only actions available in this temporary SDK session. Static shortcuts
 *  would force a fresh task, losing the editor's unsaved text and selection. */
final class NoteActions {
    private static final String HISTORY = "org.bndroid.notes.FIND_VERSION";
    private static final String IMPORT = "org.bndroid.notes.IMPORT";
    private static final String HISTORY_ID = "find-version";
    private static final String IMPORT_ID = "import-files";

    private static ShortcutInfo action(NoteActivity owner, String id, String name, int title, int icon, int rank) {
        return new ShortcutInfo.Builder(owner, id)
                .setActivity(owner.getComponentName())
                .setShortLabel(owner.getString(title))
                .setIcon(Icon.createWithResource(owner, icon))
                .setIntent(new Intent(owner, NoteActivity.class).setAction(name)
                        .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP))
                .setRank(rank)
                .build();
    }

    static void publish(NoteActivity owner, boolean hasHistory) {
        try {
            ShortcutManager service = owner.getSystemService(ShortcutManager.class);
            if (service == null || service.isRateLimitingActive()) return;
            ArrayList<ShortcutInfo> actions = new ArrayList<>();
            if (hasHistory && Build.VERSION.SDK_INT >= 31)
                actions.add(action(owner, HISTORY_ID, HISTORY, R.string.search_title, R.drawable.revisions, 0));
            if (BuildConfig.PICKER)
                actions.add(action(owner, IMPORT_ID, IMPORT, R.string.pick_files, R.drawable.import_files, actions.size()));
            service.setDynamicShortcuts(actions);
        } catch (RuntimeException unavailable) {
            // The editor and document picker do not depend on a shortcut host.
        }
    }

    static int view(Intent intent) {
        if (intent == null || intent.getData() != null || intent.getType() != null) return 0;
        if (HISTORY.equals(intent.getAction()) && Build.VERSION.SDK_INT >= 31) return R.id.find_versions;
        if (IMPORT.equals(intent.getAction()) && BuildConfig.PICKER) return R.id.pick_files;
        return 0;
    }

    private NoteActions() {}
}
