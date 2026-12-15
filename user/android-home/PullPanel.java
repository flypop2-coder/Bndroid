package org.bndroid.preview;

import android.animation.Animator;
import android.animation.AnimatorListenerAdapter;
import android.animation.ValueAnimator;
import android.view.MotionEvent;
import android.widget.FrameLayout;

/** One gesture owner and animator for the two pull-downs. Desktop owns
 * the opening drag, the visible panel owns dismissal. */
abstract class PullPanel extends FrameLayout {
    final HomeActivity home;
    int top, bottom;
    private float pull, startX, startY;
    private boolean tracking, mayClose;
    private ValueAnimator animation;

    PullPanel(HomeActivity owner) {
        super(owner);
        home=owner;
        setWillNotDraw(false);
        setFocusable(true);
        setClickable(true);
    }

    void insets(int top, int bottom) {
        this.top=top;
        this.bottom=bottom;
        requestLayout();
    }

    abstract void update();
    abstract void reveal(float remaining);
    abstract void pause();
    boolean dragToClose(float x,float y) { return true; }

    final void pull(float progress) {
        pull=Math.max(0,Math.min(1,progress));
        setAlpha(Math.min(1,pull*1.6f));
        home.covered(pull>=.999f);
        home.controlScale(1-.053f*pull);
        reveal(home.motion.reduced() ? 0 : 1-pull);
    }

    final void settle(boolean open) {
        stopMotion();
        if (home.motion.reduced()) {
            pull(open ? 1 : 0);
            if (!open) home.closeControls(false);
            return;
        }
        animation=ValueAnimator.ofFloat(pull,open ? 1 : 0);
        animation.setDuration(open ? 395 : 231);
        animation.setInterpolator(open ? Motion.SPRING : Motion.EASE);
        animation.addUpdateListener(a -> pull((float)a.getAnimatedValue()));
        animation.addListener(new AnimatorListenerAdapter() {
            @Override public void onAnimationEnd(Animator ended) {
                if (animation!=ended) return;
                animation=null;
                if (!open) home.closeControls(false);
            }
        });
        animation.start();
    }

    private void stopMotion() {
        if (animation==null) return;
        ValueAnimator old=animation;
        animation=null;
        old.cancel();
    }

    void stop() {
        stopMotion();
        pause();
    }

    @Override protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        update();
    }
    @Override protected void onWindowVisibilityChanged(int state) {
        super.onWindowVisibilityChanged(state);
        if (!isAttachedToWindow()) return;
        if (state==VISIBLE) update(); else pause();
    }
    @Override protected void onDetachedFromWindow() {
        stop();
        super.onDetachedFromWindow();
    }

    private void track(MotionEvent e) {
        if (e.getActionMasked()==MotionEvent.ACTION_DOWN) {
            startX=e.getX();
            startY=e.getY();
            tracking=false;
            // Do not turn the same swipe into a dismissal when a list
            // happens to reach its end in the middle of a scroll.
            mayClose=dragToClose(startX,startY);
        } else if (mayClose && !tracking && e.getActionMasked()==MotionEvent.ACTION_MOVE &&
                startY-e.getY()>Math.max(home.px(15),Math.abs(startX-e.getX())*1.35f)) {
            stopMotion();
            tracking=true;
        }
    }

    @Override public boolean onInterceptTouchEvent(MotionEvent event) {
        track(event);
        return tracking;
    }

    @Override public boolean onTouchEvent(MotionEvent event) {
        track(event);
        float dy=startY-event.getY();
        if (event.getActionMasked()==MotionEvent.ACTION_MOVE && tracking)
            pull(1-dy/(getHeight()*.42f));
        if (tracking && (event.getActionMasked()==MotionEvent.ACTION_UP ||
                event.getActionMasked()==MotionEvent.ACTION_CANCEL)) {
            tracking=false;
            setPressed(false);
            settle(event.getActionMasked()==MotionEvent.ACTION_CANCEL || dy<home.px(68));
            return true;
        }
        return tracking || super.onTouchEvent(event);
    }
}
