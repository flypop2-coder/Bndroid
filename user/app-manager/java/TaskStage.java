import android.content.ComponentName;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.os.IBinder;
import android.os.Parcel;
import android.os.Parcelable;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.List;

/** Pre-encode permitted explicit transitions using the installed Framework.
 * The manager replaces only the checked Activity token slots for each visit.
 * No part of an app-provided parcel is ever used as a transaction body. */
final class TaskStage {
    private final IBinder token, controller;
    private final Parcel target;
    private final int code;

    TaskStage(IBinder token, IBinder controller, Parcel target, int code) {
        this.token = token;
        this.controller = controller;
        this.target = target;
        this.code = code;
    }

    private void transaction(boolean substitute, Object... items) throws Exception {
        String base = ActivityStage.TRANSACTIONS;
        Class<?> type = Class.forName(base + "ClientTransaction");
        Object transaction = type.getConstructor().newInstance();
        Method add = type.getMethod("addTransactionItem", Class.forName(base + "ClientTransactionItem"));
        for (Object item : items) add.invoke(transaction, item);
        if (substitute) {
            // On this build the typed ClientTransaction contains a Parcelable
            // list, each item starting with the task token. The native side
            // checks the actual Binder objects at these positions.
            Parcel layout = Parcel.obtain();
            try {
                layout.writeInt(1);
                layout.writeInt(items.length);
                for (Object item : items) {
                    layout.writeString(item.getClass().getName());
                    target.writeInt(layout.dataPosition());
                    ((Parcelable)item).writeToParcel(layout, 0);
                }
                int before = target.dataPosition();
                new PackageStage.ThreadWriter(target, code).schedule(transaction);
                if (target.dataPosition() - before != layout.dataSize() + 4)
                    throw new IllegalStateException("Unexpected task parcel layout");
            } finally {
                layout.recycle();
            }
        } else {
            new PackageStage.ThreadWriter(target, code).schedule(transaction);
        }
    }

    void write(ActivityInfo[] installed, ActivityInfo root, Object start, Object resume,
               Object pause, Object stop, Object destroy) throws Exception {
        List<ActivityInfo> targets = new ArrayList<>();
        for (ActivityInfo info : installed) {
            if (root.name.equals(info.name) || !info.enabled || info.targetActivity != null
                    || info.permission != null || info.launchMode != ActivityInfo.LAUNCH_MULTIPLE
                    || info.applicationInfo.uid != root.applicationInfo.uid
                    || !root.packageName.equals(info.packageName) || !root.processName.equals(info.processName)
                    || info.name == null || info.name.length() > 255) continue;
            targets.add(info);
            if (targets.size() == 12) break;
        }
        target.writeInt(targets.size());
        if (targets.isEmpty()) return;
        Object cover = Class.forName(ActivityStage.TRANSACTIONS + "PauseActivityItem")
                .getConstructor(IBinder.class, boolean.class, boolean.class, boolean.class, boolean.class)
                .newInstance(token, false, false, false, false);
        transaction(false, cover);
        transaction(false, stop);
        transaction(false, resume);
        transaction(true, pause);
        transaction(true, stop);
        transaction(true, destroy);
        Method prepare = Intent.class.getMethod("prepareToLeaveProcess", boolean.class);
        for (ActivityInfo info : targets) {
            Intent intent = new Intent().setComponent(new ComponentName(info.packageName, info.name));
            prepare.invoke(intent, false);
            target.writeString(info.name);
            PackageStage.writeItem(target, info);
            PackageStage.writeItem(target, intent);
            Object launch = ActivityStage.launch(token, controller, info, intent, 2);
            transaction(true, launch, start, resume);
        }
    }
}
