package org.bndroid.counter;

import android.content.res.AssetManager;
import android.os.Process;
import android.util.Log;

import java.io.File;
import java.io.IOException;
import java.io.RandomAccessFile;

final class CounterMath {
    static native int next(int value);
    private static native String location();
    private static native long verify(int uid);
    private static native boolean readAsset(AssetManager assets);
    private static native boolean sharedCounter(String path);

    static void initialize(String directory, AssetManager assets, File files) throws IOException {
        System.loadLibrary("counter");
        String path = directory + "/libcounter.so";
        long base = verify(Process.myUid());
        if (!path.equals(location()) || base <= 0 || next(41) != 42)
            throw new IllegalStateException("Invalid native Counter library " + location() + " result=" + base);
        if (!readAsset(assets)) throw new IllegalStateException("NDK asset read failed");
        Log.i("bndroid-counter", "COUNTER_NDK_OK library=libandroid.so asset=1 eof=1 missing=1");
        File counter = new File(files, "shared-counter.bin");
        if (!sharedCounter(counter.getAbsolutePath()))
            throw new IllegalStateException("Shared counter aliases disagree");
        try (RandomAccessFile reader = new RandomAccessFile(counter, "r")) {
            if (reader.length() != 4 || Integer.reverseBytes(reader.readInt()) != 42)
                throw new IOException("Invalid file after unmapping shared counter");
        }
        if (!counter.delete()) throw new IOException("Cannot remove shared counter");
        Log.i("bndroid-counter", "COUNTER_MMAP_OK bytes=4 aliases=2 closed=1 value=42");
        Log.i("bndroid-counter", "COUNTER_JNI_OK uid=" + Process.myUid()
                + " library=" + path + " base=" + Long.toHexString(base) + " wx=1 relro=1");
    }
}
