package org.bndroid.bill;

import android.content.BroadcastReceiver;
import android.content.ComponentName;
import android.content.ContentResolver;
import android.content.Context;
import android.content.Intent;
import android.os.Looper;
import android.util.Log;

/** Acknowledge a committed draft only after the parent feature can read it. */
public final class SavedReceiver extends BroadcastReceiver {
    @Override public void onReceive(Context context, Intent intent) {
        if (context.getClassLoader() != Amount.class.getClassLoader()
                || getClass().getClassLoader() != Amount.class.getClassLoader()
                || Looper.myLooper() != Looper.getMainLooper() || isOrderedBroadcast()
                || !new ComponentName(context, SavedReceiver.class).equals(intent.getComponent()))
            throw new IllegalStateException("Wrong bill receiver dispatch");
        ContentResolver resolver = context.getContentResolver();
        Amount saved = DraftProvider.load(resolver);
        if (saved == null || !saved.input().equals(intent.getStringExtra("amount"))
                || saved.people() != intent.getIntExtra("people", -1))
            throw new IllegalStateException("Uncommitted draft");
        Log.i("bndroid-bill", "BILL_RECEIVER_OK split=amount");
        resolver.notifyChange(DraftProvider.URI, null, ContentResolver.NOTIFY_UPDATE);
    }
}
