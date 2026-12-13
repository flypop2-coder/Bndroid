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
import java.nio.ByteBuffer;
import java.text.SimpleDateFormat;
import java.util.Date;
import java.util.zip.ZipFile;

/** System gestures, task cards and controls for the 720 by 1600 software display. */
final class PhoneShell {
    static final int PASS = 0, CONSUME = 1, BACK = 2, PARK = 3, RESUME = 4, CLOSE = 5, REPLAY = 6,
            HOME = 7, SHADE = 8, SWITCH = 9, WALL = 10, LANGUAGE = 11, QUICK_SWITCH = 12;
    private static final int EDGE = 1, TOP = 2, BOTTOM = 3, PANEL = 4, CARD = 5, DESK = 6;
    private static final String TAG = "bndroid-preview";
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private int track, startX, startY, x, y, dim;
    private boolean shade, light, resting, coast;
    private int panelMode;
    private final DeskIcons glyphs = new DeskIcons();
    private NotificationShade notices;

    void notifications(NotificationShade value) { notices = value; }

    private void openShade() {
        shade = true;
        if (notices != null && panelMode == 0) notices.refresh(true);
        Log.i(TAG, "PREVIEW_SHADE opened");
    }
    private Bitmap wallpaper, alpine, beach, icons, thumbnail;
    private boolean secure;
    private final RectF card = new RectF(126, 301, 594, 1341);
    private final PreviewLanguage language;
    private final TaskHome home;
    static final int PARK_TASK = 4, RESTORE_TASK = 5, STOPPED = 6, ATTACH_HOME = 7, APP_PARKING = 8;
    private SimpleDateFormat time, date;

    private static final int STRIDE = 502;
    private boolean peerPage;
    private long appMinute = -1;

    void peerAvailable(boolean available) {
        home.peerAvailable = available;
        if (!available) peerPage = false;
    }

    boolean hasPeer() { return home.peerAvailable; }

    int publishCard(ByteBuffer buffer) {
        buffer.clear();
        home.writeIcon(buffer);
        if (secure || thumbnail == null) return 9;
        thumbnail.copyPixelsToBuffer(buffer);
        return 8;
    }

    void peerIcon(ByteBuffer buffer) {
        buffer.rewind();
        home.readIcon(buffer);
    }

    private int slide() {
        int delta = track == CARD && Math.abs(x - startX) > Math.abs(y - startY) ? startX - x : 0;
        return Math.min(STRIDE, Math.max(0, (peerPage ? STRIDE : 0) + delta));
    }

    // Tell the broker where to compose the other task, never request its pixels.
    int peerPlacement() {
        return hasPeer() && home.recents() && !shade && !resting && !(track == TOP && y - startY > 24)
                ? (dim << 10) | (slide() + 1) : 0;
    }

    PhoneShell(PreviewLanguage language, String peer, String peerTitle) {
        this.language = language;
        home = new TaskHome(language, peer, peerTitle);
        localize();
    }

    private void localize() {
        home.localize();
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
                alpine = BitmapFactory.decodeStream(wall);
                wallpaper = alpine;
                icons = BitmapFactory.decodeStream(atlas);
                if (wallpaper == null || icons == null) throw new IllegalStateException("Missing shell art");
            } catch (java.io.IOException e) {
                throw new IllegalStateException("Reading shell assets", e);
            }
        }
    }

    private void ensureBeach() {
        ensureArt();
        if (beach != null) return;
        try (ZipFile apk = new ZipFile("/system/preview.apk");
             InputStream art = apk.getInputStream(apk.getEntry("assets/coast.webp"))) {
            beach = BitmapFactory.decodeStream(art);
            if (beach == null) throw new IllegalStateException("Missing wallpaper");
        } catch (java.io.IOException e) {
            throw new IllegalStateException("Reading wallpaper", e);
        }
    }

    void bind(Activity activity) {
        String title = activity.getPackageName();
        try {
            CharSequence name = activity.getApplicationInfo().loadLabel(activity.getPackageManager());
            if (!TextUtils.isEmpty(name)) title = name.toString();
        } catch (RuntimeException ignored) { /* use the installed package name */ }
        home.bind(activity, title);
    }

    void snapshot(Activity activity, Bitmap frame, boolean securePanel, boolean goHome) {
        ensureArt();
        peerPage = false;
        bind(activity);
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

    boolean shadeOpen() { return shade || resting; }
    boolean clockChanged(boolean parked) {
        return (!parked && appMinute >= 0 && appMinute != System.currentTimeMillis() / 60000)
                || (parked || shade || resting) && home.stale(shade || resting)
                || (notices != null && shade && panelMode == 0 && track == 0 && notices.refresh(false));
    }
    String frameName() {
        return resting ? "REST" : !shade ? home.frameName() :
                panelMode == WALL ? "WALLPAPER" : panelMode == LANGUAGE ? "LANGUAGE" : "CONTROL";
    }
    void parkedKey(int scan, int meta, boolean repeat) {
        if (!shade && !resting && track == 0) home.key(scan, meta, repeat);
    }

    boolean parkedBack() {
        if (back()) return true;
        if (home.recents()) return false;
        return home.back();
    }

    boolean back() {
        if (resting) return true;
        if (!shade) return false;
        panelMode = 0;
        shade = false;
        track = 0;
        Log.i(TAG, "PREVIEW_SHADE closed");
        return true;
    }

    // This small packed value is shared by display owners within one boot.
    // Locale changes apply to system labels, never to the APK's resource configuration.
    int preferences() {
        return dim | (language.index() << 8) | (light ? 1024 : 0) | (coast ? 2048 : 0);
    }

    void preferences(int value) {
        if (value < 0 || value > 4095 || (value & 255) > 156) return;
        dim = value & 255;
        light = (value & 1024) != 0;
        if (coast != ((value & 2048) != 0)) wallpaper((value & 2048) != 0);
        if (((value >> 8) & 3) != language.index()) {
            language.select((value >> 8) & 3);
            localize();
        }
    }

    private void wallpaper(boolean shore) {
        ensureArt();
        if (shore) ensureBeach();
        coast = shore;
        wallpaper = shore ? beach : alpine;
    }

    private int control(boolean parked, int dy, boolean tap) {
        if (panelMode == 0 && notices != null && startY >= 917 && startY <= 1440) {
            if (notices.tap(startX, startY, x - startX, dy)) {
                back();
                if (parked) return RESUME;
            }
            return CONSUME;
        }
        if (dy < -95 && (panelMode != 0 || startY < 508 || startY > 650)) {
            back();
            return CONSUME;
        }
        if (!tap) return CONSUME;
        if (startY >= 925 || (panelMode != 0 && startY < 260)) {
            back();
        } else if (panelMode == WALL) {
            if (startY >= 274 && startY < 883 && startX >= 48 && startX < 672) {
                wallpaper(startX >= 360);
                back();
            }
        } else if (panelMode == LANGUAGE) {
            if (startY >= 266 && startY < 882 && startX >= 48 && startX < 672) {
                language.select((startY - 266) / 154);
                localize();
                back();
            }
        } else if (startY >= 291 && startY < 470) {
            if (startX >= 48 && startX <= 346) light = !light;
            else if (startX >= 374 && startX <= 672) {
                shade = false;
                if (!parked) return PARK;
                peerPage = false;
                home.show(TaskHome.RECENTS);
            }
        } else if (startY >= 686 && startY <= 887 && startX >= 48 && startX < 672) {
            if (startX < 256) panelMode = WALL;
            else if (startX < 464) panelMode = LANGUAGE;
            else {
                back();
                resting = true;
            }
        }
        return CONSUME;
    }

    int downX() { return startX; }
    int downY() { return startY; }

    int touch(boolean parked, int action, int px, int py) {
        x = px;
        y = py;
        if (action == MotionEvent.ACTION_DOWN) {
            startX = x;
            startY = y;
            track = resting ? PANEL : y < 46 && !shade ? TOP : y >= 1552 && !shade ? BOTTOM
                    : (x < 30 || x >= 690) ? EDGE : shade ? PANEL
                    : parked ? (home.recents() ? CARD : DESK) : 0;
        }
        if (track == 0) return PASS;
        int dx = x - startX, dy = y - startY;
        if (resting) {
            if (action == MotionEvent.ACTION_UP) {
                track = 0;
                if (dy < -160 && -dy > Math.abs(dx)) resting = false;
            }
            return CONSUME;
        }
        if (track == PANEL && panelMode == 0 && startY >= 508 && startY <= 650 && startX >= 48 && startX < 672)
            dim = Math.max(0, Math.min(156, (616 - x) * 156 / 443));
        if (action != MotionEvent.ACTION_UP) return CONSUME;
        int gesture = track;
        track = 0;
        boolean tap = Math.abs(dx) < 20 && Math.abs(dy) < 20;
        if (gesture == CARD) {
            boolean onCard = card.contains(startX, startY);
            boolean onSide = startY >= 301 && startY < 1341 &&
                    (peerPage ? startX <= 92 : startX >= 628);
            if (hasPeer() && ((Math.abs(dx) > 98 && Math.abs(dx) > Math.abs(dy)) || (tap && onSide))) {
                peerPage = tap ? !peerPage : dx < 0;
                Log.i(TAG, "PREVIEW_RECENT_PAGE peer=" + (peerPage ? 1 : 0));
            } else if (!peerPage && onCard && dy < -280 && -dy > Math.abs(dx)) return CLOSE;
            else if (tap && !onCard) {
                peerPage = false;
                home.show(TaskHome.HOME);
            } else if (onCard && (tap || (dy > 150 && dy > Math.abs(dx)))) {
                return peerPage ? SWITCH : RESUME;
            }
            return CONSUME;
        }
        if (gesture == DESK) {
            if (!tap) {
                home.shiftMonth(dx, dy);
                return CONSUME;
            }
            peerPage = false;
            int decision = home.tap(startX, startY);
            if (decision == SHADE || decision == WALL || decision == LANGUAGE) {
                panelMode = decision == SHADE ? 0 : decision;
                openShade();
                return CONSUME;
            }
            return decision;
        }
        if (gesture == PANEL) return control(parked, dy, tap);
        if (gesture == TOP && dy > 144 && dy > Math.abs(dx)) {
            panelMode = 0;
            openShade();
        } else if (gesture == BOTTOM && hasPeer() && Math.abs(dx) >= 176 && Math.abs(dx) > Math.abs(dy)) {
            return parked ? SWITCH : QUICK_SWITCH;
        } else if (gesture == BOTTOM && dy < -165 && -dy > Math.abs(dx)) {
            boolean goHome = dy <= -480;
            if (!parked) return goHome ? HOME : PARK;
            peerPage = false;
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
        if (coast) c.drawColor(0x21062941);
        if (home.recents()) drawCard(c);
        else home.draw(c, icons, light, track == DESK ? startX : -1, track == DESK ? startY : -1);
        overlay(c, 0xff111b3a);
    }

    private void drawCard(Canvas c) {
        c.drawColor(0x45060d30);
        home.status(c);
        text(c, language.text("Recents", "最近使用", "履歴", "최근 앱"), 358, 169, 46, Color.WHITE, true);
        int slide = slide();
        taskCard(c, false, -slide);
        if (hasPeer()) {
            taskCard(c, true, STRIDE - slide);
            box(c, peerPage ? 353 : 334, 1379, peerPage ? 386 : 367, 1389, 5, Color.WHITE);
            box(c, peerPage ? 334 : 376, 1379, peerPage ? 344 : 386, 1389, 5, 0x80ffffff);
        }
        String hint = peerPage ? language.text("Tap to switch  ·  Swipe right to return",
                "轻点切换应用  ·  右滑返回", "タップで切り替え  ·  右スワイプで戻る", "탭하여 전환  ·  오른쪽으로 밀어 복귀")
                : language.text("Tap to resume  ·  Swipe up to close", "轻点返回应用  ·  上滑卡片关闭",
                "タップで再開  ·  上にスワイプで閉じる", "탭하여 복귀  ·  위로 밀어 닫기");
        text(c, hint, 360, 1457, 28, 0xe6ffffff, false);
    }

    private void taskCard(Canvas c, boolean other, int offset) {
        c.save();
        c.translate(offset, 0);
        if (!other && !peerPage && track == CARD && card.contains(startX, startY)
                && startY-y > Math.abs(x-startX)) c.translate(0, y - startY);
        home.appIcon(c, other, 138, 217, 62);
        paint.setTextSize(32);
        paint.setTypeface(Typeface.DEFAULT_BOLD);
        String label = TextUtils.ellipsize(home.taskLabel(other), new android.text.TextPaint(paint), 364,
                TextUtils.TruncateAt.END).toString();
        text(c, label, 220 + (int)(paint.measureText(label) / 2), 259, 32, Color.WHITE, true);
        box(c, 121, 304, 599, 1354, 49, 0x44101839);
        box(c, 123, 298, 597, 1344, 48, 0x88ffffff);
        Path mask = new Path();
        mask.addRoundRect(card, 45, 45, Path.Direction.CW);
        c.clipPath(mask);
        paint.setColor(Color.WHITE);
        if (other || secure || thumbnail == null) {
            c.drawColor(0xff172447);
            home.appIcon(c, other, 300, 696, 120);
            text(c, language.text("Content hidden", "内容已隐藏", "内容を非表示", "내용 숨김"), 360, 884, 34, Color.WHITE, true);
        } else c.drawBitmap(thumbnail, null, card, paint);
        c.restore();
    }

    private static int inkFor(int color) {
        return Color.red(color) * 3 + Color.green(color) * 6 + Color.blue(color) < 1400
                ? 0xfff8faff : 0xff121a2c;
    }

    void appStatus(Canvas c, Bitmap frame, boolean visible) {
        appMinute = visible ? System.currentTimeMillis() / 60000 : -1;
        if (!visible) return;
        // Some edge-to-edge toolbars still place their navigation or
        // overflow glyphs at the top corners. Leave those touch targets clear.
        int clockX = busyCorner(frame, 18, 135) ? 153 : 85;
        int offset = busyCorner(frame, 600, 703) ? -64 : 0;
        int left = inkFor(frame.getPixel(clockX, 23));
        int right = inkFor(frame.getPixel(634 + offset, 23));
        text(c, time.format(new Date()), clockX, 40, 30, left, true);
        c.save();
        c.translate(offset, -14);
        home.power(c, right);
        c.restore();
    }

    private final int[] corner = new int[128 * 37];
    private boolean busyCorner(Bitmap frame, int left, int right) {
        frame.getPixels(corner, 0, 128, left, 10, right - left + 1, 37);
        int base = inkFor(corner[128 * 14]);
        for (int y = 0; y < 37; y += 3)
            for (int x = 0; x <= right - left; x += 3)
                if (inkFor(corner[128 * y + x]) != base) return true;
        return false;
    }

    void overlay(Canvas c, int bottomColor) {
        if (resting) {
            rest(c);
            return;
        }
        if (track == EDGE && (startX < 30 ? x - startX : startX - x) > 16) {
            int cx = startX < 30 ? 36 : 684;
            int cy = Math.max(124, Math.min(1476, y));
            box(c, cx-33, cy-54, cx+33, cy+54, 33, 0xdd142044);
            glyphs.chevron(c, cx, cy, startX < 30 ? 15 : -15, Color.WHITE);
        }
        if (track == BOTTOM && hasPeer() && Math.abs(x - startX) > Math.max(30, Math.abs(y - startY))) {
            int delta = Math.min(176, Math.abs(x - startX));
            int cx = 360 + (x < startX ? -1 : 1) * (delta / 3);
            int top = 1452 - delta / 3;
            box(c, cx-89, top-6, cx+89, top+113, 56, delta >= 176 ? 0xfa377aff : 0xda182549);
            home.appIcon(c, true, cx-44, top+8, 88);
            glyphs.chevron(c, cx + (x < startX ? -65 : 65), top+52, x < startX ? 9 : -9, Color.WHITE);
        } else if (track == BOTTOM && startY - y > 24) {
            int distance = startY - y;
            int width = Math.min(310, 124 + distance/3);
            int top = 1506 - Math.min(400, distance/2);
            box(c, 360-width, top, 360+width, top+88, 44, 0xd915203b);
            text(c, distance >= 480 ? language.text("Home", "主屏幕", "ホーム", "홈 화면") :
                    language.text("Recents", "最近使用", "履歴", "최근 앱"), 360, top+57, 32, Color.WHITE, true);
        }
        int pull = track == TOP ? Math.max(0, y - startY) : 0;
        if (shade || pull > 24) {
            ensureArt();
            c.drawColor(0x65111a33);
            c.save();
            boolean extended = notices != null && panelMode == 0;
            int height = extended ? 1514 : 986;
            if (!shade) c.translate(0, Math.min(0, pull * (extended ? 6 : 4) - height));
            int ink = light ? 0xff192345 : 0xfff7f9ff;
            int tile = light ? 0xfaffffff : 0xdf354666;
            Path panel = new Path();
            panel.addRoundRect(new RectF(12, -60, 708, height), 68, 68, Path.Direction.CW);
            c.clipPath(panel);
            paint.setColor(Color.WHITE);
            c.drawBitmap(wallpaper, null, new Rect(0, -80, 720, 1520), paint);
            c.drawColor(light ? 0xdce6edff : 0xa3091635);
            home.clockShown();
            if (panelMode == WALL || panelMode == LANGUAGE) chooser(c, ink, tile);
            else controls(c, ink, tile);
            if (extended) notices.draw(c, ink, tile, light, home, track == PANEL ? startY : -1,
                    Math.abs(x - startX) > Math.abs(y - startY) ? x - startX : 0);
            box(c, 305, height - 48, 415, height - 40, 4, ink);
            c.restore();
        }
        int luma = Color.red(bottomColor) * 3 + Color.green(bottomColor) * 6 + Color.blue(bottomColor);
        handle(c, luma < 1300 ? 0xeaffffff : 0xcf101628);
        if (dim > 0) c.drawColor(dim << 24);
    }

    private void controls(Canvas c, int ink, int tile) {
        Date now = new Date();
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
        paint.setColor(light ? 0x4033476d : 0x56203046);
        c.drawCircle(thumb, 583, 31, paint);
        paint.setColor(light ? 0xffb2c8ea : 0xffe1ebff);
        c.drawCircle(thumb, 579, 28, paint);
        paint.setColor(Color.WHITE);
        c.drawCircle(thumb, 579, 26, paint);
        String[] names = {language.text("Wallpaper","壁纸","壁紙","배경화면"),
                language.text("Language","语言","言語","언어"),
                language.text("Rest","息屏","休止","휴식")};
        for (int i = 0; i < 3; i++) {
            int x = 144 + i * 216;
            box(c, x-96, 688, x+96, 884, 48, tile);
            glyphs.glyph(c, i+2, x, 758, 86, now, language, icons);
            text(c, names[i], x, 851, 26, ink, true);
        }
    }

    private void chooser(Canvas c, int ink, int tile) {
        boolean art = panelMode == WALL;
        glyphs.chevron(c, 82, 124, 17, ink);
        text(c, art ? language.text("Wallpaper","壁纸","壁紙","배경화면") :
                language.text("System UI language","系统界面语言","システム画面の言語","시스템 화면 언어"),
                360, 139, 41, ink, true);
        if (art) {
            ensureBeach();
            for (int i = 0; i < 2; i++) {
                int x = 202 + 316 * i;
                boolean selected = coast == (i == 1);
                box(c, x-148, 274, x+148, 874, 50, selected ? 0xff408fff : tile);
                c.save();
                RectF preview = new RectF(x-135, 287, x+135, 788);
                Path corner = new Path();
                corner.addRoundRect(preview, 38, 38, Path.Direction.CW);
                c.clipPath(corner);
                paint.setColor(Color.WHITE);
                c.drawBitmap(i == 0 ? alpine : beach, null, preview, paint);
                text(c, time.format(new Date()), x, 386, 47, Color.WHITE, true);
                c.restore();
                text(c, i == 0 ? language.text("Alpine","雪山","雪山","설산") :
                        language.text("Cove","海湾","入江","해변"), x, 841, 32, selected ? Color.WHITE : ink, true);
            }
        } else {
            for (int i = 0; i < PreviewLanguage.NAMES.length; i++) {
                int top = 273 + i * 154;
                boolean selected = i == language.index();
                box(c, 48, top, 672, top+134, 44, selected ? 0xff266ee7 : tile);
                text(c, PreviewLanguage.NAMES[i], 360, top+82, 39, selected ? Color.WHITE : ink, true);
                if (selected) {
                    paint.setColor(Color.WHITE);
                    paint.setStrokeWidth(7);
                    paint.setStrokeCap(Paint.Cap.ROUND);
                    c.drawLine(575, top+67, 588, top+80, paint);
                    c.drawLine(588, top+80, 615, top+52, paint);
                }
            }
        }
    }

    private void rest(Canvas c) {
        home.clockShown();
        paint.setColor(Color.WHITE);
        c.drawBitmap(wallpaper, null, new Rect(0, 0, 720, 1600), paint);
        c.drawColor(0x2e060f32);
        Date now = new Date();
        int drag = track == PANEL ? Math.min(0, y-startY) : 0;
        c.save();
        c.translate(0, drag * .32f);
        text(c, date.format(now), 360, 214, 40, Color.WHITE, true);
        text(c, time.format(now), 360, 384, 153, Color.WHITE, false);
        box(c, 127, 1399, 593, 1504, 53, 0x9c101933);
        c.save();
        c.rotate(90, 177, 1450);
        glyphs.chevron(c, 177, 1450, 13, Color.WHITE);
        c.restore();
        text(c, language.text("Swipe up to return","上滑返回","上にスワイプで戻る","위로 밀어 돌아가기"),
                388, 1463, 30, Color.WHITE, false);
        c.restore();
        handle(c, Color.WHITE);
        if (dim > 0) c.drawColor(dim << 24);
    }
}
