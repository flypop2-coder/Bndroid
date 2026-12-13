package org.bndroid.counter;

import android.content.ComponentName;
import android.content.Intent;
import android.os.Bundle;
import android.util.Log;

/** Check the new root and the object-free launch information it received. */
public final class CounterActivity extends MainActivity {
    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        Intent source = getIntent().getParcelableExtra("original", Intent.class);
        if (!isTaskRoot() || getCallingActivity() != null || getCallingPackage() != null
                || source == null || !new ComponentName(this, MainActivity.class).equals(source.getComponent())
                || !Intent.ACTION_MAIN.equals(source.getAction()) || !source.getBooleanExtra("forwarded", false)
                || !getIntent().getBooleanExtra("self", false))
            throw new IllegalStateException("Incorrect launcher handoff");
        Log.i("bndroid-counter", "COUNTER_ENTRY_READY original=1 root=1");
    }
}
