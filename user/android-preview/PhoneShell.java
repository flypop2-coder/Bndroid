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
    private static final int EDGE = 1, TOP = 2, BOTTOM = 3, PANEL = 4, CARD = 5, DESK = 6, TYPING = 7;
    private static final String TAG = "bndroid-preview";
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private int track, startX, startY, x, y, dim;
    private boolean shade, light, resting;
    private int scene = 2;
    private final Glass lens = new Glass();
    private final ControlGlyphs symbols = new ControlGlyphs();
    private final RectF glassBox = new RectF();
    private final Path gestureClip = new Path();
    private final Rect source = new Rect(), screen = new Rect(0,0,720,1600);
    private int anchorX, anchorY;
    private long idleAt = -1, lastPoll = -1;
    private static final int ALPINE = 0, COAST = 1, PRISM = 2;
    private int panelMode;
    private final DeskIcons glyphs = new DeskIcons();
    private NotificationShade notices;
    private static final int QUICK = 13, NOTICES = 14;
    private final CoverClock cover;
    private long touchStart, revealStart;
    private float revealFrom;
    private boolean settling;
    private final QuickCenter quick;
    private int pendingPage = -1;
    private long transitionStart, deskStart;
    private int axis;
    private float fromScale, originX, originY;
    private boolean animating;
    private final AppMotion motion = new AppMotion();
    private int openingSource;

    void notifications(NotificationShade value) { notices = value; }

    private boolean includesNotices() { return panelMode == 0 || panelMode == NOTICES; }
    private int sheetHeight() {
        if (panelMode == NOTICES || panelMode == QUICK) return 1600;
        return notices != null && panelMode == 0 ? 1514 : 986;
    }

    private void openShade() {
        shade = true;
        if (notices != null && includesNotices()) notices.refresh(true);
        revealFrom = Handset.guestReveal(Math.max(0,y-startY),0,sheetHeight());
        revealStart = android.os.SystemClock.uptimeMillis();
        settling = !home.reduced() && startY < 78 && revealFrom < .999f;
        Log.i(TAG, "PREVIEW_SHADE opened");
    }
    private Bitmap wallpaper, frosted, icons, thumbnail;
    private final Bitmap[] scenes = new Bitmap[3];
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
        if (home.peerAvailable == available) return;
        home.peerAvailable = available;
        if (home.finding()) home.finder.refresh();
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
        cover = new CoverClock(language);
        quick = new QuickCenter(language);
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

    private Bitmap art(String name) {
        try (ZipFile apk = new ZipFile("/system/preview.apk");
             InputStream stream = apk.getInputStream(apk.getEntry("assets/" + name))) {
            Bitmap loaded = BitmapFactory.decodeStream(stream);
            if (loaded == null) throw new IllegalStateException("Missing shell art");
            return loaded;
        } catch (java.io.IOException e) {
            throw new IllegalStateException("Reading artwork", e);
        }
    }

    private Bitmap scene(int index) {
        if (scenes[index] == null) {
            String[] files = {"alpine.webp", "coast.webp", "prism.webp"};
            scenes[index] = art(files[index]);
        }
        return scenes[index];
    }

    private void ensureArt() {
        if (icons == null) icons = art("launcher_icons.png");
        if (wallpaper == null) wallpaper(scene);
    }

    private void wallpaper(int index) {
        scene = index;
        wallpaper = scene(index);
        frosted = Glass.diffuse(wallpaper);
        home.wallpaper(frosted);
    }

    private void backdrop(Canvas c, boolean diffuse) {
        ensureArt();
        Bitmap frame = diffuse ? frosted : wallpaper;
        Glass.cover(source, frame, 720,1600);
        paint.setColor(Color.WHITE);
        c.drawBitmap(frame, source, screen, paint);
        if (scene == COAST) c.drawColor(0x20062941);
    }

    private void glass(Canvas c, int l, int t, int r, int b, float radius, int ink, int alpha) {
        glassBox.set(l,t,r,b);
        lens.panel(c,glassBox,radius,2,frosted,720,1600,0,0,ink,alpha);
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
        if (pendingPage>=0) {
            openDestination(pendingPage);
            pendingPage=-1;
        } else home.show(goHome ? TaskHome.HOME : TaskHome.RECENTS);
        secure = securePanel || (activity.getWindow().getAttributes().flags
                & android.view.WindowManager.LayoutParams.FLAG_SECURE) != 0;
        if (thumbnail != null) thumbnail.recycle();
        thumbnail = secure ? null : previewImage(frame, 468, 1040);
        secure |= thumbnail == null;
        motion.stopped(goHome, thumbnail!=null && !home.reduced() && !home.content());
        track = 0;
        shade = false;
    }

    int openingCommand() {
        if (secure || thumbnail==null || home.reduced()) return 0;
        return openingSource==DESK?12:openingSource==CARD?13:0;
    }

    void openingPublished() { openingSource=0; }

    void resumed() {
        int source=openingSource;
        reset();
        if (source!=0 && !home.reduced() && !secure) motion.resume(source==DESK);
    }

    void reset() {
        openingSource=0;
        if (home.finding()) home.show(TaskHome.HOME);
        track = 0;
        pendingPage = -1;
        animating = false;
        motion.reset();
        panelMode = 0;
        shade = false;
        if (thumbnail != null) thumbnail.recycle();
        thumbnail = null;
    }

    static Bitmap previewImage(Bitmap frame, int width, int height) {
        // Never retain the mutable scanout itself, even on a small display.
        if (frame == null || (frame.getWidth() == width && frame.getHeight() == height)) return null;
        try {
            return Bitmap.createScaledBitmap(frame, width, height, true);
        } catch (OutOfMemoryError unavailable) {
            return null;
        }
    }

    boolean shadeOpen() { return shade || resting; }
    boolean previewObscured() { return shadeOpen() || inMotion() || track != 0; }
    boolean edgeMoving() {
        return !shadeOpen() && !home.reduced() &&
                (track == EDGE && Math.abs(x-startX)>16 && Math.abs(x-startX)>Math.abs(y-startY)
                    || motion.returning(EDGE));
    }
    boolean clockChanged(boolean parked) {
        return motion.active() || parked && animating || shade && settling
                || shade && panelMode==NOTICES && cover.stale(home)
                || shade && panelMode==QUICK && quick.stale(home)
                || (!parked && appMinute >= 0 && appMinute != System.currentTimeMillis() / 60000)
                || (parked || shade || resting) && home.stale(shade || resting)
                || (notices != null && shade && includesNotices() && track == 0 && notices.refresh(false));
    }
    String frameName() {
        if (!shade && (animating || motion.active())) return "TRANSITION";
        return resting ? "REST" : !shade ? home.frameName() : panelMode==NOTICES ? "NOTIFICATIONS" :
                panelMode==QUICK ? "QUICK" :
                panelMode == WALL ? "WALLPAPER" : panelMode == LANGUAGE ? "LANGUAGE" : "CONTROL";
    }
    int parkedKey(int scan, int meta, boolean repeat) {
        motion.reset();
        if (shade || resting || track != 0) return CONSUME;
        if (home.onHome() && (meta & 2) != 0 && scan == 33) {
            home.openFinder(true);
            arrive(.90f);
        } else if (home.finding()) return deskAction(home.finder.key(scan, meta, repeat),true);
        else home.key(scan, meta, repeat);
        return CONSUME;
    }

    boolean parkedBack() {
        motion.reset();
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
    int preferences() { return Handset.pack(dim, language.index(), scene, light); }

    void preferences(int value) {
        int fields = Handset.decode(value);
        if (fields < 0) return;
        dim = fields & 255;
        light = (fields & 1024) != 0;
        int wall = fields >> 11, locale = (fields >> 8) & 3;
        if (scene != wall) wallpaper(wall);
        if (language.index() != locale) {
            language.select(locale);
            localize();
        }
    }

    private void anchor() {
        anchorX = x;
        anchorY = y;
        idleAt = lastPoll = -1;
    }

    private void arrive(float scale) {
        if (home.reduced() || !home.content()) return;
        animating=true;
        transitionStart=android.os.SystemClock.uptimeMillis();
        originX=Math.max(48,Math.min(672,startX));
        originY=Math.max(80,Math.min(1510,startY));
        fromScale=scale;
    }

    private void openDestination(int page) {
        peerPage=false;
        home.destination(page);
        arrive(.63f);
    }

    private int quickAction(boolean parked,int dy,boolean tap) {
        if(quick.slider(startX,startY)) return CONSUME;
        if (!tap) {
            if (dy < -95 && -dy>Math.abs(x-startX)) back();
            return CONSUME;
        }
        int action=quick.hit(startX,startY);
        switch(action) {
            case QuickCenter.NONE: break;
            case QuickCenter.CLOSE: back(); break;
            case QuickCenter.PAUSE: home.tools.toggle(); break;
            case QuickCenter.THEME: light=!light; break;
            case QuickCenter.REST: back(); resting=true; break;
            case QuickCenter.REDUCE: home.style.appearance.reduced=!home.reduced(); break;
            case QuickCenter.WALL: panelMode=WALL; break;
            case QuickCenter.LANGUAGE: panelMode=LANGUAGE; break;
            case QuickCenter.APP: back(); return parked?RESUME:CONSUME;
            default:
                back();
                if (!parked) {
                    pendingPage=action;
                    return PARK;
                }
                openDestination(action);
        }
        return CONSUME;
    }

    private boolean notificationRow() {
        return includesNotices() && notices != null && notices.contains(panelMode==NOTICES,startX,startY);
    }

    private int control(boolean parked, int dy, boolean tap) {
        if (panelMode==QUICK) return quickAction(parked,dy,tap);
        long elapsed = android.os.SystemClock.uptimeMillis()-touchStart;
        if (notificationRow()) {
            if (notices.tap(panelMode==NOTICES,startX,startY,x-startX,dy,elapsed)) {
                back();
                if (parked) return RESUME;
            }
            return CONSUME;
        }
        if (panelMode == NOTICES) {
            if (tap && startY>=1370 && startY<1536 &&
                    (Math.abs(startX-595)<86 || home.tools.active() && Math.abs(startX-360)<135)) {
                back();
                if (parked) openDestination(QuickCenter.TOOL+DeskTools.TIMER);
                else {
                    pendingPage=QuickCenter.TOOL+DeskTools.TIMER;
                    return PARK;
                }
            } else if (tap && startY>=1370 && startY<1536 && Math.abs(startX-125)<86) {
                back();
                return parked ? RESUME : CONSUME;
            } else if (tap || -dy>Math.abs(x-startX) && Handset.closes(-dy/2,elapsed,false)) {
                back();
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
                wallpaper(startX < 256 ? ALPINE :
                        startX < 464 ? PRISM : COAST);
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

    private int deskAction(int decision, boolean wasFinding) {
        if (decision == SHADE || decision == WALL || decision == LANGUAGE) {
            panelMode = decision == SHADE ? 0 : decision;
            openShade();
            return CONSUME;
        }
        if (wasFinding && !home.finding()) arrive(.86f);
        return decision;
    }

    int downX() { return startX; }
    int downY() { return startY; }

    int touch(boolean parked, int action, int px, int py) {
        x = px;
        y = py;
        if (action == MotionEvent.ACTION_DOWN) {
            animating=settling=false;
            openingSource=0;
            motion.reset();
            touchStart=android.os.SystemClock.uptimeMillis();
            startX = x;
            startY = y;
            anchor();
            track = resting ? PANEL : (y < 46 || (parked && y < 78 && x > 545)) && !shade ? TOP
                    : y >= 1552 && !shade ? BOTTOM
                    : parked && home.finding() && !shade && home.finder.handles(y) ? TYPING
                    : (x < 30 || x >= 690) ? EDGE : shade ? PANEL
                    : parked ? (home.recents() ? CARD : DESK) : 0;
            if (track==TOP) {
                panelMode=Handset.guestPanel(startX);
                if (notices!=null && includesNotices()) notices.refresh(false);
            }
            if (track==DESK) {
                axis = 0;
                deskStart = android.os.SystemClock.uptimeMillis();
            }
        }
        if (track == 0) return PASS;
        if (action == MotionEvent.ACTION_CANCEL) {
            track = 0;
            return CONSUME;
        }
        if (track == BOTTOM && Handset.moved(x,y,anchorX,anchorY)) anchor();
        int dx = x - startX, dy = y - startY;
        if (track == TYPING) {
            if (action == MotionEvent.ACTION_UP) track = 0;
            if (!home.finding()) return CONSUME;
            return deskAction(home.finder.touch(action, x, y), true);
        }
        if (track == DESK && axis == 0) axis = Handset.axis(dx/2, dy/2, false);
        if (resting) {
            if (action == MotionEvent.ACTION_UP) {
                track = 0;
                if (dy < -160 && -dy > Math.abs(dx)) resting = false;
            }
            return CONSUME;
        }
        if (track==PANEL && panelMode==QUICK && quick.slider(startX,startY))
            dim=quick.brightness(y);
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
                if (!peerPage) openingSource=CARD;
                return peerPage ? SWITCH : RESUME;
            }
            return CONSUME;
        }
        if (gesture == DESK) {
            if (!tap) {
                int move = Handset.swipe(axis,dx/2,dy/2,360,android.os.SystemClock.uptimeMillis()-deskStart,true);
                if (home.onHome() && (move == 2 || move == 3)) {
                    home.openFinder(move == 2);
                    arrive(.90f);
                } else if (home.finding() && move == -1) home.back();
                else home.shiftMonth(dx, dy);
                return CONSUME;
            }
            peerPage = false;
            boolean before = home.onHome(), finding = home.finding();
            int decision = home.tap(startX, startY);
            if (before && decision==RESUME) openingSource=DESK;
            if (before && home.content()) arrive(home.finding() ? .90f : .46f);
            return deskAction(decision,finding);
        }
        if (gesture == PANEL) return control(parked, dy, tap);
        int nav = Handset.release(gesture,startX,dx,dy,hasPeer(),Handset.held(idleAt,lastPoll));
        if (!parked && !shade && !home.reduced() && (gesture==EDGE || gesture==BOTTOM))
            motion.release(gesture,startX,dx,-dy,nav);
        if (gesture == TOP && parked && tap && startX >= 208 && startX < 512 && home.onHome()) {
            home.tap(startX,startY);
        } else if (nav == SHADE) {
            openShade();
        } else if (nav == QUICK_SWITCH) {
            return parked ? SWITCH : QUICK_SWITCH;
        } else if (nav == HOME || nav == PARK) {
            boolean goHome = nav == HOME;
            if (!parked) return nav;
            peerPage = false;
            home.show(goHome || home.recents() ? TaskHome.HOME : TaskHome.RECENTS);
        } else if (nav == BACK) {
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

    boolean inMotion() { return motion.active() || animating || settling && shade; }

    // Redraw only the first slot so the glass underneath travels with
    // the dock and the application icon travels with the moving window.
    void clearLaunchSlot(Canvas c) {
        c.save();
        c.clipRect(54,1372,191,1516);
        backdrop(c,false);
        home.dockGlass(c,light);
        c.restore();
    }

    void desktop(Canvas c) {
        backdrop(c,false);
        home.desktop(c,icons,light,-1,-1,false);
        clearLaunchSlot(c);
    }

    void overview(Canvas c) {
        boolean moving=motion.overview();
        if (moving && motion.desktop(c,this)) {
            motion.draw(c,thumbnail);
            motion.icon(c,home);
            overlay(c,0xff111b3a);
            return;
        }
        backdrop(c,home.recents() || home.finding());
        if (home.recents()) drawCard(c,moving);
        else {
            float dx=x-startX, dy=startY-y;
            boolean edge=home.content() && !shade && !home.reduced() && track==EDGE &&
                    (startX<30?dx:-dx)>12 && Math.abs(dx)>Math.abs(dy);
            boolean bottom=home.content() && !shade && !home.reduced() && track==BOTTOM &&
                    dy>15 && dy>Math.abs(dx);
            if (animating) {
                long span=android.os.SystemClock.uptimeMillis()-transitionStart;
                if (span>=355 || home.reduced() || shade) animating=false;
            }
            boolean transform=animating || edge || bottom;
            if (transform) {
                home.desktop(c,icons,light,-1,-1,false);
                c.save();
                float scale,pivotX,pivotY,offsetX,offsetY;
                if (animating) {
                    float step=(android.os.SystemClock.uptimeMillis()-transitionStart)/355f;
                    float phase=Handset.spring(step);
                    scale=fromScale+(1-fromScale)*phase;
                    pivotX=originX; pivotY=originY;
                    offsetX=offsetY=0;
                } else {
                    float delta=Handset.pull((int)(edge?Math.abs(dx):dy),edge?480:720);
                    scale=1-(edge?.12f:.50f)*delta;
                    pivotX=360; pivotY=800;
                    offsetX=edge?dx*.92f:dx*.28f;
                    offsetY=edge?0:-dy*.30f;
                }
                c.translate(offsetX,offsetY);
                c.scale(scale,scale,pivotX,pivotY);
                float radius=Math.max(0,Math.min(84,(1-scale)*570));
                gestureClip.reset();
                gestureClip.addRoundRect(0,0,720,1600,radius,radius,Path.Direction.CW);
                c.clipPath(gestureClip);
                // An opaque backing keeps text and widgets below the moving
                // card out of the tool's translucent background.
                if (home.finding()) backdrop(c,true);
                else c.drawColor(light?0xffe6edfb:0xff08152b);
            }
            home.draw(c,icons,light,track==DESK?startX:-1,track==DESK?startY:-1);
            if(transform)c.restore();
        }
        if (moving) motion.draw(c,thumbnail);
        overlay(c, home.finding() && (light || home.finder.keyboard()) ? Color.WHITE : 0xff111b3a);
    }

    private void drawCard(Canvas c,boolean moving) {
        c.drawColor(0x45060d30);
        home.status(c);
        int slide = slide();
        taskCard(c, false, -slide,moving);
        if (hasPeer()) {
            taskCard(c, true, STRIDE - slide,false);
            box(c, peerPage ? 353 : 334, 1379, peerPage ? 386 : 367, 1389, 5, Color.WHITE);
            box(c, peerPage ? 334 : 376, 1379, peerPage ? 344 : 386, 1389, 5, 0x80ffffff);
        }
    }

    private void taskCard(Canvas c, boolean other, int offset, boolean moving) {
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
        if (moving) { c.restore(); return; }
        box(c, 121, 304, 599, 1354, 49, 0x44101839);
        box(c, 123, 298, 597, 1344, 48, 0x88ffffff);
        Glass.shape(gestureClip,card,45);
        c.clipPath(gestureClip);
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

    void idle() {
        if (track == BOTTOM && startY-y > 165) {
            lastPoll = android.os.SystemClock.uptimeMillis();
            if (idleAt < 0 || idleAt > lastPoll) idleAt = lastPoll;
        }
    }

    /** Transform the actual View hierarchy on the software canvas during a gesture.
     * No copy of a live app or a protected panel is needed. */
    void slidePanel(Canvas canvas) {
        if (motion.live(track, startX, x - startX, startY - y)) {
            motion.dimParent(canvas);
            motion.begin(canvas);
        }
    }

    boolean beginGesture(Canvas c, Bitmap previous, boolean protectedWindow) {
        if (shade || resting || home.reduced() || protectedWindow && motion.opening()) {
            motion.reset();
            return false;
        }
        if (!motion.live(track,startX,x-startX,startY-y)) return false;
        if (motion.fromCard()) {
            backdrop(c,true);
            drawCard(c,true);
        } else if (motion.opening()) {
            if (!motion.desktop(c,this)) backdrop(c,false);
        } else if (previous != null && edgeMoving()) {
            motion.behind(c, previous);
        } else {
            backdrop(c,true);
            c.drawColor(0x55071328);
        }
        motion.begin(c);
        return true;
    }

    void endGesture(Canvas c) {
        c.restore();
        motion.icon(c,home);
    }

    void overlay(Canvas c, int bottomColor) {
        if (resting) {
            rest(c);
            return;
        }
        if (track == EDGE && !shade && (startX < 30 ? x - startX : startX - x) >
                Math.max(24,Math.abs(y-startY))) {
            float travel=Handset.pull(Math.abs(x-startX)-24,109);
            int inset=(int)(15+travel*44);
            int cx = startX < 30 ? inset : 720-inset;
            int cy = Math.max(124, Math.min(1476, y));
            int r=(int)(21+travel*18);
            glass(c,cx-r,cy-r,cx+r,cy+r,r,0xff112551,128);
            glyphs.chevron(c,cx,cy,(startX<30?1:-1)*(int)(r*.34f),Color.WHITE);
        }
        if (track == BOTTOM && hasPeer() && Math.abs(x - startX) > Math.max(30, Math.abs(y - startY))) {
            int delta = Math.min(176, Math.abs(x - startX));
            int cx = 360 + (x < startX ? -1 : 1) * (delta / 3);
            int top = 1452 - delta / 3;
            box(c, cx-89, top-6, cx+89, top+113, 56, delta >= 176 ? 0xfa377aff : 0xda182549);
            home.appIcon(c, true, cx-44, top+8, 88);
            glyphs.chevron(c, cx + (x < startX ? -65 : 65), top+52, x < startX ? 9 : -9, Color.WHITE);
        }
        int pull = track == TOP ? Math.max(0, y - startY) : 0;
        if (shade || pull > 24) {
            ensureArt();
            c.save();
            boolean extended = notices != null && panelMode == 0;
            int height = sheetHeight();
            float reveal=1;
            if (!shade) reveal=Handset.guestReveal(pull,0,height);
            else if (settling) {
                long span=android.os.SystemClock.uptimeMillis()-revealStart;
                reveal=revealFrom+(1-revealFrom)*Handset.ease(span/302f);
                if (span>=302 || home.reduced()) { settling=false; reveal=1; }
            } else if (track == PANEL && !notificationRow() && y<startY && startY-y>Math.abs(x-startX)
                    && (panelMode==QUICK ? !quick.slider(startX,startY) :
                    panelMode==NOTICES || startY<508 || startY>height-92)) {
                reveal=Handset.guestReveal(-1,startY-y,height);
            }
            c.drawColor((int)(101*reveal) << 24);
            c.translate(0,(reveal-1)*height);
            int ink = light ? 0xff192345 : 0xfff7f9ff;
            int tile = light ? 0xfaffffff : 0xdf354666;
            boolean full=height==1600;
            gestureClip.reset();
            float radius=full ? (1-reveal)*88 : 68;
            gestureClip.addRoundRect(full?0:12,-88,full?720:708,height,radius,radius,Path.Direction.CW);
            c.clipPath(gestureClip);
            int dragY=track==PANEL?startY:-1;
            int dx=Math.abs(x-startX)>Math.abs(y-startY)?x-startX:0;
            if (panelMode==NOTICES) {
                backdrop(c,false);
                cover.draw(c,home,time,date);
                cover.center(c,home,notices,light,dragY,dx,startX);
            } else {
                backdrop(c,true);
                c.drawColor(light ? 0xadcfdfff : 0x88081430);
                home.clockShown();
                if (panelMode==QUICK) quick.draw(c,home,frosted,icons,light,dim,
                        track==PANEL?quick.hit(startX,startY):-1);
                else if (panelMode == WALL || panelMode == LANGUAGE) chooser(c, ink, tile);
                else controls(c, ink, tile);
                if (extended) notices.draw(c,ink,light,home,dragY,dx);
            }
            if (height<1500) box(c, 305, height - 48, 415, height - 40, 4, ink);
            c.restore();
        }
        if (shade && panelMode==NOTICES) bottomColor=Color.BLACK;
        if (shade && panelMode==QUICK) bottomColor=light?Color.WHITE:Color.BLACK;
        int luma = Color.red(bottomColor) * 3 + Color.green(bottomColor) * 6 + Color.blue(bottomColor);
        handle(c, luma < 1300 ? 0xeaffffff : 0xcf101628);
        if (dim > 0) c.drawColor(dim << 24);
    }

    private void controls(Canvas c, int ink, int tile) {
        Date now = new Date();
        text(c, time.format(now), 173, 158, 82, ink, true);
        text(c, date.format(now), 192, 214, 27, ink, false);
        text(c, language.text("Control Center","控制中心","コントロールセンター","제어 센터"),
                512,151,30,ink,true);
        int base = light ? 0xfffafbff : 0xff192342;
        int alpha = light ? 185 : 145;
        for (int i = 0; i < 2; i++) {
            int x = 48+326*i;
            glass(c,x,291,x+298,466,83,base,alpha);
            boolean theme = i == 0;
            symbols.draw(c,theme ? light ? ControlGlyphs.SUN : ControlGlyphs.MOON : ControlGlyphs.WINDOWS,
                    x+66,380,61,theme ? light ? 0xffed8300 : 0xffc5beff : ink);
            text(c,theme ? language.text("Appearance","外观","外観","화면 모드")
                         : language.text("Apps","应用","アプリ","앱"), x+183,359,23,ink,false);
            text(c,theme ? light ? language.text("Light","浅色","ライト","라이트")
                                  : language.text("Dark","深色","ダーク","다크")
                         : language.text("Recents","最近使用","履歴","최근 앱"),x+183,409,30,ink,true);
        }
        glass(c,48,508,672,650,71,base,alpha);
        int thumb = 616 - dim * 443 / 156;
        c.save();
        gestureClip.reset();
        gestureClip.addRoundRect(48,508,672,650,71,71,Path.Direction.CW);
        c.clipPath(gestureClip);
        box(c,48,508,dim == 0 ? 672 : thumb,650,0,light ? 0xff263351 : Color.WHITE);
        c.restore();
        symbols.draw(c,ControlGlyphs.SUN,112,579,55,light ? Color.WHITE : 0xff253355);
        String[] names = {language.text("Wallpaper","壁纸","壁紙","배경화면"),
                language.text("Language","语言","言語","언어"),
                language.text("Rest","息屏","休止","휴식")};
        int[] marks = {ControlGlyphs.PHOTO,ControlGlyphs.GLOBE,ControlGlyphs.LOCK};
        for (int i = 0; i < 3; i++) {
            int x = 144 + i*216;
            glass(c,x-73,685,x+73,831,73,base,alpha);
            symbols.draw(c,marks[i],x,758,67,ink);
            text(c,names[i],x,872,25,ink,false);
        }
    }

    private void chooser(Canvas c, int ink, int tile) {
        boolean art = panelMode == WALL;
        glyphs.chevron(c, 82, 124, 17, ink);
        text(c, art ? language.text("Wallpaper","壁纸","壁紙","배경화면") :
                language.text("System UI language","系统界面语言","システム画面の言語","시스템 화면 언어"),
                360, 139, 41, ink, true);
        if (art) {
            int[] order = {ALPINE, PRISM, COAST};
            for (int i = 0; i < 3; i++) {
                int x = 152 + 208 * i;
                boolean selected = scene == order[i];
                box(c, x-98, 299, x+98, 814, 42, selected ? 0xff2879f8 : tile);
                c.save();
                RectF preview = new RectF(x-91, 306, x+91, 731);
                Path corner = new Path();
                corner.addRoundRect(preview, 38, 38, Path.Direction.CW);
                c.clipPath(corner);
                paint.setColor(Color.WHITE);
                Bitmap frame = scene(order[i]);
                Glass.cover(source, frame, 182, 425);
                c.drawBitmap(frame, source, preview, paint);
                text(c,time.format(new Date()),x,394,37,Color.WHITE,true);
                c.restore();
                text(c, i == 0 ? language.text("Alpine","雪山","雪山","설산") :
                        i == 1 ? language.text("Prism","棱镜","プリズム","프리즘") :
                        language.text("Cove","海湾","入江","해변"), x,784,26,selected ? Color.WHITE : ink,true);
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
        backdrop(c,false);
        c.drawColor(0x22060f32);
        int drag = track == PANEL ? Math.min(0, y-startY) : 0;
        c.save();
        c.translate(0, drag * .32f);
        cover.draw(c,home,time,date);
        glass(c,127,1399,593,1504,53,0xff101933,72);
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
