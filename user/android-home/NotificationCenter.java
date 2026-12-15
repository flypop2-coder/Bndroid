package org.bndroid.preview;

import static org.bndroid.preview.ControlGlyphs.*;

import android.app.AlertDialog;
import android.content.Context;
import android.content.Intent;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.Shader;
import android.graphics.Typeface;
import android.os.Bundle;
import android.provider.Settings;
import android.text.format.DateFormat;
import android.view.Gravity;
import android.view.View;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

import java.text.SimpleDateFormat;
import java.util.Collections;
import java.util.Date;
import java.util.List;

/** A pull-down inside Home. The OS owns the status bar, permission
 * prompts and lock screen. No saved notification history in this APK. */
final class NotificationCenter extends PullPanel {
    private final Paint shade=new Paint(Paint.ANTI_ALIAS_FLAG);
    private final ControlGlyphs symbols=new ControlGlyphs();
    private final LinearLayout mast,stack,cards;
    private final TextView date,clock,empty,countdown;
    private final ScrollView scroll;
    private final View timer,access,shortcut;
    private final Runnable tick=this::clock;
    private final Runnable reload=this::load;
    private final Runnable change=this::schedule;
    private List<PhoneNotice> items=Collections.emptyList();
    private boolean observing;
    private AlertDialog permissionPrompt;
    private int generation;
    private long minute=-1;
    private float offset;

    static String title(HomeActivity h) {
        return h.t("Notification Center","通知中心","通知センター","알림 센터");
    }

    NotificationCenter(HomeActivity h) {
        super(h);
        setAccessibilityPaneTitle(title(h));
        mast=column();
        date=h.text("",20);
        date.setSingleLine(true);
        date.setTextColor(0xf4ffffff);
        date.setShadowLayer(h.px(6),0,h.px(1),0x70061938);
        mast.addView(date,-1,-2);
        clock=h.text("",102);
        clock.setIncludeFontPadding(false);
        clock.setTypeface(Typeface.create(Typeface.DEFAULT,725,false));
        clock.setTextColor(0xebffffff);
        clock.setLetterSpacing(-.045f);
        clock.setSingleLine(true);
        clock.setAutoSizeTextTypeUniformWithConfiguration(38,109,1,android.util.TypedValue.COMPLEX_UNIT_DIP);
        clock.setShadowLayer(h.px(9),0,h.px(4),0x3803173c);
        mast.addView(clock,-1,h.px(124));
        addView(mast,new LayoutParams(-1,-2,Gravity.TOP));

        stack=column();
        LinearLayout bar=new LinearLayout(h);
        bar.setGravity(Gravity.CENTER_VERTICAL);
        bar.setPadding(h.px(11),0,h.px(4),h.px(4));
        TextView title=h.text(title(h),22);
        title.setTypeface(Typeface.create(Typeface.DEFAULT,650,false));
        title.setAutoSizeTextTypeUniformWithConfiguration(14,22,1,android.util.TypedValue.COMPLEX_UNIT_SP);
        title.setGravity(Gravity.CENTER_VERTICAL|Gravity.START);
        title.setSingleLine(true);
        title.setAccessibilityHeading(true);
        title.setShadowLayer(h.px(5),0,h.px(1),0x90001330);
        bar.addView(title,new LinearLayout.LayoutParams(0,h.px(42),1));
        bar.addView(button(CLOSE,h.t("Close","关闭","閉じる","닫기"),v->settle(false)),h.px(40),h.px(40));
        stack.addView(bar,-1,-2);

        FrameLayout live=h.wall.sheet(26,0xff0e1420,176);
        countdown=h.text("",21);
        countdown.setSingleLine(true);
        countdown.setAutoSizeTextTypeUniformWithConfiguration(12,21,1,android.util.TypedValue.COMPLEX_UNIT_SP);
        countdown.setTextColor(0xffffbd50);
        countdown.setGravity(Gravity.CENTER_VERTICAL|Gravity.START);
        countdown.setPadding(h.px(59),0,h.px(17),0);
        live.addView(new View(h) {
            @Override protected void onDraw(Canvas c) {
                symbols.draw(c,TIMER,getWidth()*.5f,getHeight()*.5f,h.px(30),0xffffae30);
            }
        },new LayoutParams(h.px(61),h.px(64)));
        countdown.setTypeface(Typeface.create(Typeface.DEFAULT,640,false));
        live.addView(countdown,new LayoutParams(-1,h.px(64)));
        live.setFocusable(true);
        live.setOnClickListener(v->openTimer());
        timer=live;
        timer.setVisibility(GONE);
        stack.addView(timer,-1,-2);
        scroll=new ScrollView(h);
        scroll.setVerticalScrollBarEnabled(false);
        scroll.setOverScrollMode(OVER_SCROLL_IF_CONTENT_SCROLLS);
        cards=column();
        scroll.addView(cards,new LayoutParams(-1,-2));
        stack.addView(scroll,-1,-2);
        empty=h.text(h.t("No Older Notifications","没有更早的通知",
                "過去の通知はありません","이전 알림 없음"),15);
        empty.setTextColor(0xf2ffffff);
        empty.setShadowLayer(h.px(4),0,h.px(1),0x80011022);
        empty.setVisibility(INVISIBLE);
        stack.addView(empty,-1,h.px(62));
        addView(stack,new LayoutParams(-1,-2,Gravity.BOTTOM));

        access=button(SLIDERS,accessLabel(),v->permissions());
        addView(access,new LayoutParams(h.px(55),h.px(55),Gravity.BOTTOM|Gravity.START));
        if (home.previewOnly()) access.setVisibility(GONE);
        LaunchTarget camera=LaunchTarget.camera(h.applications,h.previewOnly());
        shortcut=camera==null ? button(TIMER,h.tools.title(DeskTools.TIMER),v->openTimer())
                : button(CAMERA,camera.label,v->h.open(camera,v));
        addView(shortcut,new LayoutParams(h.px(55),h.px(55),Gravity.BOTTOM|Gravity.END));
        pull(0);
    }

    private LinearLayout column() {
        LinearLayout rows=new LinearLayout(home);
        rows.setOrientation(LinearLayout.VERTICAL);
        return rows;
    }

    private void openTimer() {
        home.tools.select(DeskTools.TIMER);
        home.show(LaunchTarget.TOOLS,false);
    }

    private View button(int glyph,String name, OnClickListener handler) {
        View v=new View(home) {
            private final android.graphics.RectF ring=new android.graphics.RectF();
            private final int[] screen=new int[2];
            @Override protected void onDraw(Canvas c) {
                float center=getWidth()*.5f, inset=glyph==CLOSE ? home.px(3) : 0;
                ring.set(inset,inset,getWidth()-inset,getHeight()-inset);
                getLocationInWindow(screen);
                home.wall.drawGlass(c,ring,center,screen[0],screen[1]-Math.round(offset),0xff07122c,isPressed()?176:116);
                symbols.draw(c,glyph,center,center,home.px(glyph==CLOSE?17:26),Color.WHITE);
            }
            @Override protected void drawableStateChanged() {
                super.drawableStateChanged();
                home.motion.press(this,isPressed());
                invalidate();
            }
            @Override public CharSequence getAccessibilityClassName() { return Button.class.getName(); }
        };
        v.setContentDescription(name);
        v.setFocusable(true);
        v.setOnClickListener(handler);
        return v;
    }

    @Override protected void onMeasure(int ws,int hs) {
        int height=MeasureSpec.getSize(hs)-top-bottom;
        boolean compact=height<home.px(552);
        ((LayoutParams)mast.getLayoutParams()).topMargin=top+home.px(compact?5:42);
        clock.getLayoutParams().height=home.px(compact ? 68 : 124);
        LayoutParams tray=(LayoutParams)stack.getLayoutParams();
        tray.topMargin=top+home.px(compact?112:228);
        tray.leftMargin=tray.rightMargin=home.px(13);
        tray.bottomMargin=bottom+home.px(compact?76:114);
        LayoutParams a=(LayoutParams)access.getLayoutParams(),b=(LayoutParams)shortcut.getLayoutParams();
        a.leftMargin=b.rightMargin=home.px(32);
        a.bottomMargin=b.bottomMargin=bottom+home.px(compact?10:24);
        super.onMeasure(ws,hs);
    }

    @Override protected void onSizeChanged(int w,int h,int oldW,int oldH) {
        shade.setShader(new LinearGradient(0,0,0,h,new int[]{0x32080b23,0x120b0d23,0x13070b23,0x5503081b},
                new float[]{0,.25f,.47f,1},Shader.TileMode.CLAMP));
    }

    @Override protected void onDraw(Canvas c) {
        home.wall.draw(c);
        c.drawRect(0,0,getWidth(),getHeight(),shade);
    }

    @Override void reveal(float rest) {
        offset=-home.root.getHeight()*.85f*rest;
        setTranslationY(offset);
        mast.setTranslationY(-home.px(40)*rest);
        stack.setTranslationY(home.px(42)*rest);
    }

    @Override boolean dragToClose(float x,float y) {
        return y<stack.getTop()+scroll.getTop() || y>=stack.getBottom() || !scroll.canScrollVertically(1);
    }

    private void clock() {
        removeCallbacks(tick);
        if (!observing) return;
        long now=System.currentTimeMillis();
        if (minute!=now/60_000) {
            minute=now/60_000;
            String pattern=home.t("EEEE, MMMM d","M月d日 EEEE","M月d日 EEEE","M월 d일 EEEE");
            date.setText(new SimpleDateFormat(pattern,home.language.locale).format(new Date(now)));
            clock.setText(time(now));
            stamps(now);
        }
        timer.setVisibility(home.tools.active() ? VISIBLE : GONE);
        if (home.tools.active()) {
            String state=home.tools.running() ? home.tools.title(DeskTools.TIMER) :
                    home.tools.complete() ? home.t("Time’s up","计时结束","時間です","타이머 종료")
                            : home.t("Paused","已暂停","一時停止","일시 정지");
            countdown.setText(state+"     "+home.tools.readout());
        }
        long delay=60_000-now%60_000;
        if (home.tools.running()) delay=Math.min(delay,home.tools.remaining()%1000+25);
        postDelayed(tick,delay);
    }
    private String time(long when) {
        return new SimpleDateFormat(DateFormat.is24HourFormat(home) ? "HH:mm" : "h:mm",
                home.language.locale).format(new Date(when));
    }
    private void stamps(long now) {
        for (int i=0;i<items.size();++i) {
            long when=items.get(i).when;
            long diff=Math.max(0,(now-when)/60_000);
            String stamp=diff==0 ? home.t("now","现在","今","지금") : diff<60 ?
                    String.format(home.language.locale,home.t("%dm ago","%d分钟前","%d分前","%d분 전"),diff)
                    : diff<24*60 ? time(when)
                    : new SimpleDateFormat("M/d",home.language.locale).format(new Date(when));
            ((NoticeCard)cards.getChildAt(i)).stamp(stamp);
        }
    }

    private void schedule() {
        if (!observing) return;
        removeCallbacks(reload);
        postDelayed(reload,95);
    }
    private void load() {
        if (!observing || home.worker.isShutdown()) return;
        if (home.previewOnly()) { show(java.util.Collections.emptyList()); return; }
        int token=++generation;
        Context app=home.getApplicationContext();
        home.worker.execute(()-> {
            Bundle note=PhoneNotice.notebook(app,null);
            boolean granted=PhoneNotice.allowed(app);
            home.runOnUiThread(()-> {
                if (!observing || generation!=token || !isAttachedToWindow()) return;
                show(PhoneNotice.collect(home,note,granted && PhoneNotice.allowed(home)));
            });
        });
    }

    private void show(List<PhoneNotice> rows) {
        for (int i=0;i<rows.size();++i) {
            PhoneNotice row=rows.get(i);
            if (cards.getChildCount()>i) {
                if (((NoticeCard)cards.getChildAt(i)).matches(row)) continue;
                cards.removeViewAt(i);
            }
            LinearLayout.LayoutParams spec=new LinearLayout.LayoutParams(-1,-2);
            spec.topMargin=home.px(6);
            cards.addView(new NoticeCard(home,row,change),i,spec);
        }
        int count=rows.size();
        if (cards.getChildCount()>count) cards.removeViews(count,cards.getChildCount()-count);
        items=rows;
        empty.setVisibility(rows.isEmpty() && !home.tools.active()?VISIBLE:GONE);
        stamps(System.currentTimeMillis());
    }

    @Override void update() {
        if (!isAttachedToWindow() || getWindowVisibility()!=VISIBLE || home.isDestroyed()) return;
        if (!observing) NoticeListener.observe(change);
        observing=true;
        minute=-1;
        clock();
        schedule();
    }

    @Override void pause() {
        if (permissionPrompt!=null) {
            permissionPrompt.dismiss();
            permissionPrompt=null;
        }
        observing=false;
        ++generation;
        NoticeListener.detach(change);
        removeCallbacks(tick);
        removeCallbacks(reload);
        items=Collections.emptyList();
        cards.removeAllViews();
        empty.setVisibility(INVISIBLE);
    }

    private String accessLabel() {
        return home.t("Notification Access","通知使用权","通知へのアクセス","알림 접근 권한");
    }
    private void permissions() {
        String explanation=home.t(
                "Android can let Bndroid read all notifications. Home shows alerts from apps in your library on this profile and hides private text. Nothing is saved or sent. You can turn off access in Settings at any time.",
                "Android 可授权 Bndroid 读取全部通知。桌面只显示当前用户应用库中的应用提醒，并隐藏私密正文。通知不会保存或上传。你可以随时在设置中关闭权限。",
                "Android で許可すると Bndroid はすべての通知を読み取れます。ホームにはこのプロファイルのアプリライブラリからの通知のみが表示され、非公開の内容は隠されます。保存や送信はしません。設定でいつでも許可を取り消せます。",
                "Android에서 허용하면 Bndroid가 모든 알림을 읽을 수 있습니다. 홈에는 현재 프로필의 앱 보관함 알림만 표시하고 비공개 내용은 숨깁니다. 알림은 저장하거나 전송하지 않습니다. 설정에서 언제든지 권한을 해제할 수 있습니다.");
        permissionPrompt=new AlertDialog.Builder(home).setTitle(accessLabel()).setMessage(explanation)
                .setNegativeButton(home.t("Cancel","取消","キャンセル","취소"),null)
                .setPositiveButton(home.t("Open Settings","打开设置","設定を開く","설정 열기"),(d,which)->settings()).show();
    }
    private void settings() {
        try {
            home.startActivity(new Intent(Settings.ACTION_NOTIFICATION_LISTENER_DETAIL_SETTINGS)
                    .putExtra(Settings.EXTRA_NOTIFICATION_LISTENER_COMPONENT_NAME,
                            NoticeListener.component(home).flattenToString()));
        } catch (RuntimeException absent) {
            try { home.startActivity(new Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS)); }
            catch (RuntimeException unavailable) {
                Toast.makeText(home,home.t("Settings unavailable","设置不可用","設定を開けません",
                        "설정을 열 수 없습니다"),Toast.LENGTH_SHORT).show();
            }
        }
    }
}
