package org.bndroid.preview;

import android.graphics.*;
import android.os.SystemClock;

/** Presentation state only. The live View is transformed in place. Once
 * stopped, only a task card already approved for display can animate. */
final class AppMotion {
    private static final int RESTORE = -1;
    private final RectF box = new RectF(), image = new RectF();
    private final Rect sample = new Rect();
    private final Path mask = new Path();
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private int track, start, dx, rise, waiting, target;
    private long began;
    private float fraction;
    private Bitmap background;

    void reset() {
        waiting = target = 0;
        if (background!=null) {
            background.recycle();
            background=null;
        }
    }
    boolean active() { return target != 0; }

    void release(int edge, int startX, int horizontal, int up, int destination) {
        reset();
        if (Handset.placement(edge,startX,horizontal,up,0,0)==0) return;
        track=edge;
        start=startX;
        dx=horizontal;
        rise=up;
        if (destination==PhoneShell.HOME || destination==PhoneShell.PARK) waiting=destination;
        else if (destination==0) {
            target=RESTORE;
            began=SystemClock.uptimeMillis();
        }
    }

    void stopped(boolean home, boolean visible) {
        target=visible && waiting==(home?PhoneShell.HOME:PhoneShell.PARK)?waiting:0;
        began=-1;
        waiting=0;
    }

    private boolean decode(long pose) {
        if (pose==0) return false;
        int l=(short)pose, t=(short)(pose>>16);
        box.set(l,t,l+(short)(pose>>32),t+(short)(pose>>48));
        return !box.isEmpty();
    }

    private boolean frame(int duration) {
        long now=SystemClock.uptimeMillis();
        if (began<0) began=now;
        fraction=(now-began)/(float)duration;
        if (fraction>=1 || !decode(Handset.placement(track,start,dx,rise,target,fraction))) {
            reset();
            return false;
        }
        return true;
    }

    boolean live(int edge, int startX, int horizontal, int up) {
        if (target==RESTORE) return frame(200);
        return decode(Handset.placement(edge,startX,horizontal,up,0,0));
    }

    boolean returning(int edge) { return target == RESTORE && track == edge; }

    void behind(Canvas c, Bitmap previous) {
        int pose = Handset.predecessor((int)box.left);
        int x = (short)pose;
        // Extend only the navigation inset below the app. Its baked-in
        // handle must not move alongside the live shell's fixed home bar.
        int h = previous.getHeight() * 1564 / 1600;
        sample.set(0, 0, previous.getWidth(), h);
        image.set(x, 0, 720 + x, 1564);
        paint.setColor(Color.WHITE);
        c.drawBitmap(previous, sample, image, paint);
        sample.top = h - 1;
        image.top = 1564;
        image.bottom = 1600;
        c.drawBitmap(previous, sample, image, paint);
        c.drawColor((pose >>> 16) << 24);
    }

    void dimParent(Canvas c) {
        c.drawColor((Handset.predecessor((int)box.left) >>> 16) << 24);
    }

    void begin(Canvas c) {
        float radius=Math.min(53,Math.max(0,(720-box.width())*.23f+Math.abs(box.left)*.19f));
        Glass.shape(mask,box,radius);
        paint.setColor(0x4202122b);
        c.save();
        c.translate(-Math.signum(box.left)*5,9);
        c.drawPath(mask,paint);
        c.restore();
        c.save();
        c.clipPath(mask);
        c.translate(box.left,box.top);
        c.scale(box.width()/720,box.height()/1600);
        c.drawColor(Color.WHITE);
    }

    boolean overview() {
        if (target!=PhoneShell.HOME && target!=PhoneShell.PARK) return false;
        return frame(target==PhoneShell.HOME?410:305);
    }

    // The short-lived cache contains just the launcher, never app pixels.
    // Android still owns the real foreground window and the task snapshot.
    boolean desktop(Canvas c, PhoneShell shell) {
        if (target!=PhoneShell.HOME) return false;
        if (background==null) {
            try {
                background=Bitmap.createBitmap(720,1600,Bitmap.Config.ARGB_8888);
            } catch (OutOfMemoryError noCache) {
                return false;
            }
            Canvas backing=new Canvas(background);
            try { shell.desktop(backing); }
            finally { backing.setBitmap(null); }
            began=SystemClock.uptimeMillis();
        }
        c.drawBitmap(background,0,0,null);
        return true;
    }

    void draw(Canvas c,Bitmap thumbnail) {
        boolean icon=target==PhoneShell.HOME;
        float fade=icon?Math.min(1, Math.max(0, (fraction-.31f)/.48f)):0;
        float radius=icon?Math.min(53,box.width()*.255f):45;
        Glass.shape(mask,box,radius);
        paint.setColor(0x4903102b);
        paint.setAlpha((int)(73*(1-fade)));
        c.save();
        c.translate(0,9);
        c.drawPath(mask,paint);
        c.restore();
        c.save();
        c.clipPath(mask);
        float height=box.width()*thumbnail.getHeight()/thumbnail.getWidth();
        image.set(box.left,box.centerY()-height*.5f,box.right,box.centerY()+height*.5f);
        paint.setColor(Color.WHITE);
        paint.setAlpha((int)(255*(1-fade)));
        c.drawBitmap(thumbnail,null,image,paint);
        c.restore();
    }
}
