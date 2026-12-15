package org.bndroid.preview;

import android.graphics.Typeface;
import android.os.Bundle;
import android.text.TextUtils;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;

/** Native, focusable row. Keep the hit area fixed while the glass follows
 * the horizontal drag so that raw coordinates never include our animation. */
final class NoticeCard extends FrameLayout {
    private final HomeActivity home;
    private final PhoneNotice row;
    private final FrameLayout content;
    private final TextView time;
    private final Runnable changed;
    private float x,y;
    private boolean swiping, cancelled, removing;

    NoticeCard(HomeActivity owner, PhoneNotice item, Runnable onChanged) {
        super(owner);
        home=owner;
        row=item;
        changed=onChanged;
        setFocusable(true);
        setContentDescription(item.title+", "+item.body);
        content=home.wall.sheet(26,0xff121d3b,115);
        setOnClickListener(v -> row.open(home,content));
        content.setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
        addView(content,new LayoutParams(-1,-2));
        LinearLayout line=new LinearLayout(home);
        line.setGravity(Gravity.CENTER_VERTICAL);
        line.setMinimumHeight(home.px(76));
        line.setPadding(home.px(8),home.px(10),home.px(16),home.px(10));
        content.addView(line,new LayoutParams(-1,-2));
        LaunchTarget.Tile icon = new LaunchTarget.Tile(home,item.app,true);
        icon.setOnClickListener(null);
        icon.setOnLongClickListener(null);
        icon.setClickable(false);
        icon.setLongClickable(false);
        icon.setFocusable(false);
        line.addView(icon,home.px(52),home.px(52));
        LinearLayout text=new LinearLayout(home);
        text.setOrientation(LinearLayout.VERTICAL);
        text.setPadding(home.px(5),0,0,0);
        line.addView(text,new LinearLayout.LayoutParams(0,-2,1));
        LinearLayout top=new LinearLayout(home);
        top.setGravity(Gravity.CENTER_VERTICAL);
        text.addView(top,-1,-2);
        TextView name=label(item.title,15,1);
        name.setTypeface(Typeface.create(Typeface.DEFAULT,660,false));
        top.addView(name,new LinearLayout.LayoutParams(0,-2,1));
        time=label("",13,1);
        time.setTextColor(0xd9ffffff);
        time.setPadding(home.px(8),0,0,0);
        top.addView(time,-2,-2);
        text.addView(label(item.body,15,2),-1,-2);
    }

    private TextView label(String text,int size,int lines) {
        TextView v=home.text(text,size);
        v.setTypeface(Typeface.DEFAULT);
        v.setMaxLines(lines);
        v.setEllipsize(TextUtils.TruncateAt.END);
        v.setGravity(Gravity.START);
        return v;
    }

    void stamp(String value) { time.setText(value); }

    boolean matches(PhoneNotice other) {
        return !removing && row.app==other.app && row.when==other.when && row.key.equals(other.key)
                && row.clearable==other.clearable && row.title.equals(other.title) && row.body.equals(other.body);
    }

    @Override public CharSequence getAccessibilityClassName() { return Button.class.getName(); }
    @Override public void onInitializeAccessibilityNodeInfo(AccessibilityNodeInfo info) {
        super.onInitializeAccessibilityNodeInfo(info);
        if (row.clearable) {
            info.setDismissable(true);
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_DISMISS);
        }
    }

    @Override public boolean performAccessibilityAction(int action,Bundle args) {
        if (action==AccessibilityNodeInfo.ACTION_DISMISS && row.clearable) {
            remove();
            return true;
        }
        return super.performAccessibilityAction(action,args);
    }

    private void remove() {
        if (removing || !row.clearable) return;
        removing=true;
        row.dismiss(home);
        setEnabled(false);
        content.animate().translationX(home.motion.reduced() ? 0 : -getWidth()).alpha(0)
                .setDuration(home.motion.duration(196)).setInterpolator(Motion.EASE)
                .withEndAction(() -> {
                    if (isAttachedToWindow()) {
                        // Let the owner re-read active alerts after delivery.
                        // A refused dismissal must not leave an invisible row.
                        setVisibility(GONE);
                        changed.run();
                    }
                }).start();
    }
    private int dp(float pixels) { return Math.round(pixels/getResources().getDisplayMetrics().density); }

    @Override public boolean onTouchEvent(MotionEvent e) {
        if (removing || !isEnabled()) return false;
        int action=e.getActionMasked();
        if (action==MotionEvent.ACTION_DOWN) {
            x=e.getRawX(); y=e.getRawY();
            cancelled=swiping=false;
            content.animate().cancel();
            if (!home.motion.reduced()) content.animate().scaleX(.978f).scaleY(.978f).setDuration(105).start();
            return true;
        }
        if (action==MotionEvent.ACTION_POINTER_DOWN || action==MotionEvent.ACTION_CANCEL) cancelled=true;
        float dx=e.getRawX()-x,dy=e.getRawY()-y;
        if (action==MotionEvent.ACTION_MOVE && !cancelled) {
            if (!swiping && Math.abs(dx)>home.px(10) && Math.abs(dx)>Math.abs(dy)*1.5f) {
                swiping=true;
                getParent().requestDisallowInterceptTouchEvent(true);
            }
            if (swiping) {
                float travel=(row.clearable && dx<0) ? dx : dx*.12f;
                content.setTranslationX(travel);
                content.setAlpha(Math.max(.22f,1-Math.abs(travel)/Math.max(1,getWidth())));
            }
        }
        if (action==MotionEvent.ACTION_UP || action==MotionEvent.ACTION_CANCEL) {
            int act=Handset.notice(dp(dx),dp(dy),dp(getWidth()),e.getEventTime()-e.getDownTime(),
                    row.clearable,cancelled);
            if (act==2) remove();
            else {
                content.animate().translationX(0).alpha(1).scaleX(1).scaleY(1)
                        .setDuration(home.motion.duration(355)).setInterpolator(Motion.SPRING).start();
                if (!swiping && act==1) performClick();
            }
        }
        return true;
    }
}
