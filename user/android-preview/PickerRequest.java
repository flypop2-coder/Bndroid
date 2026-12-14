package org.bndroid.preview;

import java.util.ArrayList;
import java.util.LinkedHashSet;
import java.util.Locale;

/** Selection and MIME rules, independent of the display and Android parcel format. */
final class PickerRequest {
    static final String CREATE = "android.intent.action.CREATE_DOCUMENT";
    static final String OPEN = "android.intent.action.OPEN_DOCUMENT";
    static final String GET = "android.intent.action.GET_CONTENT";
    static final String PHOTO = "android.provider.action.PICK_IMAGES";
    static final String PICK = "android.intent.action.PICK";

    final String kind;
    final int limit;
    final int[] slots;
    String title, mime;
    final LinkedHashSet<Integer> selected = new LinkedHashSet<>();

    private PickerRequest(String kind, int limit, ArrayList<Integer> accepted) {
        this.kind = kind;
        this.limit = limit;
        slots = new int[accepted.size()];
        for (int i = 0; i < slots.length; ++i) slots[i] = accepted.get(i);
    }

    static boolean matches(String requested, String type) {
        if (requested == null || requested.length() > 127) return false;
        String value = requested.toLowerCase(Locale.ROOT);
        return "*/*".equals(value) || type.equals(value)
                || (value.endsWith("/*") && value.indexOf('/') == value.length() - 2
                    && type.startsWith(value.substring(0, value.length() - 1)));
    }

    static PickerRequest filter(String action, String mime, String[] types, boolean multiple,
                                int photoMax, String[] available) {
        boolean photo = PHOTO.equals(action), pick = PICK.equals(action);
        if (!photo && !pick && !OPEN.equals(action) && !GET.equals(action)) return null;
        if (photo && (photoMax < 1 || photoMax > 150)) return null;
        if (types != null && (types.length == 0 || types.length > 64)) return null;
        if (mime == null && !photo) return null;
        if (mime == null) mime = "*/*";
        int limit = photo ? Math.min(8, photoMax) : multiple ? 8 : 1;
        ArrayList<Integer> accepted = new ArrayList<>();
        for (int i = 0; i < available.length; ++i) {
            String type = available[i];
            if (!matches(mime, type)) continue;
            if ((photo || pick) && !(type.startsWith("image/") || type.startsWith("video/"))) continue;
            if (types != null) {
                boolean match = false;
                for (String allowed : types) if (matches(allowed, type)) { match = true; break; }
                if (!match) continue;
            }
            accepted.add(i);
        }
        return new PickerRequest(photo ? "photo" : pick ? "media" : GET.equals(action) ? "get" : "open",
                limit, accepted);
    }

    static PickerRequest create(String title, String mime) {
        PickerRequest request = new PickerRequest("create", 1, new ArrayList<>());
        String clean = title == null ? "" : title.replaceAll("[\\p{C}\\\\/]+", "_").trim();
        if (clean.isEmpty() || clean.equals(".") || clean.equals("..")) clean = "Document";
        if (clean.codePointCount(0, clean.length()) > 60)
            clean = clean.substring(0, clean.offsetByCodePoints(0, 60));
        request.title = clean;
        if (mime == null || !mime.matches("[a-z0-9][a-z0-9!#$&^_.+-]{0,62}/[a-z0-9][a-z0-9!#$&^_.+-]{0,62}")) {
            String name = clean.toLowerCase(Locale.ROOT);
            mime = name.endsWith(".txt") ? "text/plain" : name.endsWith(".pdf") ? "application/pdf"
                    : name.endsWith(".png") ? "image/png" : "application/octet-stream";
        }
        request.mime = mime;
        return request;
    }

    boolean creating() { return "create".equals(kind); }

    void toggle(int row) {
        if (row < 0 || row >= slots.length) return;
        int slot = slots[row];
        if (selected.remove(slot)) return;
        if (limit == 1) selected.clear();
        if (selected.size() < limit) selected.add(slot);
    }
}
