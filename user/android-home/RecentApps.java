package org.bndroid.preview;

import android.animation.ValueAnimator;
import android.animation.Animator;
import android.animation.AnimatorListenerAdapter;
import android.graphics.Typeface;
import android.text.TextUtils;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;
import java.util.ArrayList;
import java.util.List;

/** Launcher-local recent apps. Reopen by component, with Android retaining
 * ownership of processes and protected window contents. */
final class RecentApps extends FrameLayout {
    private final HomeActivity home;
    private final ArrayList<View> cards=new ArrayList<>();
    private final ArrayList<LaunchTarget> apps=new ArrayList<>();
    private final TextView counter;
    private int index,axis,down=-1;
    private float x,y,offset,lift;
    private ValueAnimator animator;
    private boolean locked,multi;

    RecentApps(HomeActivity host) {
        super(host);
        home=host;
        setClickable(true);
        setBackgroundColor(0x66070b1b);
        setClipChildren(false);
        String title=home.t("Recently Opened","最近打开","最近開いたアプリ","최근에 연 앱");
        setAccessibilityPaneTitle(title);
        TextView header=home.text(title,20);
        header.setTypeface(Typeface.create(Typeface.SANS_SERIF,620,false));
        addView(header,bar(Gravity.TOP,56));
        counter=home.text("",13);
        addView(counter,bar(Gravity.BOTTOM,80));
        setFocusable(true);
    }
    private int px(float v) {return home.px(v);}
    private int dp(float v) {return Math.round(v/getResources().getDisplayMetrics().density);}
    private LayoutParams bar(int side,int h) {
        return new LayoutParams(-1,px(h),side|Gravity.CENTER_HORIZONTAL);
    }
    void update(List<String> recent) {
        String keep=index<apps.size()?apps.get(index).id():null;
        stop();
        for (View card:cards) removeView(card);
        cards.clear();
        apps.clear();
        int selected=-1;
        for (String id:recent) {
            LaunchTarget item=LaunchTarget.byId(home.applications,id);
            if (item==null) continue;
            if (id.equals(keep)) selected=apps.size();
            apps.add(item);
        }
        index=Math.max(0,selected>=0?selected:Math.min(index,apps.size()-1));
        offset=lift=0;
        for (int i=0;i<apps.size();i++) {
            View card=card(apps.get(i));
            cards.add(card);
            addView(card,0,new LayoutParams(-2,-2,Gravity.CENTER));
        }
        position();
        announcePage();
        requestLayout();
    }
    private View card(LaunchTarget app) {
        int tint=0xff32496a;
        FrameLayout lens=home.wall.sheet(37,tint,65);
        lens.setClickable(true);
        lens.setFocusable(true);
        lens.setContentDescription(app.label);
        lens.setOnClickListener(v->open(app,v));
        lens.setOnLongClickListener(v->{remove();return true;});
        lens.setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_YES);
        LinearLayout group=new LinearLayout(home);
        group.setOrientation(LinearLayout.VERTICAL);
        group.setGravity(Gravity.CENTER);
        group.setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
        LaunchTarget.Tile icon=new LaunchTarget.Tile(home,app,true);
        icon.setOnClickListener(null);icon.setOnLongClickListener(null);
        icon.setClickable(false);icon.setLongClickable(false);icon.setFocusable(false);
        group.addView(icon,px(105),px(105));
        TextView text=home.text(app.label,21);
        text.setTypeface(Typeface.create(Typeface.SANS_SERIF,630,false));
        text.setSingleLine(true);text.setEllipsize(TextUtils.TruncateAt.END);
        text.setPadding(px(14),0,px(14),px(15));
        group.addView(text,-1,-2);
        lens.addView(group,new LayoutParams(-1,-1));
        return lens;
    }
    private void open(LaunchTarget app,View view) {
        if (home.recent!=this || locked) return;
        LaunchTarget target=LaunchTarget.byId(home.applications,app.id());
        if (target!=null) home.open(target,view);
    }
    @Override protected void onMeasure(int w,int h) {
        int width=MeasureSpec.getSize(w),height=MeasureSpec.getSize(h)-getPaddingTop()-getPaddingBottom();
        int cardW=Math.min(Math.round(width*.73f),px(364));
        int cardH=Math.min(Math.max(px(94),height-px(153)), Math.round(cardW*1.64f));
        for(View card:cards) {
            LayoutParams p=(LayoutParams)card.getLayoutParams();
            p.width=cardW;p.height=cardH;p.bottomMargin=px(12);
        }
        super.onMeasure(w,h);
    }
    @Override protected void onLayout(boolean changed,int l,int t,int r,int b) {
        super.onLayout(changed,l,t,r,b);
        position();
    }
    private void position() {
        for (int i=0;i<cards.size();i++) {
            View card=cards.get(i);
            float distance=i-index-offset;
            float far=Math.min(1f,Math.abs(distance));
            float scale=home.motion.reduced()?1f:1f-.082f*far;
            card.setScaleX(scale);card.setScaleY(scale);
            card.setTranslationX(Handset.deckOffset(distance)*card.getWidth());
            card.setTranslationY(i==index?lift:0);
            card.setAlpha(i==index?1f-.6f*Math.min(1f,Math.abs(lift)/Math.max(1,getHeight()/2f)):1f-.18f*far);
            boolean visible=distance>=-1.45f && distance<=3.1f;
            card.setVisibility(visible?VISIBLE:INVISIBLE);
            card.setImportantForAccessibility(i==index?IMPORTANT_FOR_ACCESSIBILITY_YES:IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
        }
    }
    private void announcePage() {
        if (apps.isEmpty()) counter.setText(home.t("No recent apps","暂无最近使用的应用","最近使ったアプリはありません","최근 앱 없음"));
        else counter.setText((index+1)+" / "+apps.size()+"   ·   "+home.t(
                "Swipe up to remove from list","上滑移出列表","上にスワイプでリストから削除","위로 쓸어 목록에서 삭제"));
    }
    void stop() {
        if (animator!=null) {
            animator.removeAllUpdateListeners();animator.removeAllListeners();animator.cancel();animator=null;
        }
        locked=false;
        down=-1;
    }
    private void animateTo(float dx,float dy,int duration,Runnable end) {
        stop();
        locked=true;
        float from=offset,up=lift;
        if (home.motion.reduced()) {
            offset=dx;lift=dy;locked=false;end.run();return;
        }
        animator=ValueAnimator.ofFloat(0,1);
        animator.setDuration(duration);animator.setInterpolator(dy==0?Motion.SPRING:Motion.EASE);
        animator.addUpdateListener(frame->{
            float progress=(Float)frame.getAnimatedValue();
            offset=from+(dx-from)*progress;
            lift=up+(dy-up)*progress;
            position();
        });
        animator.addListener(new AnimatorListenerAdapter(){
            @Override public void onAnimationEnd(Animator animation) {
                if(animation!=animator) return;
                animator=null;locked=false;
                end.run();
            }
        });
        animator.start();
    }
    void step(int direction) {
        if(locked) return;
        int next=Math.max(0,Math.min(cards.size()-1,index+direction));
        animateTo(next-index,0,340,()->{
            index=next;offset=0;position();announcePage();
            if(!cards.isEmpty()) cards.get(index).requestFocus();
        });
    }
    private void remove() {
        if(locked || apps.isEmpty()) return;
        final String id=apps.get(index).id();
        animateTo(0,-getHeight(),260,()->home.forget(id));
    }
    @Override public boolean onInterceptTouchEvent(MotionEvent e) { return true; }
    @Override public void onInitializeAccessibilityNodeInfo(android.view.accessibility.AccessibilityNodeInfo info) {
        super.onInitializeAccessibilityNodeInfo(info);
        info.setScrollable(cards.size()>1);
        if(index>0) info.addAction(android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_BACKWARD);
        if(index+1<cards.size()) info.addAction(android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_FORWARD);
    }
    @Override public boolean performAccessibilityAction(int action,android.os.Bundle args) {
        if(action==android.view.accessibility.AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD && index>0) {step(-1);return true;}
        if(action==android.view.accessibility.AccessibilityNodeInfo.ACTION_SCROLL_FORWARD && index+1<cards.size()) {step(1);return true;}
        return super.performAccessibilityAction(action,args);
    }
    private boolean begin(MotionEvent e) {
        x=e.getX();y=e.getY();down=-1;axis=0;multi=false;
        for(int i=0;i<cards.size();i++) {
            View card=cards.get(i);
            float left=card.getX(),top=card.getY();
            if(card.getVisibility()==VISIBLE && x>=left && x<left+card.getWidth()
                    && y>=top && y<top+card.getHeight()) {down=i;break;}
        }
        return true;
    }
    @Override public boolean onTouchEvent(MotionEvent e) {
        int type=e.getActionMasked();
        if(locked) {if(type==MotionEvent.ACTION_DOWN) multi=true;return true;}
        if(type==MotionEvent.ACTION_DOWN) return begin(e);
        if(e.getPointerCount()>1) multi=true;
        if(type==MotionEvent.ACTION_CANCEL || multi) {
            if(type==MotionEvent.ACTION_CANCEL || type==MotionEvent.ACTION_UP) step(0);
            return true;
        }
        float dx=e.getX()-x,dy=e.getY()-y;
        if(type==MotionEvent.ACTION_MOVE && !cards.isEmpty()) {
            if(axis==0 && Math.max(Math.abs(dx),Math.abs(dy))>px(9))
                axis=Math.abs(dx)>Math.abs(dy)?1:2;
            if(axis==1) {
                boolean outer=index==0 && dx<0 || index==cards.size()-1 && dx>0;
                offset=Handset.offset(dx,cards.get(index).getWidth(),outer)/Math.max(1,cards.get(index).getWidth());
            } else if(axis==2 && down==index) {
                lift=dy>0?dy*.32f:dy;
            }
            position();
        }
        if(type==MotionEvent.ACTION_UP) {
            int result=Handset.deckAction(dp(dx),dp(dy),dp(getWidth()),e.getEventTime()-e.getDownTime(),axis);
            if (result==5 && down==index && !apps.isEmpty()) open(apps.get(index),cards.get(index));
            else if (result==5 && down>=0) step(Integer.signum(down-index));
            else if (result==4 || result==5 || cards.isEmpty()) home.closeRecent(true);
            else if (result==3 && down==index) remove();
            else step(result==1?1:result==2?-1:0);
        }
        return true;
    }
}
