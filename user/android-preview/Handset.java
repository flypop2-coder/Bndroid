package org.bndroid.preview;

/** Value-only boundary with bndr-handset. No Java object or mutable native
 * state survives a call, including during activity or profile changes. */
final class Handset {
    private Handset() {}
    static { System.loadLibrary("bndrdesk"); }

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
