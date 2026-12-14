package org.bndroid.preview;

/** Count a hold only after the broker has drained queued pointer events.
 * Rasterising the first glass frame or a slow application must never count
 * as a pause if an UP was already waiting. Samples are in monotonic ms. */
final class GestureHold {
    private int anchorX, anchorY;
    private long idleAt = -1;
    private boolean held;

    void reset(int x, int y) {
        anchorX = x;
        anchorY = y;
        idleAt = -1;
        held = false;
    }

    void motion(int x, int y) {
        if (Math.abs(x-anchorX)>16 || Math.abs(y-anchorY)>16) reset(x,y);
    }

    void idle(long now) {
        if (idleAt < 0 || idleAt > now) idleAt = now;
        held = now - idleAt >= 220;
    }

    boolean showHome(int up) { return up >= 480 && !held; }
}
