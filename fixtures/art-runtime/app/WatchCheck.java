package org.bndroid.counter;

import android.content.Context;
import android.os.FileObserver;
import android.os.Looper;
import android.util.Log;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;

/** Observe a writer replacing a private file through Android's native observer thread. */
final class WatchCheck extends FileObserver {
    private static final int[] EVENTS = {CREATE, MODIFY, CLOSE_WRITE, MOVED_FROM, MOVED_TO, DELETE};
    private static final String[] NAMES = {"pending", "pending", "pending", "pending", "saved", "saved"};
    private int index;

    private WatchCheck(File directory) {
        super(directory.getAbsolutePath(), CREATE | MODIFY | CLOSE_WRITE | MOVED_FROM | MOVED_TO | DELETE);
    }

    static WatchCheck start(Context context) {
        File directory = new File(context.getFilesDir(), "watch");
        if (!directory.mkdir()) throw new IllegalStateException("Cannot create watch directory");
        File pending = new File(directory, "pending");
        File saved = new File(directory, "saved");
        WatchCheck observer = new WatchCheck(directory);
        observer.startWatching();
        try (FileOutputStream writer = new FileOutputStream(pending)) {
            writer.write(47);
        } catch (IOException e) {
            observer.stopWatching();
            throw new IllegalStateException("Cannot write watched data", e);
        }
        if (!pending.renameTo(saved) || !saved.delete())
            throw new IllegalStateException("Cannot move or remove watched file");
        return observer;
    }

    @Override public void onEvent(int event, String path) {
        if ((event & ALL_EVENTS) == 0) return; // IN_IGNORED after stopWatching
        if (index >= EVENTS.length || Looper.myLooper() == Looper.getMainLooper()
                || event != EVENTS[index] || !NAMES[index].equals(path))
            throw new IllegalStateException("Unexpected file event at " + index);
        if (++index == EVENTS.length) {
            stopWatching();
            Log.i("bndroid-counter", "COUNTER_WATCH_OK create=1 modify=1 close=1 move=2 delete=1");
        }
    }
}
