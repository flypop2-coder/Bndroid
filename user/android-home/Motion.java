package org.bndroid.preview;

import android.animation.TimeInterpolator;
import android.animation.ValueAnimator;
import android.view.View;
import android.view.animation.PathInterpolator;

/** One timing model for touch release, sheets, app returns and page turns. */
final class Motion {
    static final TimeInterpolator EASE = new PathInterpolator(.2f, .8f, .24f, 1f);
    static final TimeInterpolator SPRING = progress -> {
        if (progress == 0f || progress == 1f) return progress;
        // Unit step response of an underdamped spring with zero initial velocity.
        double t = progress*8.5;
        return (float)(1 - Math.exp(-.86*t)*(Math.cos(.79*t) + 1.089*Math.sin(.79*t)));
    };
    private final HomeActivity home;

    Motion(HomeActivity home) { this.home = home; }

    boolean reduced() {
        return home.appearance.reduced || !ValueAnimator.areAnimatorsEnabled();
    }

    int duration(int normal) { return reduced() ? 0 : normal; }

    void press(View v, boolean down) {
        if (!v.isAttachedToWindow()) return;
        float scale = down && !reduced() ? .92f : 1f;
        v.animate().scaleX(scale).scaleY(scale).setDuration(duration(down ? 95 : 410))
                .setInterpolator(down ? EASE : SPRING).start();
    }

    void arrive(View view, float start, int duration) {
        view.animate().cancel();
        view.setScaleX(reduced() ? 1f : start);
        view.setScaleY(reduced() ? 1f : start);
        view.setAlpha(reduced() ? 1 : .65f);
        view.animate().scaleX(1).scaleY(1).alpha(1).setInterpolator(SPRING)
                .setDuration(duration(duration)).start();
    }
}
