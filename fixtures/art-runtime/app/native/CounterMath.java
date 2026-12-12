package org.bndroid.counter;

import android.os.Process;
import android.util.Log;

final class CounterMath {
    static native int next(int value);
    private static native String location();
    private static native long verify(int uid);

    static void initialize(String directory) {
        System.loadLibrary("counter");
        String path = directory + "/libcounter.so";
        long base = verify(Process.myUid());
        if (!path.equals(location()) || base <= 0 || next(41) != 42)
            throw new IllegalStateException("Invalid native Counter library " + location() + " result=" + base);
        Log.i("bndroid-counter", "COUNTER_JNI_OK uid=" + Process.myUid()
                + " library=" + path + " base=" + Long.toHexString(base) + " wx=1 relro=1");
    }
}
