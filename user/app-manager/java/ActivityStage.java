import android.content.ComponentName;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.content.pm.ApplicationInfo;
import android.content.pm.ProviderInfo;
import android.content.pm.InstrumentationInfo;
import android.content.res.Configuration;
import android.graphics.Rect;
import android.os.IBinder;
import android.os.Bundle;
import android.os.Parcel;
import android.os.Parcelable;
import android.view.Display;

import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import java.util.List;

/** Platform-side parcel construction for a single supervised display and task. */
final class ActivityStage {
    private static final int WIDTH = 720;
    private static final int HEIGHT = 1600;
    private static final int DENSITY = 320;
    static final String TRANSACTIONS = "android.app.servertransaction.";

    private static Parcelable display() throws Exception {
        Class<?> type = Class.forName("android.view.DisplayInfo");
        Object value = type.getConstructor().newInstance();
        Display.Mode mode = Display.Mode.class.getConstructor(int.class, int.class, int.class, float.class)
                .newInstance(1, WIDTH, HEIGHT, 60f);
        for (String key : new String[] {"logicalWidth", "appWidth", "smallestNominalAppWidth",
                "largestNominalAppWidth"}) type.getField(key).setInt(value, WIDTH);
        for (String key : new String[] {"logicalHeight", "appHeight", "smallestNominalAppHeight",
                "largestNominalAppHeight"}) type.getField(key).setInt(value, HEIGHT);
        type.getField("name").set(value, "Bndroid");
        type.getField("uniqueId").set(value, "local:0");
        type.getField("logicalDensityDpi").setInt(value, DENSITY);
        type.getField("physicalXDpi").setFloat(value, DENSITY);
        type.getField("physicalYDpi").setFloat(value, DENSITY);
        type.getField("state").setInt(value, Display.STATE_ON);
        type.getField("committedState").setInt(value, Display.STATE_ON);
        type.getField("type").setInt(value, 1); // TYPE_INTERNAL
        type.getField("canHostTasks").setBoolean(value, true);
        // The broker has neither an audio device nor a haptic actuator.
        type.getField("flags").setInt(value, Display.class.getField("FLAG_TOUCH_FEEDBACK_DISABLED").getInt(null));
        type.getField("modeId").setInt(value, 1);
        type.getField("defaultModeId").setInt(value, 1);
        type.getField("supportedModes").set(value, new Display.Mode[] {mode});
        type.getField("appsSupportedModes").set(value, new Display.Mode[] {mode});
        type.getField("supportedRefreshRates").set(value, new float[] {60f});
        type.getField("renderFrameRate").setFloat(value, 60f);
        type.getField("presentationDeadlineNanos").setLong(value, 16666667L);
        return (Parcelable) value;
    }

    static final int STATUS_HEIGHT = 56, HANDLE_HEIGHT = 48;

    private static void bar(Object state, int type, Rect frame) throws Exception {
        Class<?> source = Class.forName("android.view.InsetsSource");
        int id = (int)source.getMethod("createId", Object.class, int.class, int.class)
                .invoke(null, null, 0, type);
        Object band = state.getClass().getMethod("getOrCreateSource", int.class, int.class)
                .invoke(state, id, type);
        source.getMethod("setFrame", Rect.class).invoke(band, frame);
        source.getMethod("setVisible", boolean.class).invoke(band, true);
    }

    private static Parcelable insets(boolean bars) throws Exception {
        // Let the installed Framework serialize the same display frame and
        // sources for the attached root and both WindowMetrics queries.
        Class<?> type = Class.forName("android.view.InsetsState");
        Object state = type.getConstructor().newInstance();
        type.getMethod("setDisplayFrame", Rect.class).invoke(state, new Rect(0, 0, WIDTH, HEIGHT));
        if (bars) {
            bar(state, android.view.WindowInsets.Type.statusBars(), new Rect(0, 0, WIDTH, STATUS_HEIGHT));
            bar(state, android.view.WindowInsets.Type.navigationBars(),
                    new Rect(0, HEIGHT - HANDLE_HEIGHT, WIDTH, HEIGHT));
        }
        return (Parcelable) state;
    }

    private static Parcelable settings(IBinder endpoint) throws Exception {
        ProviderInfo info = new ProviderInfo();
        info.authority = "settings";
        info.name = "org.bndroid.settings.ReadOnlySettings";
        info.processName = "bndroid-app-manager";
        info.packageName = "org.bndroid.settings";
        info.exported = true;
        info.applicationInfo = new ApplicationInfo();
        info.applicationInfo.packageName = info.packageName;
        info.applicationInfo.processName = info.processName;
        info.applicationInfo.uid = 1001;
        Class<?> holder = Class.forName("android.app.ContentProviderHolder");
        Object record = holder.getConstructor(ProviderInfo.class).newInstance(info);
        Object provider = Class.forName("android.content.ContentProviderNative")
                .getMethod("asInterface", IBinder.class).invoke(null, endpoint);
        holder.getField("provider").set(record, provider);
        holder.getField("noReleaseNeeded").setBoolean(record, true);
        return (Parcelable)record;
    }

    static ActivityInfo softwareInfo(ActivityInfo info) {
        // No GPU or SurfaceFlinger is advertised by this software display.
        // Keep the installed manifest intact and select the rendering path
        // only for this launch. Early RenderThread startup needs a compositor.
        info = new ActivityInfo(info);
        info.flags &= ~ActivityInfo.FLAG_HARDWARE_ACCELERATED;
        return info;
    }

    static Object launch(IBinder token, IBinder controller, ActivityInfo info,
                         Intent intent, int ident) throws Exception {
        info = softwareInfo(info);
        Configuration config = PackageStage.configuration();
        Rect bounds = new Rect(0, 0, WIDTH, HEIGHT);
        Object window = Configuration.class.getField("windowConfiguration").get(config);
        for (String key : new String[] {"setBounds", "setAppBounds", "setMaxBounds"})
            window.getClass().getMethod(key, Rect.class).invoke(window, bounds);
        window.getClass().getMethod("setWindowingMode", int.class).invoke(window, 1);
        Class<?> activityWindow = Class.forName("android.window.ActivityWindowInfo");
        Object windowInfo = activityWindow.getConstructor().newInstance();
        activityWindow.getMethod("set", boolean.class, Rect.class, Rect.class)
                .invoke(windowInfo, false, bounds, bounds);
        Object client = Class.forName("android.app.IActivityClientController$Stub")
                .getMethod("asInterface", IBinder.class).invoke(null, controller);

        // Use the public constructor with the real Intent and ActivityInfo.
        // The product has one task on the default device and display.
        for (Constructor<?> ctor : Class.forName(TRANSACTIONS + "LaunchActivityItem").getConstructors()) {
            Class<?>[] types = ctor.getParameterTypes();
            if (types.length == 25 && types[1] == Intent.class && types[3] == ActivityInfo.class)
                return ctor.newInstance(token, intent, ident, info, config, new Configuration(),
                        0, ident == 1 ? null : info.packageName, null, 2, null, null, null, null, null, true, null,
                        null, client, null, false, null, null, windowInfo, Display.DEFAULT_DISPLAY);
        }
        throw new IllegalStateException("Unknown launch transaction layout");
    }

    static Bundle preview(IBinder manager) throws Exception {
        Parcel data = Parcel.obtain(manager), reply = Parcel.obtain();
        try {
            data.writeInterfaceToken(PackageStage.CONTROL);
            if (!manager.transact(4, data, reply, 0)) throw new IllegalStateException("Display grant");
            reply.readException();
            IBinder grant = reply.readStrongBinder();
            if (grant == null || reply.dataAvail() != 0) throw new IllegalStateException("Missing display grant");
            Bundle options = new Bundle();
            options.putBinder("surface", grant);
            return options;
        } finally {
            data.recycle();
            reply.recycle();
        }
    }

    private static void instrumentation(Parcel target, ApplicationInfo app) throws Exception {
        InstrumentationInfo info = new InstrumentationInfo();
        info.name = "org.bndroid.preview.Preview";
        info.packageName = "org.bndroid.preview";
        info.targetPackage = app.packageName;
        info.sourceDir = info.publicSourceDir = "/system/preview.apk";
        info.dataDir = app.dataDir;
        InstrumentationInfo.class.getField("nativeLibraryDir").set(info, app.nativeLibraryDir);
        Object abi = ApplicationInfo.class.getField("primaryCpuAbi").get(app);
        InstrumentationInfo.class.getField("primaryCpuAbi").set(info, abi);
        ApplicationInfo preview = new ApplicationInfo();
        preview.uid = app.uid;
        preview.packageName = info.packageName;
        preview.processName = app.processName;
        preview.flags = ApplicationInfo.FLAG_INSTALLED | ApplicationInfo.FLAG_HAS_CODE;
        preview.sourceDir = preview.publicSourceDir = info.sourceDir;
        preview.dataDir = app.dataDir;
        preview.targetSdkVersion = 36;
        preview.nativeLibraryDir = app.nativeLibraryDir;
        PackageStage.writeItem(target, info);
        PackageStage.writeItem(target, preview);
    }

    static void write(IBinder manager, Parcel target, ActivityInfo[] installed, ActivityInfo info,
                      int code, boolean preview, boolean bars,
                      boolean explicitMain, Intent entry, List<Integer> boundaries, String sender,
                      int receive, String inbox) throws Exception {
        Parcel req = Parcel.obtain(manager);
        Parcel reply = Parcel.obtain();
        try {
            // All Binder endpoints must outlive this parser process.
            req.writeInterfaceToken(PackageStage.CONTROL);
            if (!manager.transact(3, req, reply, 0)) throw new IllegalStateException("Activity endpoints");
            reply.readException();
            IBinder token = reply.readStrongBinder();
            IBinder controller = reply.readStrongBinder();
            IBinder provider = reply.readStrongBinder();
            if (token == null || controller == null || provider == null || reply.dataAvail() != 0)
                throw new IllegalStateException("Missing activity grant");
            Class<?> type = Class.forName(TRANSACTIONS + "ClientTransaction");
            Object transaction = type.getConstructor().newInstance();
            Method add = type.getMethod("addTransactionItem", Class.forName(TRANSACTIONS + "ClientTransactionItem"));
            ComponentName component = new ComponentName(info.packageName, info.name);
            Intent intent;
            if (entry == null) {
                intent = explicitMain ? new Intent(Intent.ACTION_MAIN).setComponent(component)
                                      : Intent.makeMainActivity(component);
                intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_RESET_TASK_IF_NEEDED);
            } else {
                intent = new Intent(entry).setComponent(component).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            }
            add.invoke(transaction, launch(token, controller, info, intent, 1));
            Object start = Class.forName(TRANSACTIONS + "StartActivityItem")
                    .getConstructor(IBinder.class, Class.forName("android.app.ActivityOptions$SceneTransitionInfo"))
                    .newInstance(token, null);
            add.invoke(transaction, start);
            Object resume = null;
            if (preview) {
                resume = Class.forName(TRANSACTIONS + "ResumeActivityItem")
                        .getConstructor(IBinder.class, boolean.class, boolean.class)
                        .newInstance(token, true, false);
                add.invoke(transaction, resume);
                instrumentation(target, info.applicationInfo);
                InputStage.write(target, WIDTH, HEIGHT);
            }
            PackageStage.writeItem(target, display());
            PackageStage.writeItem(target, insets(bars));
            PackageStage.writeItem(target, new android.graphics.Point(WIDTH, HEIGHT));
            PackageStage.writeItem(target, bars ? new Rect(0, STATUS_HEIGHT, 0, HANDLE_HEIGHT) : new Rect());
            PackageStage.writeItem(target, settings(provider));
            Bundle scale = new Bundle();
            scale.putString("value", "1.0");
            PackageStage.writeItem(target, scale);
            new PackageStage.ThreadWriter(target, code).schedule(transaction);
            if (preview) {
                // Each receives a separate acknowledgement from ActivityThread.
                // A final pause marks the Activity as finishing and reports it.
                Object pause = Class.forName(TRANSACTIONS + "PauseActivityItem")
                        .getConstructor(IBinder.class, boolean.class, boolean.class, boolean.class, boolean.class)
                        .newInstance(token, true, false, false, false);
                Object stop = Class.forName(TRANSACTIONS + "StopActivityItem")
                        .getConstructor(IBinder.class).newInstance(token);
                Object destroy = Class.forName(TRANSACTIONS + "DestroyActivityItem")
                        .getConstructor(IBinder.class, boolean.class).newInstance(token, true);
                for (Object item : new Object[] {pause, stop, destroy}) {
                    Object step = type.getConstructor().newInstance();
                    add.invoke(step, item);
                    new PackageStage.ThreadWriter(target, code).schedule(step);
                }
                new TaskStage(token, controller, target, code).write(
                        installed, info, intent, start, resume, pause, stop, destroy, boundaries, sender, receive, inbox);
            }
        } finally {
            reply.recycle();
            req.recycle();
        }
    }
}
