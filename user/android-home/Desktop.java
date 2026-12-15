package org.bndroid.preview;

import android.graphics.Color;
import android.os.Bundle;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;

import java.util.ArrayList;
import java.util.List;

/** Page contents travel as one unit while the dock remains anchored. */
final class Desktop extends ViewGroup {
    private final HomeActivity home;
    final HomeApps apps;
    final HomeEdit edit;
    private View glass, dock, search, dots, grip, notices;
    private boolean leftPull;
    View pages;
    int current;
    private float startX, startY;
    private long began;
    private float anchorX,anchorY;
    private boolean holding,multi;
    private final Runnable hold=this::held;
    private void held() {
        if(holding && tracking==VERTICAL && !multi && !edit.active() && hasWindowFocus()) {
            performHapticFeedback(android.view.HapticFeedbackConstants.LONG_PRESS);
            tracking=OVERVIEW;holding=false;
            home.showRecent();
        }
    }
    private static final int IDLE = 0, HORIZONTAL = 1, VERTICAL=2, CONTROL = 3, OVERVIEW=5;
    private static final int BACKWARD = -1, FORWARD = 1, SEARCH = 2, LIBRARY = 3, CONTROLS = 4;
    private static final Object SLOTS = new Object();
    // Stable geometry between a preview swap and the next layout pass.
    private final android.graphics.Rect slots = new android.graphics.Rect();
    private int tracking;
    private View adjacent;
    private int neighbor = -1;
    private void find() {
        if (search != null && !edit.active()) search.animate().alpha(1).setDuration(home.motion.duration(215)).start();
        if (dots != null && !edit.active()) dots.animate().alpha(0).setDuration(home.motion.duration(175)).start();
    }
    private final Runnable finder = this::find;

    Desktop(HomeActivity owner) {
        super(owner);
        home = owner;
        apps = new HomeApps(home);
        edit = new HomeEdit(home, this);
        setClipChildren(false);
        setOnLongClickListener(v -> {
            if (edit.active()) edit.finish();
            else home.show(LaunchTarget.STYLE, false);
            return true;
        });
    }

    void update() {
        edit.cancel();
        clearMotion();
        removeAllViews();
        removeCallbacks(finder);
        apps.load(home.applications);
        rebuild();
    }

    void resetGrid() {
        clearMotion();
        removeAllViews();
        removeCallbacks(finder);
        rebuild();
    }

    private void rebuild() {
        current = clamp(current);
        pages = rowAt(current);
        addView(pages);
        dots = indicators();
        addView(dots);
        dots.setAlpha(edit.active() ? 1 : 0);
        FrameLayout pill = new FrameLayout(home);
        if (edit.active()) pill.setBackground(home.surface(0xdd0769eb, 20));
        else pill.addView(home.wall.glass(18, 0xff111e38, 47));
        TextView label = edit.active() ? home.text(home.t("Done", "完成", "完了", "완료"), 15)
                : home.text(home.t("Search", "搜索", "検索", "검색"), 12);
        if (!edit.active()) {
            label.setCompoundDrawablePadding(px(3));
            label.setCompoundDrawablesWithIntrinsicBounds(new HomeSheet.Lens(px(13)), null, null, null);
        }
        pill.addView(label, new FrameLayout.LayoutParams(-2, -2, Gravity.CENTER));
        pill.setOnClickListener(v -> {
            if (edit.active()) edit.finish();
            else home.show(LaunchTarget.LIBRARY, true);
        });
        pill.setFocusable(true);
        pill.setContentDescription(label.getText());
        label.setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
        search = pill;
        addView(search);
        glass = home.wall.glass(35, 0xff334274, 21);
        addView(glass);
        dock = row(apps.dock, true);
        addView(dock);
        grip = new View(home) {
            private final android.graphics.Paint paint = new android.graphics.Paint(1);
            @Override protected void onDraw(android.graphics.Canvas c) {
                paint.setColor(0x99ffffff);
                c.drawRoundRect(getWidth()-px(66), px(4), getWidth()-px(18), px(6), px(1), px(1), paint);
            }
        };
        grip.setContentDescription(home.t("Control Center", "控制中心", "コントロールセンター", "제어 센터"));
        grip.setFocusable(true);
        grip.setOnClickListener(v -> {
            if (edit.active()) edit.finish();
            home.controlCenter().settle(true);
        });
        addView(grip);
        notices = new View(home) {
            private final android.graphics.Paint p = new android.graphics.Paint(1);
            @Override protected void onDraw(android.graphics.Canvas c) {
                p.setColor(0x99ffffff);
                c.drawRoundRect(px(18),px(4),px(66),px(6),px(1),px(1),p);
            }
        };
        notices.setContentDescription(NotificationCenter.title(home));
        notices.setFocusable(true);
        notices.setOnClickListener(v -> home.pullPanel(true).settle(true));
        addView(notices);
    }

    int px(float value) { return home.px(value); }

    private void repaint(View v) {
        v.invalidate();
        if (v instanceof ViewGroup) {
            ViewGroup g = (ViewGroup)v;
            for (int i = 0; i < g.getChildCount(); i++) repaint(g.getChildAt(i));
        }
    }

    void repaint() { repaint(this); }

    void preview() {
        if (pages == null) return;
        removeNeighbor();
        removeView(pages);
        pages = rowAt(current);
        addView(pages, 0);
    }

    int destination(int x, int y) {
        return Handset.destination(apps.pinned.size(), current, slots.width(), slots.height(),
                x - slots.left, y - slots.top);
    }

    private LinearLayout row(List<LaunchTarget> apps, boolean dock) {
        LinearLayout layout = new LinearLayout(home);
        layout.setGravity(dock ? Gravity.CENTER : Gravity.START);
        for (LaunchTarget app : apps)
            layout.addView(new LaunchTarget.Tile(home, app, dock, true),
                    new LinearLayout.LayoutParams(0, -1, 1));
        layout.setWeightSum(4);
        return layout;
    }

    private void line(LinearLayout page, View row, int height) {
        page.addView(row, new LinearLayout.LayoutParams(-1, 0, height));
    }

    private View rowAt(int position) {
        LinearLayout result = new LinearLayout(home);
        result.setOrientation(LinearLayout.VERTICAL);
        if (position == 0) {
            if (home.appearance.widgets && apps.calendar != null && apps.timer != null) {
                LinearLayout pair = new LinearLayout(home);
                pair.addView(new HomeWidgets(home, apps.calendar, false),
                        new LinearLayout.LayoutParams(0, -1, 1));
                pair.addView(new HomeWidgets(home, apps.timer, true),
                        new LinearLayout.LayoutParams(0, -1, 1));
                line(result, pair, 2);
            }
            line(result, row(apps.tools, false), 1);
        }
        int count = apps.pinned.size();
        int start = Handset.start(position, count), end = Handset.start(position+1, count);
        int fill = 0;
        for (int first = start; first < Math.max(start+1,end); first+=4) {
            List<LaunchTarget> visible = new ArrayList<>();
            for (int i = first; i < Math.min(first+4,end); i++)
                visible.add(apps.pinned.get(edit.source(i)));
            int editable = visible.size();
            if (position == 0 && !edit.active()) {
                while (visible.size() < 4) visible.add(apps.locals.get(fill++));
            }
            LinearLayout strip = row(visible, false);
            if (first == start) strip.setTag(SLOTS);
            for (int i = 0; i < editable; i++) edit.bind(strip.getChildAt(i), first+i);
            line(result, strip, 1);
        }
        if (position == 0 && !apps.utilities.isEmpty()) line(result, row(apps.utilities, false), 1);
        if (!edit.active()) {
            if (position == 1) {
                // Keep local tools close to the overflow apps. The front
                // page is already full whenever a second page exists.
                line(result, row(apps.locals, false), 1);
            }
            if (position == 0 && !home.appearance.widgets && fill == 0)
                line(result, row(apps.locals, false), 1);
        }
        result.setWeightSum(5.28f);
        return result;
    }

    private View indicators() {
        LinearLayout bar = new LinearLayout(home);
        bar.setGravity(Gravity.CENTER);
        if (apps.last() > 0) {
            int count = apps.last()+1;
            int start = Math.max(0, Math.min(current-4, count-9));
            for (int i = start; i < Math.min(count, start+9); ++i) {
                View dot = new View(home);
                dot.setBackground(home.surface(i == current ? Color.WHITE : 0x66ffffff, 4));
                LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(px(6), px(6));
                params.setMargins(px(3), 0, px(3), 0);
                bar.addView(dot, params);
            }
        }
        return bar;
    }

    void first() { page(-current); }

    private int clamp(int position) {
        return Math.max(0, Math.min(position, apps.last()));
    }

    private void removeNeighbor() {
        if (adjacent != null) {
            adjacent.animate().cancel();
            removeView(adjacent);
            adjacent = null;
        }
        neighbor = -1;
    }

    void clearMotion() {
        removeCallbacks(hold);
        holding=false;
        tracking = IDLE;
        removeNeighbor();
        if (pages != null) {
            pages.animate().cancel();
            pages.setTranslationX(0);
        }
    }

    private void prepareNeighbor(int to) {
        if (to == neighbor) return;
        removeNeighbor();
        if (to == current || pages == null) return;
        neighbor = to;
        adjacent = rowAt(to);
        adjacent.setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
        ((ViewGroup)adjacent).setDescendantFocusability(FOCUS_BLOCK_DESCENDANTS);
        adjacent.setTranslationX(Math.signum(to-current)*getWidth());
        addView(adjacent);
    }

    private void showDots() {
        if (apps.last() == 0 || edit.active()) return;
        removeCallbacks(finder);
        dots.animate().alpha(1).setDuration(home.motion.duration(125)).start();
        search.animate().alpha(0).setDuration(home.motion.duration(110)).start();
    }

    private void pull(float dx) {
        pages.animate().cancel();
        int to = clamp(current + (dx > 0 ? -1 : 1));
        prepareNeighbor(to);
        float distance = Handset.offset(dx, getWidth(), to == current);
        pages.setTranslationX(distance);
        if (adjacent != null) adjacent.setTranslationX(distance + (to-current)*getWidth());
    }

    void page(int add) {
        if (pages == null) return;
        int to = clamp(current + add);
        if (to != current) {
            prepareNeighbor(to);
            View previous = pages;
            pages = adjacent;
            adjacent = previous;
            neighbor = current;
            current = to;
            pages.setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_AUTO);
            ((ViewGroup)pages).setDescendantFocusability(FOCUS_AFTER_DESCENDANTS);
            adjacent.setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
            ((ViewGroup)adjacent).setDescendantFocusability(FOCUS_BLOCK_DESCENDANTS);
            removeView(dots);
            dots = indicators();
            addView(dots);
            if (edit.active()) dots.setAlpha(1);
            sendAccessibilityEvent(android.view.accessibility.AccessibilityEvent.TYPE_VIEW_SCROLLED);
        }
        showDots();
        if (!edit.active()) postDelayed(finder, 1000);
        pages.animate().translationX(0).setDuration(home.motion.duration(390)).setInterpolator(Motion.SPRING).start();
        if (adjacent != null) {
            View outgoing = adjacent;
            outgoing.animate().translationX(Math.signum(neighbor-current)*getWidth()).setDuration(home.motion.duration(390))
                    .setInterpolator(Motion.SPRING).withEndAction(() -> {
                        if (adjacent == outgoing) removeNeighbor();
                    }).start();
        }
    }

    @Override public void onInitializeAccessibilityNodeInfo(AccessibilityNodeInfo info) {
        super.onInitializeAccessibilityNodeInfo(info);
        info.setScrollable(apps.last() > 0);
        if (current != 0) info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_BACKWARD);
        if (current < clamp(current+1)) info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_FORWARD);
    }

    @Override public boolean performAccessibilityAction(int action, Bundle arguments) {
        int add = action == AccessibilityNodeInfo.ACTION_SCROLL_FORWARD ? 1
                : action == AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD ? -1 : 0;
        if (add != 0 && clamp(current + add) != current) {
            page(add);
            return true;
        }
        return super.performAccessibilityAction(action, arguments);
    }

    private int dp(float distance) {
        return Math.round(distance / getResources().getDisplayMetrics().density);
    }

    private void trackSwipe(MotionEvent e) {
        if (e.getActionMasked() == MotionEvent.ACTION_DOWN) {
            clearMotion();
            multi=false;
            began = e.getEventTime();
            startX = e.getX();
            startY = e.getY();
        }
        if (e.getPointerCount()>1) multi=true;
        if (multi || e.getActionMasked()==MotionEvent.ACTION_CANCEL || e.getActionMasked()==MotionEvent.ACTION_UP) {
            removeCallbacks(hold);holding=false;
        }
        if (e.getActionMasked() != MotionEvent.ACTION_MOVE || multi ||
                startY >= getHeight() - getPaddingBottom() - px(9)) return;
        if (edit.dragging()) return;
        if (tracking == IDLE) {
            int panel = Handset.panel(dp(startX), dp(startY-getPaddingTop()), dp(getWidth()), edit.active());
            leftPull = panel == 1;
            tracking = Handset.axis(dp(e.getX()-startX), dp(e.getY()-startY), panel != 0);
            if (tracking == HORIZONTAL) showDots();
        }
        if (tracking==VERTICAL && !edit.active() && Handset.overviewEdge(
                dp(getHeight()-getPaddingBottom()-startY),dp(e.getX()-startX),dp(startY-e.getY()))) {
            if (!holding || Handset.moved(dp(e.getX()),dp(e.getY()),dp(anchorX),dp(anchorY))) {
                removeCallbacks(hold);
                holding=true;anchorX=e.getX();anchorY=e.getY();
                postDelayed(hold,235);
            }
        } else if(holding) {removeCallbacks(hold);holding=false;}
        if (tracking == HORIZONTAL) pull(e.getX() - startX);
        else if (tracking == CONTROL) home.pullPanel(leftPull).pull((e.getY()-startY)/(getHeight()*.49f));
    }

    @Override public boolean dispatchTouchEvent(MotionEvent e) {
        // Keep one interactive owner across grid rebinds and page turns.
        if (edit.active() && edit.touch(e)) return true;
        return super.dispatchTouchEvent(e);
    }

    @Override protected void dispatchDraw(android.graphics.Canvas canvas) {
        super.dispatchDraw(canvas);
        edit.draw(canvas);
    }

    @Override public boolean onInterceptTouchEvent(MotionEvent e) {
        trackSwipe(e);
        return tracking != IDLE;
    }

    @Override public boolean onTouchEvent(MotionEvent e) {
        // ViewGroup stops calling intercept when no child took DOWN.
        trackSwipe(e);
        boolean swiped = tracking != IDLE;
        if (swiped) cancelLongPress();
        boolean handled = super.onTouchEvent(e);
        if (e.getActionMasked() == MotionEvent.ACTION_CANCEL || e.getActionMasked() == MotionEvent.ACTION_POINTER_DOWN) {
            if (tracking == CONTROL) home.closeControls(true);
            clearMotion();
            if (!edit.active()) finder.run();
        } else if (e.getActionMasked() == MotionEvent.ACTION_UP && swiped) {
            if(tracking==OVERVIEW || multi) {clearMotion();return true;}
            int action = Handset.swipe(tracking, dp(e.getX()-startX), dp(e.getY()-startY),
                    dp(getWidth()), e.getEventTime()-began, current == apps.last());
            int old = tracking;
            tracking = IDLE;
            if (old == CONTROL) home.pullPanel(leftPull).settle(action == CONTROLS);
            else if (home.panel == null) {
                if (old == HORIZONTAL) page(action == FORWARD || action == BACKWARD ? action : 0);
                if (!edit.active() && (action == SEARCH || action == LIBRARY))
                    home.show(LaunchTarget.LIBRARY, action == SEARCH);
            }
        }
        return handled || swiped;
    }

    @Override protected void onMeasure(int widthSpec, int heightSpec) {
        int w = MeasureSpec.getSize(widthSpec), h = MeasureSpec.getSize(heightSpec);
        setMeasuredDimension(w, h);
        if (pages == null) return;
        int available = h-getPaddingTop()-getPaddingBottom();
        int rail = Math.min(px(87), Math.round(.126f*available));
        int gridH = Math.max(px(100), available-rail-px(89));
        fit(pages, w - px(21), gridH);
        if (adjacent != null) fit(adjacent, w - px(21), gridH);
        fit(search, px(edit.active() ? 94 : 81), px(edit.active() ? 40 : 30));
        fit(dots, w, px(16));
        fit(glass, w - px(18), rail);
        fit(dock, w - px(24), rail);
        fit(grip, px(86), px(28));
        fit(notices, px(105), px(28));
    }
    private void fit(View view, int w, int h) {
        view.measure(MeasureSpec.makeMeasureSpec(w, MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(h, MeasureSpec.EXACTLY));
    }
    private void center(View view, int y) {
        int x = (getWidth()-view.getMeasuredWidth())/2;
        view.layout(x, y, x+view.getMeasuredWidth(), y+view.getMeasuredHeight());
    }
    @Override protected void onLayout(boolean changed, int l, int t, int r, int b) {
        if (pages == null) return;
        int bottom = getHeight() - getPaddingBottom() - px(7);
        center(glass, bottom-glass.getMeasuredHeight());
        center(dock, glass.getTop());
        center(search, dock.getTop() - px(edit.active() ? 58 : 53));
        center(dots, search.getTop() + px(edit.active() ? -19 : 7));
        center(pages, getPaddingTop()+px(15));
        View row = pages.findViewWithTag(SLOTS);
        if (row != null) {
            slots.set(row.getLeft(), row.getTop(), row.getRight(), row.getBottom());
            slots.offset(pages.getLeft(), pages.getTop());
        } else slots.setEmpty();
        if (adjacent != null) center(adjacent, pages.getTop());
        notices.layout(0,getPaddingTop(),notices.getMeasuredWidth(),getPaddingTop()+notices.getMeasuredHeight());
        grip.layout(getWidth()-grip.getMeasuredWidth(), getPaddingTop(), getWidth(),
                getPaddingTop()+grip.getMeasuredHeight());
    }
}
