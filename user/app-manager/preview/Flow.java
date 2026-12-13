package org.bndroid.preview;

import android.content.res.Resources;
import android.graphics.Rect;
import android.text.method.PasswordTransformationMethod;
import android.util.Log;
import android.view.View;
import android.view.ViewGroup;
import android.widget.TextView;

import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;

/** Read-only observations of a presented decor. Only host tablet packets drive the app. */
final class Flow {
    private static final String TAG = "bndroid-preview";
    private static final String ID = "[A-Za-z_][A-Za-z0-9_]{0,79}";
    private static final int WAIT = -2, COMPLETE = -1;
    private final String[][] steps;
    private int completed, lastStep = -1, lastX, lastY;
    private boolean pressed;
    private View button, display;
    private boolean ambiguous;
    private String nextId, expectedId;
    private final Rect rect = new Rect();

    Flow(String wire) {
        String[] items = wire.split(",", -1);
        if (items.length > 16) throw new IllegalArgumentException("Flow length");
        steps = new String[items.length][];
        for (int i = 0; i < items.length; ++i) {
            String[] fields = items[i].split(":", -1);
            if (!fields[0].matches(ID) || !(fields.length == 1 && i + 1 < items.length
                    || fields.length == 3 && fields[1].matches(ID) && fields[2].matches("[0-9a-f]{64}")))
                throw new IllegalArgumentException("Flow format");
            steps[i] = fields;
        }
        Log.i(TAG, "PREVIEW_PLAN sha256=" + digest(wire));
    }

    private static String digest(String value) {
        try {
            byte[] bytes = MessageDigest.getInstance("SHA-256").digest(value.getBytes(StandardCharsets.UTF_8));
            StringBuilder result = new StringBuilder(64);
            for (byte b : bytes) {
                result.append(Character.forDigit((b >> 4) & 15, 16));
                result.append(Character.forDigit(b & 15, 16));
            }
            return result.toString();
        } catch (NoSuchAlgorithmException e) {
            throw new IllegalStateException(e);
        }
    }

    void pointer(boolean down) {
        if (!down && pressed) completed++;
        pressed = down;
    }

    private void visit(View view) {
        if (ambiguous || view.getVisibility() != View.VISIBLE || !(view.getAlpha() > 0)
                || view.getWidth() <= 0 || view.getHeight() <= 0) return;
        if (view.getId() != View.NO_ID) {
            try {
                String name = view.getResources().getResourceEntryName(view.getId());
                if (name.equals(nextId) && view.isEnabled() && view.isClickable()
                        && view.getGlobalVisibleRect(rect)) {
                    ambiguous |= button != null;
                    button = view;
                }
                if (name.equals(expectedId) && view instanceof TextView && view.getGlobalVisibleRect(rect)) {
                    ambiguous |= display != null;
                    display = view;
                }
            } catch (Resources.NotFoundException ignored) { /* dynamic ID */ }
        }
        if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup)view;
            for (int i = 0; i < group.getChildCount(); ++i) visit(group.getChildAt(i));
        }
    }

    private boolean matches() {
        if (expectedId == null) return true;
        if (display == null) return false;
        TextView value = (TextView)display;
        if (value.getTransformationMethod() instanceof PasswordTransformationMethod) return false;
        CharSequence text = value.getText();
        return text != null && text.length() <= 512 && digest(text.toString()).equals(steps[completed - 1][2]);
    }

    void presented(View root, int sequence, boolean obscured) {
        if (pressed || completed > steps.length) return;
        nextId = completed < steps.length ? steps[completed][0] : null;
        expectedId = completed > 0 && steps[completed - 1].length == 3 ? steps[completed - 1][1] : null;
        button = display = null;
        ambiguous = false;
        if (!obscured) visit(root);
        int x = WAIT, y = WAIT;
        if (!obscured && !ambiguous && matches()) {
            if (nextId == null) {
                x = y = COMPLETE;
            } else if (button != null && button.getGlobalVisibleRect(rect)
                    && rect.intersect(0, 0, root.getWidth(), root.getHeight())) {
                x = rect.centerX();
                y = rect.centerY();
            }
        }
        button = display = null;
        if (completed == lastStep && lastX == x && lastY == y) return;
        lastStep = completed;
        lastX = x;
        lastY = y;
        Log.i(TAG, "PREVIEW_FLOW step=" + completed + " seq=" + sequence + " x=" + x + " y=" + y);
    }
}
