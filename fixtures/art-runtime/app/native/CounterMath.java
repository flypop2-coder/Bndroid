package org.bndroid.counter;

import android.content.res.AssetManager;
import android.os.Process;
import android.util.Log;

final class CounterMath {
    static native int next(int value);
    private static native String location();
    private static native long verify(int uid);
    private static native boolean readAsset(AssetManager assets);

    static void initialize(String directory, AssetManager assets) {
        System.loadLibrary("counter");
        String path = directory + "/libcounter.so";
        long base = verify(Process.myUid());
        if (!path.equals(location()) || base <= 0 || next(41) != 42)
            throw new IllegalStateException("Invalid native Counter library " + location() + " result=" + base);
        if (!readAsset(assets)) throw new IllegalStateException("NDK asset read failed");
        Log.i("bndroid-counter", "COUNTER_NDK_OK library=libandroid.so asset=1 eof=1 missing=1");
        Log.i("bndroid-counter", "COUNTER_JNI_OK uid=" + Process.myUid()
                + " library=" + path + " base=" + Long.toHexString(base) + " wx=1 relro=1");
    }
}
