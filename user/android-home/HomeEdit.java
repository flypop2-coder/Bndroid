package org.bndroid.preview;

import android.graphics.Canvas;
import android.os.Bundle;
import android.view.HapticFeedbackConstants;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.animation.Animation;
import android.view.animation.RotateAnimation;

/** Local drag in the desktop's coordinate space. The grid can be
 * rebound while a gesture is live. It never owns the pointer stream. */
final class HomeEdit {
    private static final int EARLIER = 0x01050001, LATER = 0x01050002;
    private final HomeActivity home;
    private final Desktop desk;
    private final int slop;
    private boolean editing;
    private View candidate;
    private int pointer = -1, downX, downY, x, y;
    private boolean moving;
    private final Runnable lift = this::start;
    private int from = -1, to = -1, edge;
    private final Runnable turn = this::flip;

    HomeEdit(HomeActivity owner, Desktop desktop) {
        home = owner;
        desk = desktop;
        slop = ViewConfiguration.get(home).getScaledTouchSlop();
    }

    boolean active() { return editing; }
    boolean dragging() { return moving; }
    int source(int index) { return Handset.source(index, from, to); }

    void begin(LaunchTarget app) {
        int rank = desk.apps.pinned.indexOf(LaunchTarget.byId(home.applications, app.id()));
        if (rank < 0) return;
        home.dismiss(false);
        cancel();
        editing = true;
        desk.current = Handset.page(rank);
        desk.resetGrid();
        home.motion.arrive(desk.pages, .965f, 310);
        desk.announceForAccessibility(home.t("Drag an app to move it", "拖动应用调整顺序",
                "アプリをドラッグして移動", "앱을 드래그하여 이동하세요"));
    }

    void cancel() {
        editing = false;
        reset();
    }

    private void reset() {
        desk.removeCallbacks(turn);
        edge = 0;
        desk.removeCallbacks(lift);
        moving = false;
        pointer = -1;
        if (candidate != null) candidate.setPressed(false);
        candidate = null;
        desk.invalidate();
        from = to = -1;
    }

    void finish() {
        if (!editing) return;
        cancel();
        desk.resetGrid();
        home.motion.arrive(desk.pages, .98f, 280);
    }

    private void flip() {
        if (!dragging() || edge == 0) return;
        int page = desk.current + edge;
        edge = 0;
        if (page < 0 || page > desk.apps.last()) return;
        desk.current = page;
        to = Handset.start(page, desk.apps.pinned.size());
        desk.requestLayout();
        desk.resetGrid();
        home.motion.arrive(desk.pages, .95f, 275);
        desk.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
    }

    void bind(View tile, int index) {
        if (!editing) return;
        if (dragging() && index == to) {
            tile.setAlpha(.18f);
            tile.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
            return;
        }
        // A separate badge identifies movable shortcuts even when
        // Reduce Motion is enabled. It has no destructive action.
        if (tile instanceof LaunchTarget.Tile) ((LaunchTarget.Tile)tile).editing = true;
        if (!home.motion.reduced() && !dragging()) {
            float tilt = (index % 2 == 0 ? 1.4f : -1.4f);
            RotateAnimation sway = new RotateAnimation(-tilt, tilt,
                    Animation.RELATIVE_TO_SELF, .5f, Animation.RELATIVE_TO_SELF, .5f);
            sway.setDuration(136 + index % 3 * 11);
            sway.setRepeatMode(Animation.REVERSE);
            sway.setRepeatCount(Animation.INFINITE);
            tile.startAnimation(sway);
        }
        tile.setOnClickListener(v -> {
            if (editing && !dragging() && index < desk.apps.pinned.size())
                home.actions(desk.apps.pinned.get(index));
        });
        tile.setTag(index);
        tile.setOnLongClickListener(null);
        tile.setLongClickable(false);
        tile.setAccessibilityDelegate(new View.AccessibilityDelegate() {
            @Override public void onInitializeAccessibilityNodeInfo(View v, AccessibilityNodeInfo node) {
                super.onInitializeAccessibilityNodeInfo(v, node);
                if (index > 0) node.addAction(new AccessibilityNodeInfo.AccessibilityAction(EARLIER,
                        home.t("Move earlier", "向前移动", "前に移動", "앞으로 이동")));
                if (index+1 < desk.apps.pinned.size()) node.addAction(new AccessibilityNodeInfo.AccessibilityAction(LATER,
                        home.t("Move later", "向后移动", "後ろに移動", "뒤로 이동")));
            }

            @Override public boolean performAccessibilityAction(View v, int action, Bundle args) {
                if (action != EARLIER && action != LATER) return super.performAccessibilityAction(v, action, args);
                int next = index + (action == EARLIER ? -1 : 1);
                if (!editing || dragging() || !desk.apps.move(index, next)) return false;
                desk.current = Handset.page(next);
                desk.resetGrid();
                desk.announceForAccessibility(v.getContentDescription() + "  " + (next+1) + " / " + desk.apps.pinned.size());
                return true;
            }
        });
    }

    private void start() {
        if (candidate == null || moving || !editing) return;
        moving = true;
        candidate.clearAnimation();
        candidate.setPressed(false);
        candidate.animate().cancel();
        candidate.setScaleX(1);
        candidate.setScaleY(1);
        desk.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS);
        desk.preview();
        desk.invalidate();
    }

    void draw(Canvas c) {
        if (!moving || candidate == null) return;
        int w = candidate.getWidth(), h = candidate.getHeight();
        c.save();
        c.translate(x, y - (home.motion.reduced() ? 0 : home.px(18)));
        if (!home.motion.reduced()) c.scale(1.1f, 1.1f);
        c.translate(-w*.5f, -h*.5f);
        candidate.draw(c);
        c.restore();
    }

    private void move() {
        if (!moving) return;
        float density = home.getResources().getDisplayMetrics().density;
        int direction = Handset.edge(Math.round(x/density), Math.round(desk.getWidth()/density),
                desk.current, desk.apps.last());
        if (direction != edge) {
            desk.removeCallbacks(turn);
            edge = direction;
            if (direction != 0) desk.postDelayed(turn, 560);
        }
        int slot = desk.destination(x, y);
        if (slot >= 0 && slot != to) {
            to = slot;
            desk.preview();
            desk.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
        }
        desk.invalidate();
    }

    private void end(boolean commit) {
        View tile = candidate;
        boolean click = commit && !moving;
        if (moving) {
            int slot = commit ? desk.destination(x, y) : -1;
            if (slot < 0) desk.current = Handset.page(from);
            else desk.apps.move(from, slot);
        }
        reset();
        if (click) tile.performClick();
        else if (editing) desk.resetGrid();
    }

    boolean touch(MotionEvent event) {
        int action = event.getActionMasked();
        if (action == MotionEvent.ACTION_DOWN) {
            if (candidate != null) end(false);
            if (desk.pages == null) return false;
            x = downX = Math.round(event.getX());
            y = downY = Math.round(event.getY());
            int slot = desk.destination(x, y);
            if (slot < 0) return false;
            View tile = desk.pages.findViewWithTag(Integer.valueOf(slot));
            if (tile == null) return false;
            // A blank cell on a partially filled row can accept a drop
            // but must never start a drag of the last app.
            android.graphics.Rect bounds = new android.graphics.Rect();
            tile.getDrawingRect(bounds);
            desk.offsetDescendantRectToMyCoords(tile, bounds);
            if (!bounds.contains(x, y)) return false;
            desk.clearMotion();
            from = to = slot;
            candidate = tile;
            pointer = event.getPointerId(0);
            tile.setPressed(true);
            desk.postDelayed(lift, ViewConfiguration.getLongPressTimeout());
            return true;
        }
        if (candidate == null) return false;
        if (action == MotionEvent.ACTION_CANCEL || event.getPointerCount() != 1
                || event.getPointerId(0) != pointer) {
            end(false);
            return true;
        }
        x = Math.round(event.getX());
        y = Math.round(event.getY());
        if (!moving && (Math.abs(x-downX) > slop || Math.abs(y-downY) > slop)) start();
        if (action == MotionEvent.ACTION_UP) end(true);
        else if (action == MotionEvent.ACTION_MOVE) move();
        return true;
    }
}
