package org.bndroid.preview;

import java.util.Locale;
import java.util.regex.Pattern;

/** Match a small MediaStore selection grammar against immutable photo rows.
 * No application-supplied SQL or path is evaluated by the filesystem. */
final class AlbumFilter {
    private static final Pattern EQUAL = Pattern.compile(
            "(_id|_data|_display_name|mime_type|bucket_id|relative_path|media_type|is_pending|is_trashed)\\s*=\\s*(\\?|[0-9]{1,15})");

    static boolean matches(String selection, String[] args, int id, String path, String mime) {
        int n = args == null ? 0 : args.length;
        if (selection == null || selection.trim().isEmpty()) return n == 0;
        if (selection.length() > 4096 || n > 128) return false;
        for (int i = 0; i < n; i++) if (args[i] == null || args[i].length() > 512) return false;
        String where = selection.trim().toLowerCase(Locale.ROOT).replaceAll("\\s+", " ");
        if (where.startsWith("(") && where.endsWith(")") && where.indexOf(')') == where.length() - 1)
            where = where.substring(1, where.length() - 1).trim();
        String lower = path.toLowerCase(Locale.ROOT);
        if (where.equals("_data like ? and _data not like ?"))
            return n == 2 && like(lower, args[0]) && !like(lower, args[1]);
        if (where.startsWith("_data like ?")) {
            String[] alternatives = where.split(" or ", -1);
            if (n != alternatives.length) return false;
            boolean hit = false;
            for (int i = 0; i < n; i++) {
                if (!alternatives[i].equals("_data like ?")) return false;
                hit |= like(lower, args[i]);
            }
            return hit;
        }
        int index = 0;
        for (String clause : where.split(" and ", -1)) {
            java.util.regex.Matcher equal = EQUAL.matcher(clause);
            if (!equal.matches()) return false;
            String expected = equal.group(2);
            if ("?".equals(expected)) {
                if (index == n) return false;
                expected = args[index++];
            }
            String actual;
            switch (equal.group(1)) {
                case "_id": actual = Integer.toString(id); break;
                case "_data": actual = path; break;
                case "_display_name": actual = path.substring(path.lastIndexOf('/') + 1); break;
                case "mime_type": actual = mime; break;
                case "bucket_id": actual = Integer.toString(bucket(path)); break;
                case "relative_path": actual = "Pictures/Bndroid/"; break;
                case "media_type": actual = "1"; break;
                default: actual = "0";
            }
            if (!actual.equals(expected)) return false;
        }
        return index == n;
    }

    // SQL LIKE on short ASCII guest paths. Percent and underscore are the
    // only wildcards. Keep expansion bounded even for repeated wildcards.
    private static boolean like(String value, String pattern) {
        String p = pattern.toLowerCase(Locale.ROOT);
        int i = 0, j = 0, star = -1, retry = 0;
        while (i < value.length()) {
            if (j < p.length() && (p.charAt(j) == '_' || p.charAt(j) == value.charAt(i))) {
                i++;
                j++;
            } else if (j < p.length() && p.charAt(j) == '%') {
                star = j++;
                retry = i;
            } else if (star >= 0) {
                j = star + 1;
                i = ++retry;
            } else return false;
        }
        while (j < p.length() && p.charAt(j) == '%') j++;
        return j == p.length();
    }

    static int bucket(String file) {
        return file.substring(0, file.lastIndexOf('/')).toLowerCase(Locale.ROOT).hashCode();
    }

    private AlbumFilter() {}
}
