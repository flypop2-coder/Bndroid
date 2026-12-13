import android.content.ComponentName;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ActivityInfo;
import android.os.Parcel;

import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.regex.Pattern;

/** Unambiguous package-directed activities in the installed manifest. */
final class ActivityRoutes {
    private static final int MAX_ACTIONS = 256, MAX_ROUTES = 16, MAX_BYTES = 65536;
    private static final Pattern ACTION = Pattern.compile("[A-Za-z][A-Za-z0-9_.$-]*");

    private static final class Match {
        final String name;
        final IntentFilter filter;

        Match(String name, IntentFilter filter) {
            this.name = name;
            this.filter = filter;
        }
    }

    // A null entry is ambiguous. Count ALL matching declarations before
    // intersecting with the task allowlist, including aliases and other processes.
    private final Map<String, Match> matches = new LinkedHashMap<>();
    private boolean overflow;

    void collect(ActivityInfo info, IntentFilter filter) {
        if (overflow || !filter.hasCategory(Intent.CATEGORY_DEFAULT)) return;
        for (int i = 0; i < filter.countActions(); ++i) {
            String action = filter.getAction(i);
            if (action == null || action.length() > 255 || Intent.ACTION_MAIN.equals(action)
                    || !ACTION.matcher(action).matches()
                    || filter.match(action, null, null, null, null, "bndroid") < 0) continue;
            Match previous = matches.get(action);
            if (!matches.containsKey(action)) {
                if (matches.size() == MAX_ACTIONS) {
                    overflow = true;
                    matches.clear();
                    return;
                }
                matches.put(action, new Match(info.name, filter));
            } else if (previous != null) {
                if (!previous.name.equals(info.name)) matches.put(action, null);
                else if (previous.filter.getPriority() < filter.getPriority())
                    matches.put(action, new Match(info.name, filter));
            }
        }
    }

    int write(Parcel data, List<ActivityInfo> eligible) throws Exception {
        int start = data.dataPosition(), count = 0;
        for (Map.Entry<String, Match> pair : matches.entrySet()) {
            Match match = pair.getValue();
            if (match == null) continue;
            for (ActivityInfo target : eligible) {
                if (!match.name.equals(target.name)) continue;
                ComponentName component = new ComponentName(target.packageName, target.name);
                Intent query = new Intent(pair.getKey()).setPackage(target.packageName);
                Parcel row = Parcel.obtain();
                try {
                    // Query, launch and delivery each have a different Android wire shape.
                    // Only the final one can contain the manager-selected ComponentName.
                    SessionCatalog.resolution(row, query, SessionCatalog.ACTION, target,
                            new IntentFilter(match.filter));
                    TaskStage.filter(row, new Intent(query), false);
                    TaskStage.filter(row, new Intent(query).setComponent(component), false);
                    if (row.dataSize() + data.dataPosition() - start > MAX_BYTES) continue;
                    data.appendFrom(row, 0, row.dataSize());
                    if (++count == MAX_ROUTES) return count;
                } finally {
                    row.recycle();
                }
            }
        }
        return count;
    }
}
