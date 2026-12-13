package org.bndroid.counter;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.os.Looper;
import android.util.Log;

/** Use the public Context API, including the Activity's real ReceiverDispatcher. */
final class BroadcastCheck {
    private final Context context;
    private final String changed, next;
    private final Listener left = new Listener(), right = new Listener();
    private int delivered;

    static void start(Context context) {
        new BroadcastCheck(context).send();
    }

    private BroadcastCheck(Context context) {
        this.context = context;
        changed = context.getPackageName() + ".COUNT_CHANGED";
        next = context.getPackageName() + ".COUNT_NEXT";
    }

    private void register(Listener listener, String action) {
        if (context.registerReceiver(listener, new IntentFilter(action), Context.RECEIVER_NOT_EXPORTED) != null)
            throw new IllegalStateException("Unexpected sticky local intent");
    }

    private void rejected(Intent intent) {
        try {
            context.sendBroadcast(intent);
            throw new IllegalStateException("Unexpected broadcast authority");
        } catch (SecurityException expected) {
            // The attached package owns neither system actions nor other destinations.
        }
    }

    private void send() {
        register(left, changed);
        register(left, next);
        register(left, changed);
        register(right, changed);
        rejected(new Intent(Intent.ACTION_TIME_TICK));
        rejected(new Intent(Intent.ACTION_BATTERY_CHANGED).setPackage("org.example.absent"));
        // Even a matching local action must not be delivered to us when
        // the broadcast explicitly targets an uninstalled peer.
        context.sendBroadcast(new Intent(changed).setPackage("org.example.absent"));
        context.sendBroadcast(new Intent("org.example.library.PING").setPackage("org.example.absent")
                .addFlags(Intent.FLAG_INCLUDE_STOPPED_PACKAGES));
        rejected(new Intent(changed).putExtra("nested", new Intent(next)));
        context.sendBroadcast(new Intent(changed + "_OTHER"));
        Intent request = new Intent(changed).setPackage(context.getPackageName())
                .putExtra("text", "共 42 项").putExtra("count", 42).putExtra("ready", true)
                .putExtra("total", 0x100000002L);
        context.sendBroadcast(request);
        request.putExtra("count", -1);
        if (delivered != 0) throw new IllegalStateException("Synchronous callback");
    }

    private final class Listener extends BroadcastReceiver {
        private int calls;

        @Override public void onReceive(Context owner, Intent intent) {
            if (Looper.myLooper() != Looper.getMainLooper() || isOrderedBroadcast()
                    || isInitialStickyBroadcast() || owner != context)
                throw new IllegalStateException("Wrong broadcast context");
            ++calls;
            if (calls == 1) {
                if (!changed.equals(intent.getAction()) || !context.getPackageName().equals(intent.getPackage())
                        || !"共 42 项".equals(intent.getStringExtra("text"))
                        || intent.getIntExtra("count", -1) != 42 || !intent.getBooleanExtra("ready", false)
                        || intent.getLongExtra("total", 0) != 0x100000002L)
                    throw new IllegalStateException("Bad broadcast payload");
                intent.putExtra("count", 0);
                if (++delivered == 2) {
                    context.unregisterReceiver(right);
                    context.sendBroadcast(new Intent(next));
                }
                return;
            }
            if (this != left || calls != 2 || delivered != 2 || !next.equals(intent.getAction())
                    || intent.getPackage() != null || intent.getExtras() != null)
                throw new IllegalStateException("Duplicate or mismatched delivery");
            context.unregisterReceiver(left);
            context.sendBroadcast(new Intent(changed).setPackage(context.getPackageName()));
            Log.i("bndroid-counter", "COUNTER_BROADCAST_OK receivers=2 callbacks=3 rejected=3 removed=2");
            PendingCheck.start(context);
        }
    }
}
