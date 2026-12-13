package org.bndroid.counter;

import android.app.Service;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.ServiceConnection;
import android.os.Binder;
import android.os.IBinder;
import android.os.Looper;
import android.util.Log;

import java.io.DataInputStream;
import java.io.IOException;

/** Use only public Android APIs. The last session survives all Activity visits. */
public class CountService extends Service {
    public static final class Session extends CountService {
        private boolean bound;
        private int unbinds;

        final class Reader extends Binder {
            int read() {
                if (!bound) throw new IllegalStateException("Read after unbind");
                return readCount();
            }
        }

        @Override public IBinder onBind(Intent intent) {
            if (bound || unbinds != 0) throw new IllegalStateException("Repeated onBind");
            bound = true;
            return new Reader();
        }

        @Override public void onRebind(Intent intent) {
            if (bound || unbinds != 1) throw new IllegalStateException("Unexpected rebind");
            bound = true;
        }

        @Override public boolean onUnbind(Intent intent) {
            if (!bound) throw new IllegalStateException("No active clients");
            bound = false;
            return ++unbinds == 1;
        }
    }

    public static final class BoundOnly extends Service {
        private boolean called;

        @Override public IBinder onBind(Intent intent) {
            called = true;
            return null;
        }

        @Override public boolean onUnbind(Intent intent) {
            if (!called) throw new IllegalStateException("Missing null publication");
            return false;
        }

        @Override public void onDestroy() {
            Log.i("bndroid-counter", "COUNTER_BINDING_RELEASED null=1");
            super.onDestroy();
        }
    }

    private static final class Clients {
        private final Context context;
        private final Intent session;
        private IBinder shared;
        private int calls;

        Clients(Context context, Intent session) {
            this.context = context;
            this.session = session;
        }

        void subscribe(Intent intent, boolean expectNull) {
            ServiceConnection client = new ServiceConnection() {
                @Override public void onServiceConnected(ComponentName name, IBinder binder) {
                    if (expectNull || !name.equals(session.getComponent()) || !(binder instanceof Session.Reader)
                            || (shared != null && shared != binder) || ((Session.Reader)binder).read() < 0)
                        throw new IllegalStateException("Wrong service connection");
                    shared = binder;
                    context.unbindService(this);
                    if (++calls == 2) subscribe(session, false);
                    if (calls == 3) Log.i("bndroid-counter", "COUNTER_BINDING_OK reads=3 shared=1");
                }

                @Override public void onNullBinding(ComponentName name) {
                    if (!expectNull || !name.equals(intent.getComponent()))
                        throw new IllegalStateException("Unexpected null binding");
                    context.unbindService(this);
                }

                @Override public void onServiceDisconnected(ComponentName name) {
                    throw new IllegalStateException("Unexpected service death");
                }
            };
            if (!context.bindService(intent, client, Context.BIND_AUTO_CREATE))
                throw new IllegalStateException("Binding refused");
        }
    }

    private static int instances;
    private int instance, starts;

    static void verify(Context context) {
        if (context.startService(new Intent(context, PowerCheck.SampleJob.class)) != null
                || context.startService(new Intent().setClassName("org.example", "org.example.Other")) != null)
            throw new IllegalStateException("Unexpected service outside the local catalog");
        Intent work = new Intent(context, CountService.class);
        Intent session = new Intent(context, Session.class);
        if (!work.getComponent().equals(context.startService(work.putExtra("sequence", 1)))
                || !work.getComponent().equals(context.startService(work.putExtra("sequence", 2)))
                || !session.getComponent().equals(context.startService(session))
                || !context.stopService(session) || context.stopService(session)
                || !session.getComponent().equals(context.startService(session)))
            throw new IllegalStateException("Local service request failed");
        Clients clients = new Clients(context, session);
        clients.subscribe(session, false);
        clients.subscribe(session, false);
        clients.subscribe(new Intent(context, BoundOnly.class), true);
    }

    @Override public void onCreate() {
        super.onCreate();
        instance = ++instances;
        if (Looper.myLooper() != Looper.getMainLooper() || getApplication() != getApplicationContext()
                || (instance == 1) != (getClass() == CountService.class) || instance > 3)
            throw new IllegalStateException("Invalid service creation");
    }

    @Override public int onStartCommand(Intent intent, int flags, int id) {
        if (flags != 0 || ++starts != id || !new ComponentName(this, getClass()).equals(intent.getComponent()))
            throw new IllegalStateException("Invalid start command");
        if (instance == 1 && (intent.getIntExtra("sequence", -1) != id || stopSelfResult(id) != (id == 2)))
            throw new IllegalStateException("Unexpected sequence or stale stop result");
        return START_NOT_STICKY;
    }

    @Override public void onDestroy() {
        if (starts != (instance == 1 ? 2 : 1) || (instance == 2 && stopSelfResult(1)))
            throw new IllegalStateException("Invalid service stop");
        if (instance == 3 && ((Session)this).unbinds != 2)
            throw new IllegalStateException("Missing unbind or rebind");
        Log.i("bndroid-counter", "COUNTER_SERVICE_STOPPED instance=" + instance
                + " starts=" + starts + " count=" + readCount());
        super.onDestroy();
    }

    final int readCount() {
        try (DataInputStream input = new DataInputStream(openFileInput("count"))) {
            return input.readInt();
        } catch (IOException e) {
            throw new IllegalStateException("Missing private count", e);
        }
    }

    @Override public IBinder onBind(Intent intent) {
        return null;
    }
}
