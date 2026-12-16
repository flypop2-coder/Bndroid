package org.bndroid.preview;

/** Value-only boundary with bndr-handset. No Java object or mutable native
 * state survives a call, including during activity or profile changes. */
final class Handset {
    private Handset() {}
    static { System.loadLibrary("bndrdesk"); }

    static final int REUSE_CARD = 1, REPAINT_CARD = 2;
    static native boolean overviewEdge(int startFromBottom,int dx,int rise);
    static native int deckAction(int dx,int dy,int width,long elapsed,int axis);
    static native float deckOffset(float distance);
    static native int card(boolean complete, boolean protectedFrame, boolean drawn, boolean open);
    static native int guestPanel(int x);
    static native float guestReveal(int down, int up, int height);
    static native int panel(int x, int y, int width, boolean editing);
    static native float slide(int dx,int up,int height,boolean tracking);
    static native boolean closes(int up,long millis,boolean cancelled);
    static native int notice(int dx, int dy, int width, long duration, boolean clearable, boolean cancelled);
    static native long order(long scores);
    static native int findItem(long sorted, int slot, int count);
    static native int findHit(int x, int y, boolean keyboard, boolean typed);
    static native int findPoint(int index, boolean typed);
    static native int page(int index);
    static native int start(int page, int count);
    static native int destination(int count, int page, int width, int step, int x, int y);
    static native int source(int index, int from, int to);
    static native int edge(int x, int width, int page, int last);
    static native int axis(int dx, int dy, boolean corner);
    static native int swipe(int track, int dx, int dy, int width, long elapsed, boolean last);
    static native float offset(float delta, float width, boolean outer);
    static native int predecessor(int left);
    static native int editorPan(int caret, int bottom, int inset);
    static native long opening(boolean dock, float progress);
    static native long placement(int track,int startX,int dx,int rise,int target,float progress);
    static native float spring(float progress);
    static native float ease(float progress);
    static native float pull(int distance, int full);
    static native boolean moved(int x, int y, int anchorX, int anchorY);
    static native boolean held(long idleAt, long lastPoll);
    static native int release(int track, int startX, int dx, int dy, boolean paired, boolean held);
    static native int pack(int dim, int locale, int scene, boolean light);
    static native int decode(int preferences);
    static native long adjust(long duration, int action);
    static native int phase(long duration, long mark, long now);
    static native long toggle(long duration, long mark, long now);
    static native long remaining(long duration, long mark, long now);
    static native double convert(int pair, boolean reversed, double input);
}
