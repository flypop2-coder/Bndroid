package org.bndroid.device;

/** Primitive ABI only. All selection, geometry and validation live in Rust. */
final class Hardware {
    private Hardware() {}
    static { System.loadLibrary("bndrdesk"); }
    static native long stream(int w, int h, int a, int b, int pixels);
    static native int rotation(int sensor, int display, boolean front);
    static native float point(float x, float y, int rotation, boolean front, boolean vertical);
    static native int meter(float value, int axis, int cross, int w, int h, int half);
    static native float zoom(float low, float high, float value);
    static native int inset(int pixels,float ratio);
    static native boolean fix(double lat, double lon, float meters, long age);
    static native boolean audio(long duration, long bytes);
    static native int limit();
    static native long bytes();
    static native long duration(long started,long now,long pausedAt,long pausedMs);
    static native boolean dial(int length, int key);
    static native float ease(float t);
}
