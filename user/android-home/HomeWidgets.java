package org.bndroid.preview;

import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.text.TextUtils;
import android.view.View;
import android.widget.Button;
import java.text.SimpleDateFormat;
import java.util.Date;

/** Compact live Calendar and Clock views. Their touch targets launch the installed apps. */
final class HomeWidgets extends View {
    private final HomeActivity home;
    private final LaunchTarget app;
    private final boolean clock;
    private final Glass glass = new Glass();
    private final RectF box = new RectF();
    private final int[] here = new int[2];
    private final WidgetFace face;
    private final SimpleDateFormat today;
    private final Date now = new Date();
    private long announced;
    private final Runnable tick = this::invalidate;
    private final Typeface medium = Typeface.create("sans-serif-medium", Typeface.NORMAL);
    private final android.text.TextPaint caption = new android.text.TextPaint(Paint.ANTI_ALIAS_FLAG);

    HomeWidgets(HomeActivity home, LaunchTarget app, boolean clock) {
        super(home);
        this.home = home;
        this.app = app;
        this.clock = clock;
        face = new WidgetFace(home.language);
        today = new SimpleDateFormat(clock ? "HH:mm" :
                android.text.format.DateFormat.getBestDateTimePattern(home.language.locale, "MMMMEEEEd"),
                home.language.locale);
        setFocusable(true);
        setOnClickListener(v -> home.open(app, v));
        setOnLongClickListener(v -> { home.show(LaunchTarget.STYLE, false); return true; });
        caption.setTextAlign(Paint.Align.CENTER);
        caption.setTypeface(medium);
        caption.setTextSize(home.px(12));
        caption.setColor(Color.WHITE);
        caption.setShadowLayer(home.px(4), 0, home.px(1), 0xba051025);
        setContentDescription(app.label + " · " + today.format(now));
    }

    @Override public CharSequence getAccessibilityClassName() { return Button.class.getName(); }

    @Override protected void drawableStateChanged() {
        super.drawableStateChanged();
        if (home != null) home.motion.press(this, isPressed());
    }

    @Override protected void onWindowVisibilityChanged(int visibility) {
        super.onWindowVisibilityChanged(visibility);
        if (tick != null) removeCallbacks(tick);
        if (visibility == VISIBLE) invalidate();
    }

    @Override protected void onDetachedFromWindow() {
        removeCallbacks(tick);
        super.onDetachedFromWindow();
    }

    @Override protected void onDraw(Canvas c) {
        long time = System.currentTimeMillis();
        now.setTime(time);
        if (time / 60000 != announced) {
            announced = time / 60000;
            setContentDescription(app.label + " · " + today.format(now));
        }
        int interval = clock ? 1000 : 60000;
        removeCallbacks(tick);
        if (getWindowVisibility() == VISIBLE) postDelayed(tick, interval+15-time%interval);
        boolean clear = home.appearance.style == Appearance.CLEAR;
        boolean dark = home.appearance.style != Appearance.LIGHT;
        boolean large = home.appearance.large;
        int ink = dark ? Color.WHITE : 0xff161619;
        int quiet = dark ? 0xbce5e4ee : 0xff88898c;
        int red = home.appearance.style == Appearance.TINTED ?
                Color.HSVToColor(new float[]{home.appearance.hue, .62f, 1f}) : dark ? 0xffff695e : 0xffff382e;
        float label = large ? 0 : home.px(19);
        float side = Math.min(getWidth()-home.px(14), getHeight()-label-home.px(2));
        if (side < 1) return;
        float x = (getWidth()-side)*.5f, y = (getHeight()-side-label)*.5f;
        box.set(x, y, x+side, y+side);
        float r = side*.195f;
        if (clear) {
            getLocationInWindow(here);
            home.wall.drawGlass(c, box, r, here[0], here[1], 0xff11183a, 65);
        } else {
            glass.panel(c, box, r, getResources().getDisplayMetrics().density, null, 0, 0, 0, 0,
                    dark ? 0xff101014 : 0xfffcfcff, 251);
        }
        c.save();
        c.translate(x, y);
        c.scale(side/160, side/160);
        face.draw(c, now, clock, ink, quiet, red);
        c.restore();
        if (!large) c.drawText(TextUtils.ellipsize(app.label, caption, side, TextUtils.TruncateAt.END).toString(),
                getWidth()*.5f, y+side+home.px(16), caption);
    }
}
