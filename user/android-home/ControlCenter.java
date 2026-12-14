package org.bndroid.preview;

import static org.bndroid.preview.ControlGlyphs.*;

import android.animation.ValueAnimator;
import android.content.Intent;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.RectF;
import android.media.AudioManager;
import android.os.Bundle;
import android.provider.Settings;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.Button;
import android.widget.SeekBar;
import android.widget.TextView;
import android.widget.Toast;
import java.util.ArrayList;

/** The pull-down on Home. The OS edge remains available for Android's notification shade. */
final class ControlCenter extends ViewGroup {
    private final HomeActivity home;
    private final ControlGlyphs symbols = new ControlGlyphs();
    private final AudioManager audio;
    private final ArrayList<Cell> cells = new ArrayList<>();
    private final Symbol play, moon, airplane;
    private final Slider level, volume;
    private final TextView playing, mode;
    private final Runnable poll = this::update;
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private int top, bottom;
    private float pull, start;
    private boolean tracking;
    private ValueAnimator animation;

    private static final class Cell {
        final View view;
        final float x, y, w, h;
        Cell(View view, float x, float y, float w, float h) {
            this.view = view; this.x = x; this.y = y; this.w = w; this.h = h;
        }
    }

    ControlCenter(HomeActivity home) {
        super(home);
        this.home = home;
        this.audio = home.getSystemService(AudioManager.class);
        setWillNotDraw(false);
        setClipChildren(false);
        setFocusable(true);
        setClickable(true);
        setAccessibilityPaneTitle(home.t("Control Center", "控制中心", "コントロールセンター", "제어 센터"));
        setOnClickListener(v -> settle(false));
        String edit = home.t("Customize", "自定", "カスタマイズ", "사용자화");
        add(new Symbol(ADD, edit, v -> home.show(LaunchTarget.STYLE, false)), -.04f, -.86f, .73f, .73f);
        add(new Symbol(CLOSE, home.t("Close", "关闭", "閉じる", "닫기"), v -> settle(false)),
                3.31f,-.86f,.73f,.73f);
        plate(0,0,2,2);
        airplane = new Symbol(FLIGHT, home.t("Airplane mode", "飞行模式", "機内モード", "에어플레인 모드"),
                v -> settings(Settings.ACTION_AIRPLANE_MODE_SETTINGS));
        add(airplane,.105f,.105f,.9f,.9f);
        add(new Symbol(CELL, home.t("Network", "网络", "ネットワーク", "네트워크"),
                v -> settings(Settings.Panel.ACTION_INTERNET_CONNECTIVITY)), .995f, .105f, .9f, .9f);
        add(new Symbol(WIFI, "Wi-Fi", v -> settings(Settings.Panel.ACTION_WIFI)),.105f,.995f,.9f,.9f);
        add(new Symbol(BLUETOOTH, home.t("Bluetooth", "蓝牙", "Bluetooth", "Bluetooth"),
                v -> settings(Settings.ACTION_BLUETOOTH_SETTINGS)), .995f,.995f,.9f,.9f);
        plate(2,0,2,2);
        add(new Symbol(WAVE, home.t("Sound", "声音", "サウンド", "사운드"),
                v -> settings(Settings.ACTION_SOUND_SETTINGS)), 2.12f,.095f,.79f,.79f);
        add(new Symbol(MEDIA, home.t("Volume settings", "音量设置", "音量設定", "음량 설정"),
                v -> settings(Settings.Panel.ACTION_VOLUME)), 3.20f,.095f,.71f,.71f);
        playing = home.text("", 14);
        playing.setSingleLine();
        playing.setGravity(Gravity.START | Gravity.CENTER_VERTICAL);
        add(playing,2.18f,.81f,1.72f,.55f);
        add(new Symbol(PREVIOUS, home.t("Previous", "上一首", "前へ", "이전"),
                v -> media(KeyEvent.KEYCODE_MEDIA_PREVIOUS)),2.12f,1.21f,.67f,.73f);
        play = new Symbol(PLAY, home.t("Play or pause", "播放或暂停", "再生・一時停止", "재생 또는 일시 정지"),
                v -> media(KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE));
        add(play,2.64f,1.18f,.72f,.78f);
        add(new Symbol(NEXT, home.t("Next", "下一首", "次へ", "다음"),
                v -> media(KeyEvent.KEYCODE_MEDIA_NEXT)),3.21f,1.21f,.67f,.73f);
        shortcut(0,2,ROTATE,home.t("Display", "显示", "画面表示", "디스플레이"),
                v -> settings(Settings.ACTION_DISPLAY_SETTINGS));
        shortcut(1,2,WINDOWS,home.t("App Library", "应用库", "アプリ一覧", "앱 보관함"),
                v -> home.show(LaunchTarget.LIBRARY, false));
        plate(0,3,2,1);
        moon = new Symbol(MOON, home.t("Dark icons", "深色图标", "ダークアイコン", "다크 아이콘"), v -> theme());
        add(moon,.08f,3.08f,.84f,.84f);
        mode = home.text("",15);
        mode.setGravity(Gravity.CENTER_VERTICAL | Gravity.START);
        mode.setSingleLine();
        mode.setOnClickListener(v -> theme());
        add(mode,.84f,3,1.23f,1);
        add(level = new Slider(true),2,2,1,2);
        add(volume = new Slider(false),3,2,1,2);
        shortcut(0,4,TIMER,home.tools.title(DeskTools.TIMER),v -> {
            home.tools.select(DeskTools.TIMER);
            home.show(LaunchTarget.TOOLS,false);
        });
        tool(1,CALCULATOR,new String[]{"com.darkempire78.opencalculator", "com.google.android.calculator",
                "com.android.calculator", "org.bndroid.bill"}, null,
                home.t("Calculator", "计算器", "計算機", "계산기"));
        shortcut(2,4,PHOTO,home.t("Wallpaper", "壁纸", "壁紙", "배경화면"),
                v -> home.show(LaunchTarget.WALL,false));
        tool(3,CAMERA,new String[]{"com.android.camera2", "com.google.android.GoogleCamera",
                "com.android.camera"}, null,home.t("Camera", "相机", "カメラ", "카메라"));
        shortcut(0,5,GLOBE,home.t("Language", "语言", "言語", "언어"), v -> home.show(LaunchTarget.LANGUAGE,false));
        shortcut(1,5,FIND,home.t("Search", "搜索", "検索", "검색"), v -> home.show(LaunchTarget.LIBRARY,true));
        shortcut(2,5,SLIDERS,home.t("Settings", "设置", "設定", "설정"),
                v -> settings(Settings.ACTION_SETTINGS));
        tool(3,MEDIA,new String[]{"com.brouken.player","com.google.android.apps.youtube.music"},
                Settings.ACTION_SOUND_SETTINGS,home.t("Sound settings", "声音设置", "サウンド設定", "사운드 설정"),5);
        update();
        pull(0);
    }

    private void plate(float x,float y,float width,float height) {
        // Each material is a separate View so its display list survives
        // the whole interactive reveal without resampling the wall.
        add(new Plate(height==1 ? 48 : 35),x,y,width,height);
    }

    private void tool(int x, int icon, String[] names, String fallback, String name) {
        tool(x, icon, names, fallback, name, 4);
    }

    private void tool(int x, int icon, String[] names, String fallback, String name, int row) {
        LaunchTarget app = LaunchTarget.find(home.applications, names);
        if (app != null) shortcut(x,row,icon,app.label,v -> home.open(app,v));
        else if (fallback != null) shortcut(x,row,icon,name,v -> settings(fallback));
        else if (icon == CALCULATOR)
            shortcut(x,row,TIMER,home.t("Time settings", "时间设置", "時刻設定", "시간 설정"),
                    v -> settings(Settings.ACTION_DATE_SETTINGS));
        else shortcut(x,row,PHOTO,home.t("Choose a photo", "选择照片", "写真を選択", "사진 선택"),v -> {
            home.closeControls(false);
            home.choosePhoto();
        });
    }

    private void shortcut(int x, int y, int glyph, String label, OnClickListener click) {
        add(new Symbol(glyph,label,click),x,y,1,1);
    }

    private void add(View v,float x,float y,float width,float height) {
        cells.add(new Cell(v,x,y,width,height));
        addView(v);
    }

    private void media(int key) {
        try {
            audio.dispatchMediaKeyEvent(new KeyEvent(KeyEvent.ACTION_DOWN,key));
            audio.dispatchMediaKeyEvent(new KeyEvent(KeyEvent.ACTION_UP,key));
            removeCallbacks(poll);
            postDelayed(poll,280);
        } catch (RuntimeException missing) {
            settings(Settings.Panel.ACTION_VOLUME);
        }
    }

    private void settings(String action) {
        try {
            home.startActivity(new Intent(action));
            home.closeControls(false);
        } catch (RuntimeException missing) {
            if (!Settings.ACTION_SETTINGS.equals(action)) settings(Settings.ACTION_SETTINGS);
            else Toast.makeText(home, home.t("Unavailable", "暂不可用", "利用できません", "사용할 수 없음"),
                    Toast.LENGTH_SHORT).show();
        }
    }

    private void theme() {
        Appearance a = home.appearance;
        if (a.style == Appearance.DARK) a.style = home.prefs.getInt("beforeDark", Appearance.LIGHT);
        else {
            home.prefs.edit().putInt("beforeDark",a.style).apply();
            a.style = Appearance.DARK;
        }
        home.styleChanged(false);
        update();
    }

    void update() {
        removeCallbacks(poll);
        boolean dark = home.appearance.style == Appearance.DARK;
        boolean active = audio != null && audio.isMusicActive();
        play.glyph = active ? PAUSE : PLAY;
        play.invalidate();
        playing.setText(active ? home.t("Playing", "正在播放", "再生中", "재생 중") :
                home.t("Not Playing", "未在播放", "停止中", "재생 중 아님"));
        mode.setText(dark ? home.t("Dark", "深色", "ダーク", "다크") :
                home.t("Light", "浅色", "ライト", "라이트"));
        moon.mark(dark ? 0xfffdfdff : 0, dark ? 0xff5453dc : Color.WHITE);
        airplane.mark(Settings.Global.getInt(home.getContentResolver(),
                Settings.Global.AIRPLANE_MODE_ON, 0) == 1 ? 0xffff9700 : 0, Color.WHITE);
        level.read();
        volume.read();
        if (isAttachedToWindow() && getWindowVisibility() == VISIBLE) postDelayed(poll,1000);
    }

    private class Plate extends View {
        private final int radius;
        private final RectF bounds = new RectF();

        Plate(int radius) {
            super(home);
            this.radius = radius;
            setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
        }

        @Override protected void onDraw(Canvas c) {
            bounds.set(0,0,getWidth(),getHeight());
            home.wall.drawGlass(c,bounds,home.px(radius),getLeft(),getTop(),0xff10152b,91);
        }
    }

    private final class Symbol extends Plate {
        private int glyph, background, ink = Color.WHITE;
        Symbol(int glyph, String name, OnClickListener action) {
            super(49);
            this.glyph = glyph;
            setContentDescription(name);
            setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_YES);
            setFocusable(true);
            setOnClickListener(action);
        }
        void mark(int background, int color) {
            if (this.background != background || this.ink != color) {
                this.background = background;
                ink = color;
                setSelected(background != 0);
                invalidate();
            }
        }
        @Override public CharSequence getAccessibilityClassName() { return Button.class.getName(); }
        @Override protected void drawableStateChanged() {
            super.drawableStateChanged();
            home.motion.press(this,isPressed());
            invalidate();
        }
        @Override protected void onDraw(Canvas c) {
            float side = Math.min(getWidth(),getHeight());
            float x = getWidth()*.5f, y = getHeight()*.5f;
            boolean transport = glyph == PLAY || glyph == PAUSE || glyph == PREVIOUS || glyph == NEXT;
            boolean heading = glyph == ADD || glyph == CLOSE;
            if (!transport && !heading) {
                if (background == 0) super.onDraw(c);
                else {
                    paint.setColor(background);
                    c.drawCircle(x,y,side*.5f,paint);
                }
            }
            if (isPressed() || isFocused()) {
                paint.setColor(0x48ffffff);
                c.drawCircle(x,y,side*.5f,paint);
            }
            symbols.draw(c,glyph,x,y,Math.min(home.px(33),side*(transport || heading ? .56f : .52f)),ink);
        }
    }

    private final class Slider extends Plate {
        private final boolean brightness;
        private final RectF area = new RectF();
        private final android.graphics.Path clip = new android.graphics.Path();
        private float value;
        private boolean pressed, moved;
        private float from;
        Slider(boolean brightness) {
            super(50);
            this.brightness = brightness;
            setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_YES);
            setContentDescription(brightness ? home.t("Home brightness", "桌面亮度", "ホームの明るさ", "홈 밝기")
                    : home.t("Media volume", "媒体音量", "メディア音量", "미디어 볼륨"));
            setFocusable(true);
            setClickable(true);
        }
        void read() {
            if (pressed) return;
            float old = value;
            int channel = AudioManager.STREAM_MUSIC;
            value = brightness ? home.prefs.getInt("light",100)/100f :
                    audio.getStreamVolume(channel)/(float)Math.max(1,audio.getStreamMaxVolume(channel));
            if (old != value) invalidate();
        }
        private void apply(float next) {
            value = Math.min(1, Math.max(0, next));
            if (brightness) home.brightness(Math.round(value*100));
            else try {
                int channel = AudioManager.STREAM_MUSIC;
                if (audio.isVolumeFixed()) {
                    if (!pressed) settings(Settings.Panel.ACTION_VOLUME);
                } else audio.setStreamVolume(channel,Math.round(value*audio.getStreamMaxVolume(channel)),0);
            } catch (RuntimeException unavailable) {
                if (!pressed) settings(Settings.Panel.ACTION_VOLUME);
            }
            invalidate();
        }
        @Override public boolean performClick() {
            super.performClick();
            return true;
        }
        @Override public boolean onTouchEvent(MotionEvent event) {
            int action = event.getActionMasked();
            if (action == MotionEvent.ACTION_DOWN) {
                pressed = true;
                moved = false;
                from = event.getY();
                getParent().requestDisallowInterceptTouchEvent(true);
            }
            if (action == MotionEvent.ACTION_MOVE) {
                if (Math.abs(event.getY()-from) > home.px(3)) moved = true;
                if (moved) apply(1-event.getY()/getHeight());
            }
            if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
                pressed = false;
                if (action == MotionEvent.ACTION_UP) {
                    apply(1-event.getY()/getHeight());
                    if (!moved) performClick();
                }
                read();
            }
            return true;
        }
        @Override public boolean onKeyDown(int code, KeyEvent event) {
            if (code == KeyEvent.KEYCODE_DPAD_UP || code == KeyEvent.KEYCODE_DPAD_DOWN) {
                apply(value + (code == KeyEvent.KEYCODE_DPAD_UP ? .1f : -.1f));
                return true;
            }
            return super.onKeyDown(code,event);
        }
        @Override public CharSequence getAccessibilityClassName() { return SeekBar.class.getName(); }
        @Override public void onInitializeAccessibilityNodeInfo(AccessibilityNodeInfo info) {
            super.onInitializeAccessibilityNodeInfo(info);
            info.setRangeInfo(new AccessibilityNodeInfo.RangeInfo(
                    AccessibilityNodeInfo.RangeInfo.RANGE_TYPE_INT,0,100,Math.round(100*value)));
            info.setScrollable(true);
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_PROGRESS);
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_FORWARD);
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_BACKWARD);
        }
        @Override public boolean performAccessibilityAction(int action, Bundle args) {
            if (action == AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_PROGRESS.getId()
                    && args != null && args.containsKey(AccessibilityNodeInfo.ACTION_ARGUMENT_PROGRESS_VALUE)) {
                float percent = args.getFloat(AccessibilityNodeInfo.ACTION_ARGUMENT_PROGRESS_VALUE);
                if (!Float.isFinite(percent)) return false;
                apply(percent*.01f);
                return true;
            }
            if (action == AccessibilityNodeInfo.ACTION_SCROLL_FORWARD ||
                    action == AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD) {
                apply(value + (action == AccessibilityNodeInfo.ACTION_SCROLL_FORWARD ? .1f : -.1f));
                return true;
            }
            return super.performAccessibilityAction(action,args);
        }
        @Override protected void onDraw(Canvas c) {
            super.onDraw(c);
            float w = getWidth(), h = getHeight(), r = .5f*w;
            area.set(0,0,w,h);
            Glass.shape(clip,area,r);
            c.save();
            c.clipPath(clip);
            paint.setColor(isFocused() ? 0xffc9eaff : Color.WHITE);
            c.drawRect(0,h*(1-value),w,h,paint);
            c.restore();
            symbols.draw(c,brightness ? SUN : value == 0 ? MUTE : SPEAKER,r,h-r,w*.48f,
                    value > .235f ? 0xff45516d : 0xffeff3ff);
        }
    }

    void insets(int top, int bottom) {
        this.top = top;
        this.bottom = bottom;
        requestLayout();
    }

    private float pitch, inset, gap, origin;
    @Override protected void onMeasure(int ws, int hs) {
        int w = MeasureSpec.getSize(ws), h = MeasureSpec.getSize(hs);
        setMeasuredDimension(w,h);
        pitch = Math.max(1,Math.min((w-home.px(22))/4f, (h-top-bottom-home.px(46))/7f));
        inset = (w-pitch*4)/2;
        gap = pitch*.16f;
        origin = top+pitch+(h-top-bottom-pitch*7)*.34f;
        for (Cell cell : cells) {
            cell.view.measure(MeasureSpec.makeMeasureSpec(Math.max(1, Math.round(cell.w*pitch-gap)), MeasureSpec.EXACTLY),
                    MeasureSpec.makeMeasureSpec(Math.max(1,Math.round(cell.h*pitch-gap)), MeasureSpec.EXACTLY));
        }
    }

    @Override protected void onLayout(boolean changed,int l,int t,int r,int b) {
        for (Cell cell : cells) {
            int x = Math.round(inset+cell.x*pitch+gap/2), y = Math.round(origin+cell.y*pitch+gap/2);
            cell.view.layout(x,y,x+cell.view.getMeasuredWidth(),y+cell.view.getMeasuredHeight());
        }
    }

    @Override protected void onDraw(Canvas c) {
        home.wall.frost(c);
        c.drawColor(0x7e0b1028);
    }

    void pull(float progress) {
        pull = Math.max(0,Math.min(1,progress));
        setAlpha(Math.min(1,pull*1.6f));
        home.covered(pull >= .999f);
        home.controlScale(1-.053f*pull);
        if (home.motion.reduced()) return;
        float rest = 1-pull;
        for (Cell cell : cells) {
            float phase = rest*Math.min(1,rest+.28f+Math.max(0,cell.y)*.105f);
            cell.view.setTranslationY(-home.px(116)*phase);
            cell.view.setScaleX(1-.16f*phase);
            cell.view.setScaleY(1-.16f*phase);
        }
    }

    void settle(boolean open) {
        stopMotion();
        if (home.motion.reduced()) {
            pull(open ? 1 : 0);
            if (!open) home.closeControls(false);
            return;
        }
        animation = ValueAnimator.ofFloat(pull,open ? 1 : 0);
        animation.setDuration(open ? 395 : 231);
        animation.setInterpolator(open ? Motion.SPRING : Motion.EASE);
        animation.addUpdateListener(a -> pull((float)a.getAnimatedValue()));
        animation.addListener(new android.animation.AnimatorListenerAdapter() {
            @Override public void onAnimationEnd(android.animation.Animator ended) {
                if (animation != ended) return;
                animation = null;
                if (!open) home.closeControls(false);
            }
        });
        animation.start();
    }

    private void stopMotion() {
        if (animation != null) {
            ValueAnimator old = animation;
            animation = null;
            old.cancel();
        }
    }

    void stop() {
        stopMotion();
        removeCallbacks(poll);
    }

    @Override protected void onAttachedToWindow() { super.onAttachedToWindow(); update(); }
    @Override protected void onWindowVisibilityChanged(int state) {
        super.onWindowVisibilityChanged(state);
        if (volume == null) return;
        if (state == VISIBLE) update(); else removeCallbacks(poll);
    }
    @Override protected void onDetachedFromWindow() { stop(); super.onDetachedFromWindow(); }

    @Override public boolean onInterceptTouchEvent(MotionEvent event) {
        if (event.getActionMasked() == MotionEvent.ACTION_DOWN) {
            start = event.getY();
            tracking = false;
        } else if (event.getActionMasked() == MotionEvent.ACTION_MOVE && start-event.getY()>home.px(15)) {
            stopMotion();
            tracking = true;
        }
        return tracking;
    }

    @Override public boolean onTouchEvent(MotionEvent event) {
        if (event.getActionMasked() == MotionEvent.ACTION_DOWN) {
            start = event.getY();
            tracking = false;
        }
        float dy = start-event.getY();
        if (event.getActionMasked() == MotionEvent.ACTION_MOVE && (tracking || dy>home.px(15))) {
            stopMotion();
            tracking = true;
            pull(1-dy/(getHeight()*.42f));
        }
        if (tracking && event.getActionMasked() == MotionEvent.ACTION_UP) {
            tracking = false;
            settle(dy < home.px(68));
            return true;
        }
        if (event.getActionMasked() == MotionEvent.ACTION_CANCEL) {
            tracking = false;
            settle(true);
            return true;
        }
        return tracking || super.onTouchEvent(event);
    }
}
