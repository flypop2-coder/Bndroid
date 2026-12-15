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
    private boolean tracking, mayClose, multi;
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

    private int dp(float px) { return Math.round(px/getResources().getDisplayMetrics().density); }

    private float track(MotionEvent e) {
        if (e.getActionMasked()==MotionEvent.ACTION_DOWN) {
            startX=e.getRawX();
            startY=e.getRawY();
            tracking=multi=false;
            // Do not turn the same swipe into a dismissal when a list
            // happens to reach its end in the middle of a scroll.
            mayClose=dragToClose(e.getX(),e.getY());
        } else if (e.getActionMasked()==MotionEvent.ACTION_POINTER_DOWN) {
            multi=true;
        } else if (mayClose && !multi && e.getActionMasked()==MotionEvent.ACTION_MOVE) {
            // Notification Center moves this view. Local Y would include
            // its translation and could reverse as the finger moves up.
            float progress=Handset.slide(dp(e.getRawX()-startX),dp(startY-e.getRawY()),dp(getHeight()),tracking);
            if (progress>=0 && !tracking) {
                stopMotion();
                tracking=true;
            }
            return progress;
        }
        return -1;
    }

    @Override public boolean onInterceptTouchEvent(MotionEvent event) {
        track(event);
        return tracking;
    }

    @Override public boolean onTouchEvent(MotionEvent event) {
        float progress=track(event);
        if (progress>=0 && tracking) pull(progress);
        if (tracking && (event.getActionMasked()==MotionEvent.ACTION_UP ||
                event.getActionMasked()==MotionEvent.ACTION_CANCEL)) {
            tracking=false;
            setPressed(false);
            settle(!Handset.closes(dp(startY-event.getRawY()),event.getEventTime()-event.getDownTime(),
                    multi || event.getActionMasked()==MotionEvent.ACTION_CANCEL));
            return true;
        }
        return tracking || super.onTouchEvent(event);
    }
}
