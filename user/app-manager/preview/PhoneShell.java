package org.bndroid.preview;

import android.app.Activity;
import android.graphics.*;
import android.os.IBinder;
import android.os.Parcel;
import android.os.RemoteException;
import android.text.TextUtils;
import android.util.Log;
import android.view.MotionEvent;

import java.io.InputStream;
import java.text.SimpleDateFormat;
import java.util.Date;
import java.util.zip.ZipFile;

/** System edges for the 720 by 1600 software display. One live task owns the card. */
final class PhoneShell {
    static final int PASS = 0, CONSUME = 1, BACK = 2, PARK = 3, RESUME = 4, CLOSE = 5, REPLAY = 6,
            HOME = 7, SHADE = 8, SWITCH = 9;
    private static final int EDGE = 1, TOP = 2, BOTTOM = 3, PANEL = 4, CARD = 5, DESK = 6;
    private static final String TAG = "bndroid-preview";
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private int track, startX, startY, x, y, dim;
    private boolean shade, light;
    private String title = "";
    private Bitmap wallpaper, icons, thumbnail;
    private boolean secure;
    private final RectF card = new RectF(126, 301, 594, 1341);
    private final PreviewLanguage language;
    private final TaskHome home;
    static final int PARK_TASK = 4, RESTORE_TASK = 5, STOPPED = 6, ATTACH_HOME = 7, APP_PARKING = 8;
    private final SimpleDateFormat time, date;

    void peerAvailable(boolean available) { home.peerAvailable = available; }

    PhoneShell(PreviewLanguage language, String peer, String peerTitle) {
        this.language = language;
        home = new TaskHome(language, peer, peerTitle);
        time = new SimpleDateFormat("HH:mm", language.locale);
        date = new SimpleDateFormat(language.text("EEE, MMM d", "M月d日  EEEE",
                "M月d日  EEEE", "M월 d일 EEEE"), language.locale);
    }

    boolean command(IBinder grant, int code) throws RemoteException {
        Parcel request = Parcel.obtain(grant), reply = Parcel.obtain();
        try {
            request.writeInterfaceToken(ToastOverlay.GRANT);
            if (!grant.transact(code, request, reply, 0)) throw new RemoteException("Overview transition");
            reply.readException();
            boolean ready = (code != STOPPED && code != APP_PARKING) || reply.readInt() != 0;
            if (reply.dataAvail() != 0) throw new RemoteException("Overview reply");
            return ready;
        } finally {
            request.recycle();
            reply.recycle();
        }
    }

    private void ensureArt() {
        if (wallpaper == null) {
            try (ZipFile apk = new ZipFile("/system/preview.apk");
                 InputStream wall = apk.getInputStream(apk.getEntry("assets/alpine.webp"));
                 InputStream atlas = apk.getInputStream(apk.getEntry("assets/launcher_icons.png"))) {
                wallpaper = BitmapFactory.decodeStream(wall);
                icons = BitmapFactory.decodeStream(atlas);
                if (wallpaper == null || icons == null) throw new IllegalStateException("Missing shell art");
            } catch (java.io.IOException e) {
                throw new IllegalStateException("Reading shell assets", e);
            }
        }
    }

    void snapshot(Activity activity, Bitmap frame, boolean securePanel, boolean goHome) {
        ensureArt();
        title = activity.getPackageName();
        try {
            CharSequence name = activity.getApplicationInfo().loadLabel(activity.getPackageManager());
            if (!TextUtils.isEmpty(name)) title = name.toString();
        } catch (RuntimeException ignored) { /* use the installed package name */ }
        title = home.label(activity.getPackageName(), title);
        home.bind(activity, title);
        home.show(goHome ? TaskHome.HOME : TaskHome.RECENTS);
        secure = securePanel || (activity.getWindow().getAttributes().flags
                & android.view.WindowManager.LayoutParams.FLAG_SECURE) != 0;
        if (thumbnail != null) thumbnail.recycle();
        thumbnail = secure ? null : Bitmap.createScaledBitmap(frame, 468, 1040, true);
        track = 0;
        shade = false;
    }

    void reset() {
        track = 0;
        shade = false;
        if (thumbnail != null) thumbnail.recycle();
        thumbnail = null;
    }

    boolean shadeOpen() { return shade; }
    boolean clockChanged(boolean parked) { return (parked || shade) && home.stale(); }
    String frameName() { return shade ? "CONTROL" : home.frameName(); }
    void parkedKey(int scan, int meta, boolean repeat) {
        if (!shade && track == 0) home.key(scan, meta, repeat);
    }

    boolean parkedBack() {
        if (back()) return true;
        if (home.recents()) return false;
        return home.back();
    }

    boolean back() {
        if (!shade) return false;
        shade = false;
        track = 0;
        Log.i(TAG, "PREVIEW_SHADE closed");
        return true;
    }

    int downX() { return startX; }
    int downY() { return startY; }

    int touch(boolean parked, int action, int px, int py) {
        x = px;
        y = py;
        if (action == MotionEvent.ACTION_DOWN) {
            startX = x;
            startY = y;
            track = y < 46 && !shade ? TOP : y >= 1552 && !shade ? BOTTOM
                    : (x < 30 || x >= 690) ? EDGE : shade ? PANEL
                    : parked ? (home.recents() ? CARD : DESK) : 0;
        }
        if (track == 0) return PASS;
        int dx = x - startX, dy = y - startY;
        if (track == PANEL && startY >= 508 && startY <= 650 && startX >= 48 && startX < 672)
            dim = Math.max(0, Math.min(156, (616 - x) * 156 / 443));
        if (action != MotionEvent.ACTION_UP) return CONSUME;
        int gesture = track;
        track = 0;
        boolean tap = Math.abs(dx) < 20 && Math.abs(dy) < 20;
        if (gesture == CARD) {
            if (card.contains(startX, startY) && dy < -280 && -dy > Math.abs(dx)) return CLOSE;
            if (tap && !card.contains(startX, startY)) home.show(TaskHome.HOME);
            else if (tap || dy > 150) return RESUME;
            return CONSUME;
        }
        if (gesture == DESK) {
            if (!tap) return CONSUME;
            int decision = home.tap(startX, startY);
            if (decision == SHADE) {
                shade = true;
                Log.i(TAG, "PREVIEW_SHADE opened");
                return CONSUME;
            }
            return decision;
        }
        if (gesture == PANEL) {
            if ((startY > 650 && (tap || dy < -95)) || (startY < 508 && dy < -95)) back();
            else if (tap && startY >= 291 && startY < 470) {
                if (startX >= 48 && startX <= 346) light = !light;
                else if (startX >= 374 && startX <= 672) {
                    shade = false;
                    if (!parked) return PARK;
                    home.show(TaskHome.RECENTS);
                }
            }
            return CONSUME;
        }
        if (gesture == TOP && dy > 144 && dy > Math.abs(dx)) {
            shade = true;
            Log.i(TAG, "PREVIEW_SHADE opened");
        } else if (gesture == BOTTOM && dy < -165 && -dy > Math.abs(dx)) {
            boolean goHome = dy <= -480;
            if (!parked) return goHome ? HOME : PARK;
            home.show(goHome || home.recents() ? TaskHome.HOME : TaskHome.RECENTS);
        } else if (gesture == EDGE && (startX < 30 ? dx : -dx) > 132 && Math.abs(dx) > Math.abs(dy)) {
            if (!parked) return BACK;
            if (!back() && !home.back()) return RESUME;
        } else if (tap && !shade && !parked) return REPLAY;
        return CONSUME;
    }

    private void box(Canvas c, float l, float t, float r, float b, float radius, int color) {
        paint.setColor(color);
        c.drawRoundRect(l, t, r, b, radius, radius, paint);
    }

    private void text(Canvas c, String value, int x, int y, int size, int color, boolean bold) {
        paint.setTypeface(bold ? Typeface.DEFAULT_BOLD : Typeface.DEFAULT);
        paint.setColor(color);
        paint.setTextSize(size);
        paint.setTextAlign(Paint.Align.CENTER);
        c.drawText(value, x, y, paint);
    }

    private void handle(Canvas c, int color) { box(c, 244, 1570, 476, 1580, 5, color); }

    void overview(Canvas c) {
        paint.setColor(Color.WHITE);
        c.drawBitmap(wallpaper, null, new Rect(0, 0, 720, 1600), paint);
        if (home.recents()) drawCard(c);
        else home.draw(c, icons, light, track == DESK ? startX : -1, track == DESK ? startY : -1);
        overlay(c, 0xff111b3a);
    }

    private void drawCard(Canvas c) {
        c.drawColor(0x45060d30);
        home.status(c);
        text(c, language.text("Recents", "最近使用", "履歴", "최근 앱"), 358, 169, 46, Color.WHITE, true);
        paint.setTextSize(31);
        paint.setTypeface(Typeface.DEFAULT_BOLD);
        String label = TextUtils.ellipsize(title, new android.text.TextPaint(paint), 620,
                TextUtils.TruncateAt.END).toString();
        text(c, label, 360, 258, 31, Color.WHITE, true);
        c.save();
        if (track == CARD && card.contains(startX, startY)) c.translate(0, Math.min(0, y - startY));
        box(c, 121, 304, 599, 1354, 49, 0x44101839);
        box(c, 123, 298, 597, 1344, 48, 0x88ffffff);
        Path mask = new Path();
        mask.addRoundRect(card, 45, 45, Path.Direction.CW);
        c.clipPath(mask);
        paint.setColor(Color.WHITE);
        if (secure || thumbnail == null) {
            c.drawColor(0xff172447);
            text(c, language.text("Content hidden", "内容已隐藏", "内容を非表示", "내용 숨김"), 360, 810, 36, Color.WHITE, true);
        } else c.drawBitmap(thumbnail, null, card, paint);
        c.restore();
        text(c, language.text("Tap to resume  ·  Swipe up to close", "轻点返回应用  ·  上滑卡片关闭", "タップで再開  ·  上にスワイプで閉じる", "탭하여 복귀  ·  위로 밀어 닫기"), 360, 1457, 28, 0xe6ffffff, false);
    }

    void overlay(Canvas c, int bottomColor) {
        if (track == EDGE && (startX < 30 ? x - startX : startX - x) > 16) {
            int cx = startX < 30 ? 36 : 684;
            int cy = Math.max(124, Math.min(1476, y));
            box(c, cx-33, cy-54, cx+33, cy+54, 33, 0xdd142044);
            text(c, startX < 30 ? "‹" : "›", cx, cy+21, 70, Color.WHITE, true);
        }
        int pull = track == TOP ? Math.max(0, y - startY) : 0;
        if (shade || pull > 24) {
            ensureArt();
            c.drawColor(0x65111a33);
            c.save();
            if (!shade) c.translate(0, Math.min(0, pull * 3 - 726));
            int ink = light ? 0xff192345 : 0xfff7f9ff;
            int tile = light ? 0xfaffffff : 0xdf354666;
            Path panel = new Path();
            panel.addRoundRect(new RectF(12, -60, 708, 730), 68, 68, Path.Direction.CW);
            c.clipPath(panel);
            paint.setColor(Color.WHITE);
            c.drawBitmap(wallpaper, null, new Rect(0, -152, 720, 1448), paint);
            c.drawColor(light ? 0xd0e6edff : 0x68091635);
            Date now = new Date();
            home.clockShown();
            text(c, time.format(now), 187, 161, 87, ink, true);
            text(c, date.format(now), 184, 222, 32, ink, false);
            text(c, language.text("Controls", "控制中心", "コントロール", "제어 센터"), 546, 156, 37, ink, true);
            box(c, 48, 291, 346, 470, 44, tile);
            box(c, 374, 291, 672, 470, 44, tile);
            paint.setColor(Color.WHITE);
            c.drawBitmap(icons, new Rect(768, 0, 896, 128), new Rect(77, 343, 153, 419), paint);
            c.drawBitmap(icons, new Rect(512, 0, 640, 128), new Rect(398, 343, 474, 419), paint);
            text(c, light ? language.text("Dark", "深色", "ダーク", "다크") : language.text("Light", "浅色", "ライト", "라이트"), 241, 409, 38, ink, true);
            text(c, language.text("Theme", "外观", "外観", "화면 모드"), 241, 358, 27, ink, false);
            text(c, language.text("Recents", "最近使用", "履歴", "최근 앱"), 568, 407, 32, ink, true);
            text(c, language.text("Tasks", "多任务", "タスク", "작업"), 568, 356, 27, ink, false);
            box(c, 48, 508, 672, 650, 48, tile);
            paint.setColor(ink);
            c.drawCircle(112, 579, 15, paint);
            paint.setStrokeWidth(5);
            paint.setStrokeCap(Paint.Cap.ROUND);
            for (int n = 0; n < 8; ++n) {
                double angle = n * Math.PI / 4;
                float dx = (float)Math.cos(angle), dy = (float)Math.sin(angle);
                c.drawLine(112 + dx*23, 579 + dy*23, 112 + dx*30, 579 + dy*30, paint);
            }
            box(c, 173, 562, 616, 596, 17, 0x44668899);
            int thumb = 616 - dim * 443 / 156;
            box(c, 173, 562, thumb, 596, 17, 0xff639bff);
            paint.setColor(Color.WHITE);
            c.drawCircle(thumb, 579, 27, paint);
            box(c, 305, 688, 415, 695, 4, ink);
            c.restore();
        }
        int luma = Color.red(bottomColor) * 3 + Color.green(bottomColor) * 6 + Color.blue(bottomColor);
        handle(c, luma < 1300 ? 0xeaffffff : 0xcf101628);
        if (dim > 0) c.drawColor(dim << 24);
    }
}
