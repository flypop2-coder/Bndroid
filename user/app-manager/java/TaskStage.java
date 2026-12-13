import android.content.ComponentName;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.os.IBinder;
import android.os.Parcel;
import android.os.Parcelable;

import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/** Build Android's own task transactions, including typed payload slots.
 * Only the native manager can choose the tokens, recipient and template. */
final class TaskStage {
    // Matching bits are shared with linux_attachment and the native manager.
    static final String[] SHARE_TYPES = {"text/plain", "image/png", "image/jpeg", "image/webp",
            "application/pdf", "text/plain"};
    static final String[] EXTENSIONS = {"", "png", "jpg", "webp", "pdf", "txt"};
    private final IBinder token, controller;
    private final Parcel target;
    private final int code;

    TaskStage(IBinder token, IBinder controller, Parcel target, int code) {
        this.token = token;
        this.controller = controller;
        this.target = target;
        this.code = code;
    }

    private static int size(Parcelable... values) {
        Parcel data = Parcel.obtain();
        try {
            for (Parcelable value : values) data.writeTypedObject(value, 0);
            return data.dataSize();
        } finally {
            data.recycle();
        }
    }

    // The extra-bearing variant can also set platform extended flags. Learn
    // its exact prefix and suffix from this build, including redirect policy.
    static void filter(Parcel target, Intent plain, boolean external) throws Exception {
        Method prepare = Intent.class.getMethod("prepareToLeaveProcess", boolean.class);
        Intent sample = new Intent(plain).putExtra("bndroid.template", 0x519ac47b);
        prepare.invoke(plain, external);
        prepare.invoke(sample, external);
        encode(target, plain, sample);
    }

    // PackageManager queries do not call Intent.prepareToLeaveProcess.
    static void queryFilter(Parcel target, Intent query) {
        encode(target, query, new Intent(query).putExtra("bndroid.template", 0x519ac47b));
    }

    private static void encode(Parcel target, Intent plain, Intent sample) {
        Parcel intent = Parcel.obtain(), extras = Parcel.obtain();
        try {
            intent.writeTypedObject(sample, 0);
            extras.writeBundle(sample.getExtras());
            byte[] all = intent.marshall(), field = extras.marshall();
            int at = -1;
            for (int i = 4; i + field.length <= all.length; i += 4) {
                int j = 0;
                while (j < field.length && all[i + j] == field[j]) ++j;
                if (j != field.length) continue;
                if (at != -1) throw new IllegalStateException("Ambiguous extras slot");
                at = i;
            }
            if (at < 0) throw new IllegalStateException("Missing extras slot");
            PackageStage.writeItem(target, plain);
            PackageStage.writeItem(target, sample);
            target.writeInt(at);
            target.writeInt(field.length);
        } finally {
            extras.recycle();
            intent.recycle();
        }
    }

    // The first item's final fields identify a patchable section. Android 16
    // ends LaunchActivityItem with Intent + ActivityInfo and ActivityResultItem
    // and NewIntentItem with typed lists. Verify the fields again in C.
    private void transaction(int tail, Object... items) throws Exception {
        String base = ActivityStage.TRANSACTIONS;
        Class<?> type = Class.forName(base + "ClientTransaction");
        Object transaction = type.getConstructor().newInstance();
        Method add = type.getMethod("addTransactionItem", Class.forName(base + "ClientTransactionItem"));
        for (Object item : items) add.invoke(transaction, item);
        Parcel layout = Parcel.obtain();
        try {
            layout.writeInt(1);
            layout.writeInt(items.length);
            int patch = -1;
            for (int i = 0; i < items.length; ++i) {
                Object item = items[i];
                layout.writeString(item.getClass().getName());
                target.writeInt(layout.dataPosition());
                ((Parcelable)item).writeToParcel(layout, 0);
                if (i == 0) patch = layout.dataPosition() - tail;
            }
            if (tail > 0) target.writeInt(patch);
            int before = target.dataPosition();
            new PackageStage.ThreadWriter(target, code).schedule(transaction);
            if (target.dataPosition() - before != layout.dataSize() + 4)
                throw new IllegalStateException("Unexpected task parcel layout");
        } finally {
            layout.recycle();
        }
    }

    private void result(Object resume) throws Exception {
        Parcelable record = (Parcelable)Class.forName("android.app.ResultInfo")
                .getConstructor(String.class, int.class, int.class, Intent.class)
                .newInstance(null, 0x12567a34, 0x234589ab, null);
        Object delivery = Class.forName(ActivityStage.TRANSACTIONS + "ActivityResultItem")
                .getConstructor(IBinder.class, List.class)
                .newInstance(token, Collections.singletonList(record));
        // Skip the typed object's presence and null mResultWho words.
        transaction(size(record) - 8, delivery, resume);
        filter(target, new Intent(), true);
    }

    // The typed ReferrerIntent begins with the typed Intent. Preserve its
    // parser-owned referrer and null caller token when patching that prefix.
    private void newIntent(String packageName, Object resume) throws Exception {
        Intent plain = new Intent();
        Parcelable record = (Parcelable)Class.forName("com.android.internal.content.ReferrerIntent")
                .getConstructor(Intent.class, String.class).newInstance(plain, packageName);
        Object delivery = Class.forName(ActivityStage.TRANSACTIONS + "NewIntentItem")
                .getConstructor(IBinder.class, List.class, boolean.class)
                .newInstance(token, Collections.singletonList(record), false);
        PackageStage.writeItem(target, plain);
        transaction(size(record), delivery, resume);
    }

    static List<ActivityInfo> destinations(ActivityInfo[] installed, ActivityInfo root) {
        List<ActivityInfo> targets = new ArrayList<>();
        for (ActivityInfo info : installed) {
            if (!info.enabled || info.targetActivity != null || info.permission != null
                    || (info.launchMode != ActivityInfo.LAUNCH_MULTIPLE
                        && info.launchMode != ActivityInfo.LAUNCH_SINGLE_TOP)
                    || info.applicationInfo.uid != root.applicationInfo.uid
                    || !root.packageName.equals(info.packageName) || !root.processName.equals(info.processName)
                    || info.name == null || info.name.length() > 255) continue;
            targets.add(info);
            if (targets.size() == 24) break;
        }
        return targets;
    }

    void write(ActivityInfo[] installed, ActivityInfo root, Intent entry, Object start, Object resume,
               Object pause, Object stop, Object destroy, List<Integer> boundaries, String sender,
               int receive, String inbox) throws Exception {
        List<ActivityInfo> targets = destinations(installed, root);
        target.writeInt(targets.size());
        Object cover = Class.forName(ActivityStage.TRANSACTIONS + "PauseActivityItem")
                .getConstructor(IBinder.class, boolean.class, boolean.class, boolean.class, boolean.class)
                .newInstance(token, false, false, false, false);
        transaction(0, cover);
        transaction(0, stop);
        transaction(0, resume);
        if (targets.isEmpty()) return;
        transaction(0, pause);
        transaction(0, stop);
        transaction(0, destroy);
        result(resume);
        newIntent(root.packageName, resume);
        // Use a separate Framework-generated ReferrerIntent so a received
        // SEND can never inherit the task's own package as the caller.
        target.writeInt(receive);
        if (receive != 0) {
            newIntent(sender, resume);
            for (int i = 0; i < SHARE_TYPES.length; ++i) {
                if ((receive & (1 << i)) == 0) continue;
                Intent send = new Intent(Intent.ACTION_SEND).setType(SHARE_TYPES[i])
                        .setComponent(new ComponentName(root.packageName, root.name))
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP);
                if (i == 0) {
                    encode(target, send, new Intent(send).putExtra(Intent.EXTRA_TEXT, "text"));
                } else {
                    // Both fields reference the same receiver-local file. The
                    // manager replaces just the eight generation digits.
                    android.net.Uri uri = android.net.Uri.parse(inbox + "00000000." + EXTENSIONS[i]);
                    send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION).putExtra(Intent.EXTRA_STREAM, uri);
                    send.setClipData(new android.content.ClipData(null, new String[]{SHARE_TYPES[i]},
                            new android.content.ClipData.Item(uri)));
                    PackageStage.writeItem(target, send);
                }
            }
        }
        // The forwarded-entry template learns the extra slot using its
        // own scalar sample. Never copy the caller's shared text into it.
        filter(target, new Intent(entry).replaceExtras((android.os.Bundle)null), false);
        for (ActivityInfo info : targets) {
            // Keep the entire destination and both explicit Intent variants
            // in one handoff part, including their Binder object tables.
            boundaries.add(target.dataPosition());
            Intent intent = new Intent().setComponent(new ComponentName(info.packageName, info.name));
            target.writeString(info.name);
            target.writeInt(info.launchMode);
            PackageStage.writeItem(target, info);
            filter(target, new Intent(intent).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP), false);
            filter(target, intent, false);
            Object launch = ActivityStage.launch(token, controller, info, intent, 2);
            transaction(size(intent, ActivityStage.softwareInfo(info)), launch, start, resume);
        }
    }
}
