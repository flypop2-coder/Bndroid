package org.bndroid.bill;

import android.app.Service;
import android.content.ComponentName;
import android.content.ContentValues;
import android.content.Intent;
import android.os.IBinder;
import android.os.Looper;
import android.util.Log;

/** Store an immutable copy of the submitted values, then notify the parent feature. */
public final class DraftService extends Service {
    @Override public int onStartCommand(Intent intent, int flags, int id) {
        if (flags != 0 || getClassLoader() != BillActivity.class.getClassLoader()
                || getClassLoader().getParent() != Amount.class.getClassLoader()
                || Looper.myLooper() != Looper.getMainLooper()
                || !new ComponentName(this, DraftService.class).equals(intent.getComponent()))
            throw new IllegalStateException("Wrong feature service context");
        String amount = intent.getStringExtra("amount");
        int people = intent.getIntExtra("people", -1);
        ContentValues values = new ContentValues();
        values.put("amount", amount);
        values.put("people", people);
        if (getContentResolver().update(DraftProvider.URI, values, null, null) != 1)
            throw new IllegalStateException("Could not save the draft");
        Log.i("bndroid-bill", "BILL_SERVICE_OK split=bill");
        sendBroadcast(new Intent(this, SavedReceiver.class).putExtra("amount", amount).putExtra("people", people));
        stopSelfResult(id);
        return START_NOT_STICKY;
    }

    @Override public IBinder onBind(Intent intent) { return null; }
}
