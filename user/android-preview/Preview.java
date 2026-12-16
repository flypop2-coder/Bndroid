package org.bndroid.preview;

import android.app.Activity;
import android.app.Application;
import android.app.Instrumentation;
import android.content.Context;
import android.content.res.Resources;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.os.Bundle;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.Parcel;
import android.os.ParcelFileDescriptor;
import android.os.RemoteException;
import android.os.SharedMemory;
import android.os.SystemClock;
import android.util.Log;
import android.view.InputDevice;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;

import java.nio.ByteBuffer;
import java.util.ArrayDeque;

/**
 * Explicit software preview instrumentation. The target's own Activity,
 * layout inflater, graphics code and input listeners run on the main Looper.
 * The application never gets the display broker's device grants.
 */
public final class Preview extends Instrumentation implements Application.ActivityLifecycleCallbacks {
    private static final int STOP = -2;
    private static final String TAG = "bndroid-preview";
    private static final String SURFACE = "org.bndroid.preview.ISurface";
    // An asynchronous handler keeps input and control updates runnable
    // across a View traversal's synchronization barrier. Activity and
    // application callbacks still run on the original main looper.
    private final Handler handler = Handler.createAsync(Looper.getMainLooper());
    private IBinder grant;
    private IBinder surface;
    private volatile Activity current;
    private Activity rootActivity;
    private boolean rootAttached;
    private ShareSheet share;
    private DocumentPicker picker;
    private WebPanel web;
    private static final class Stopped {
        final Activity activity;
        final SoftwareWindow window;
        Stopped(Activity activity, SoftwareWindow window) {
            this.activity = activity;
            this.window = window;
        }
    }

    private final ArrayDeque<Stopped> parked = new ArrayDeque<>();
    private boolean switching, restoring, reusing, needsActivation;
    private long awaitLayerUntil;
    private Bitmap bitmap;
    private SharedMemory storage;
    private ByteBuffer buffer;
    private int width, height, sequence;
    private long downTime;
    private final MotionEvent.PointerProperties[] finger = {new MotionEvent.PointerProperties()};
    private final MotionEvent.PointerCoords[] contact = {new MotionEvent.PointerCoords()};
    private SoftwareWindow window;
    private boolean pendingInput, hiddenFrame, completeFrame, sheetInFrame, overlaidFrame;
    // One approved frame, held only by this preview process. Never a live
    // canvas, a different task or an arbitrary entry from an older stack.
    private Activity previousOwner;
    private Bitmap previousFrame;
    private Flow flow;
    private PhoneShell shell;
    private boolean paired, retiring;
    private int statusHeight, handleHeight;
    private boolean parking, parkedTask, resumePending, finishOnResume, switchWhenStopped;
    private final Runnable overview = this::overviewTick;
    private String entryDigest;
    private final PanelHost panels = new PanelHost();
    private Keyboard keyboard;
    private final ToastOverlay toasts = new ToastOverlay();
    private final Runnable frame = this::tick;

    @Override public Application newApplication(ClassLoader loader, String name, Context context)
            throws InstantiationException, IllegalAccessException, ClassNotFoundException {
        // Native libraries may load fontconfig during Application.attach.
        // Each process uses the same read-only catalog and its own cache.
        try {
            android.system.Os.setenv("XDG_CACHE_HOME", context.getCacheDir().getAbsolutePath(), false);
            android.system.Os.setenv("FONTCONFIG_FILE", "/system/etc/fonts.conf", false);
        } catch (android.system.ErrnoException error) {
            Log.w(TAG, "Native font cache unavailable", error);
        }
        Application app;
        try {
            app = super.newApplication(loader, name, context);
        } catch (RuntimeException | Error | InstantiationException | IllegalAccessException | ClassNotFoundException failure) {
            // A custom Application may have installed its own crash handler
            // before attach finished. Record the failure before rethrowing.
            Log.e(TAG, "PREVIEW_APPLICATION_ATTACH_FAILED", failure);
            throw failure;
        }
        Log.i(TAG, "PREVIEW_HEAP max_bytes=" + Runtime.getRuntime().maxMemory());
        // Some apps replace Instrumentation during attach() and forward only
        // a subset of Application callbacks. Use that path just to discover
        // each Activity, then follow the Activity's own lifecycle directly.
        app.registerActivityLifecycleCallbacks(new ActivityObserver() {
            @Override public void onActivityPreCreated(Activity activity, Bundle state) {
                installWindow(activity);
                activity.registerActivityLifecycleCallbacks(Preview.this);
            }
        });
        return app;
    }

    @Override public void onCreate(Bundle options) {
        super.onCreate(options);
        configure(options);
    }

    private void configure(Bundle options) {
        if (grant != null) return;
        if (options == null || options.getBinder("surface") == null)
            throw new IllegalStateException("Missing preview capability");
        grant = options.getBinder("surface");
        PreviewLanguage language = new PreviewLanguage(options.getString("locale", "en-US"));
        keyboard = new Keyboard(language, !options.containsKey("flow"));
        statusHeight = options.getInt("statusHeight");
        handleHeight = options.getInt("handleHeight");
        paired = options.containsKey("peer");
        if (options.getBoolean("gestures") || paired || options.getBoolean("notifications"))
            shell = new PhoneShell(language, options.getString("peer"), options.getString("peerTitle"));
        if (options.getBoolean("notifications"))
            shell.notifications(new NotificationShade(getTargetContext(), language));
        entryDigest = options.getString("entryDigest");
        LocalSearch.install(getTargetContext().getPackageName());
        share = new ShareSheet(language, options, handler);
        picker = new DocumentPicker(language, PickedFiles.install(getTargetContext(), options));
        if (options.getBoolean("webLinks")) web = new WebPanel(grant, language, panels, options.getBoolean("webNetwork"));
        ShareIntents.install(getTargetContext(), options, () -> current, handler, share, picker, web);
        if (options.containsKey("flow")) flow = new Flow(options.getString("flow"));
        if (options.containsKey("album")) LocalAlbum.install(getTargetContext(), options);
        if (options.containsKey("document")) LocalDocument.install(getTargetContext(), options);
        if (options.containsKey("inbox")) ShareInbox.install(getTargetContext(), options);
        if (options.containsKey("contacts"))
            LocalContacts.install(getTargetContext(), options.getParcelable("contacts",
                    android.content.pm.ProviderInfo.class), options.getInt("contactGrants"),
                    options.getString("vcard"), options.getBoolean("contactSearch"));
    }

    private Bundle launchOptions() {
        // Some application frameworks take over the Instrumentation
        // callbacks during Application.attach(). Read the original session
        // arguments from this process only, without changing the wrapper.
        try {
            Class<?> type = Class.forName("android.app.ActivityThread");
            Object thread = type.getMethod("currentActivityThread").invoke(null);
            java.lang.reflect.Field bound = type.getDeclaredField("mBoundApplication");
            bound.setAccessible(true);
            Object session = bound.get(thread);
            java.lang.reflect.Field args = session.getClass().getDeclaredField("instrumentationArgs");
            args.setAccessible(true);
            return (Bundle)args.get(session);
        } catch (ReflectiveOperationException error) {
            throw new IllegalStateException("Missing ActivityThread session", error);
        }
    }

    @Override public boolean onException(Object source, Throwable failure) {
        // Preserve the cause even when an app's crash handler terminates ART
        // before AndroidRuntime reports the failed lifecycle transaction.
        Log.e(TAG, "PREVIEW_EXCEPTION " + (source == null ? "unknown" : source.getClass().getName()), failure);
        return super.onException(source, failure);
    }

    private abstract static class ActivityObserver implements Application.ActivityLifecycleCallbacks {
        @Override public void onActivityCreated(Activity activity, Bundle state) {}
        @Override public void onActivityStarted(Activity activity) {}
        @Override public void onActivityResumed(Activity activity) {}
        @Override public void onActivityPaused(Activity activity) {}
        @Override public void onActivityStopped(Activity activity) {}
        @Override public void onActivitySaveInstanceState(Activity activity, Bundle state) {}
        @Override public void onActivityDestroyed(Activity activity) {}
    }

    private void installWindow(Activity activity) {
        if (grant == null) configure(launchOptions());
        if (entryDigest != null) {
            verifyEntry(activity, entryDigest);
            entryDigest = null;
        }
        panels.install(activity);
    }

    // Check what ActivityThread actually delivered, before application
    // code can replace the Intent. Never print the text or URI here.
    private static void verifyEntry(Activity activity, String expected) {
        android.content.Intent intent = activity.getIntent();
        String action = intent.getAction(), kind, value, mime = "";
        if (android.content.Intent.ACTION_VIEW.equals(action)) {
            kind = "view";
            value = intent.getDataString();
            if (intent.getType() != null) mime = intent.getType();
        } else if (android.content.Intent.ACTION_SEND.equals(action) && "text/plain".equals(intent.getType())) {
            kind = "send";
            value = intent.getStringExtra(android.content.Intent.EXTRA_TEXT);
        } else if (android.content.Intent.ACTION_SEARCH.equals(action)) {
            kind = "search";
            value = intent.getStringExtra(android.app.SearchManager.QUERY);
        } else {
            throw new IllegalStateException("Unexpected initial action");
        }
        if (value == null || !Flow.digest(kind + "\0" + mime + "\0" + value).equals(expected)
                || intent.getComponent() == null || !activity.getPackageName().equals(intent.getComponent().getPackageName())
                || intent.getFlags() != android.content.Intent.FLAG_ACTIVITY_NEW_TASK
                || intent.getClipData() != null || intent.getSelector() != null)
            throw new IllegalStateException("Initial Intent mismatch");
        Log.i(TAG, "PREVIEW_INTENT kind=" + kind + " component=" + intent.getComponent().getClassName()
                + " sha256=" + expected);
    }

    @Override public void onActivityPreResumed(Activity activity) {
        if (current == activity && window != null) {
            window.resumeClient(activity);
            return;
        }
        // Android has selected an existing instance. Match by identity
        // even when another window stopped more recently. The manager
        // alone chooses the resume token and the Activity order.
        java.util.Iterator<Stopped> history = parked.iterator();
        int depth = parked.size();
        while (history.hasNext()) {
            Stopped previous = history.next();
            depth--;
            if (previous.activity != activity) continue;
            if (previous != parked.peek()) {
                dropPrevious();
                history.remove();
                if (activity == rootActivity) {
                    rootActivity = parked.getLast().activity;
                    if (shell != null) shell.bind(rootActivity);
                }
                parked.push(previous);
                Log.i(TAG, "PREVIEW_WINDOW_MOVED depth=" + depth);
            }
            if (previous.window != null) previous.window.resumeClient(activity);
            break;
        }
    }

    @Override public void onActivityPostResumed(Activity activity) {
        // ActivityThread is responsible for the real resume transition.
        // The exclusive software display has no SurfaceFlinger window.
        activity.setVisible(false);
        if (activity.isFinishing()) return;
        if (rootActivity == null) {
            rootActivity = activity;
            if (shell != null) shell.bind(activity);
        }
        if (resumePending || parkedTask) {
            // IAppTask.moveToFront can resume a parked process without
            // a tap in the task switcher.
            resumePending = parking = parkedTask = false;
            handler.removeCallbacks(overview);
            shell.resumed();
            Log.i(TAG, "PREVIEW_OVERVIEW_RETURN");
        }
        if (current != null && current != activity)
            throw new IllegalStateException("Overlapping foreground activities");
        reusing = current == activity && window != null;
        // A configuration change or a second launch can stop this Activity
        // before the posted draw. Transfer ownership on resume so a stopped
        // window cannot be pushed twice or left behind after recreation.
        restoring = !reusing && !parked.isEmpty() && parked.peek().activity == activity;
        if (restoring) window = parked.pop().window;
        if (previousOwner != null && (previousOwner == activity || parked.isEmpty()
                || previousOwner != parked.peek().activity)) dropPrevious();
        current = activity;
        // Never reuse a child, Home or old task buffer for another resume.
        completeFrame = false;
        pendingInput = false;
        switching = needsActivation = true;
        handler.post(frame);
    }

    private void attach() throws Exception {
        Parcel data = Parcel.obtain(grant), reply = Parcel.obtain();
        try {
            data.writeInterfaceToken(ToastOverlay.GRANT);
            if (!grant.transact(1, data, reply, 0)) throw new RemoteException("Preview lookup");
            reply.readException();
            surface = reply.readStrongBinder();
            if (surface == null || reply.dataAvail() != 0) throw new RemoteException("Preview broker");
        } finally {
            data.recycle();
            reply.recycle();
        }
        data = Parcel.obtain(surface);
        reply = Parcel.obtain();
        try {
            data.writeInterfaceToken(SURFACE);
            if (!surface.transact(1, data, reply, 0)) throw new RemoteException("Surface setup");
            reply.readException();
            width = reply.readInt();
            height = reply.readInt();
            ParcelFileDescriptor file = reply.readTypedObject(ParcelFileDescriptor.CREATOR);
            if (file == null || width != 720 || height != 1600 || reply.dataAvail() != 0)
                throw new RemoteException("Invalid surface");
            storage = SharedMemory.fromFileDescriptor(file);
            if (storage.getSize() != width * height * 4) throw new RemoteException("Invalid buffer");
            buffer = storage.mapReadWrite();
            bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
            bitmap.setDensity(current.getResources().getDisplayMetrics().densityDpi);
            keyboard.attach(width, height);
            if (shell != null) shell.command(grant, PhoneShell.ATTACH_HOME);
            WindowInput.install(current.getSystemService(android.view.inputmethod.InputMethodManager.class));
        } finally {
            data.recycle();
            reply.recycle();
        }
    }

    private void activate() throws ReflectiveOperationException {
        if (reusing) {
            // A paused Activity that receives a new Intent keeps its original
            // hierarchy, including the editor selection and focused control.
            window.update(current.getWindow().getAttributes());
            window.focus(true);
            Log.i(TAG, "PREVIEW_TOP_RESTORED");
        } else if (restoring) {
            if (window == null) window = new SoftwareWindow(current, width, height);
            else {
                window.update(current.getWindow().getAttributes());
                window.focus(true);
            }
            Log.i(TAG, "PREVIEW_PARENT_RESTORED");
        } else {
            window = new SoftwareWindow(current, width, height);
            android.graphics.Insets expected = android.graphics.Insets.of(0, statusHeight, 0, handleHeight);
            if (!window.barInsets().equals(expected))
                throw new IllegalStateException("Unexpected software window insets " + window.barInsets() + " expected " + expected);
            Log.i(TAG, "PREVIEW_METRICS width=" + width + " height=" + height
                    + " density=320 insets=" + (statusHeight == 0 ? "0" : statusHeight + "," + handleHeight)
                    + " child=" + (current == rootActivity ? 0 : 1));
            // A trampoline can finish and replace the root before the first
            // frame. The display and its input client are already attached.
            if (current != rootActivity) {
                Log.i(TAG, "PREVIEW_CHILD_ATTACHED");
            } else if (rootAttached) {
                Log.i(TAG, "PREVIEW_ROOT_REPLACED");
            } else {
                rootAttached = true;
                Log.i(TAG, "PREVIEW_ATTACHED display=0 focus=1");
                Log.i(TAG, "PREVIEW_REGION timezone=" + java.util.TimeZone.getDefault().getID()
                        + " locale=" + current.getResources().getConfiguration().getLocales().get(0).toLanguageTag());
            }
        }
        panels.activate(current, window, width, height);
        if (web != null) web.resume(current);
    }

    void controls(View view, int x, int y) {
        x += view.getLeft();
        y += view.getTop();
        if ((view.isClickable() || view.onCheckIsTextEditor()) && view.getId() != View.NO_ID) {
            try {
                String name = view.getResources().getResourceEntryName(view.getId());
                Log.i(TAG, "PREVIEW_CONTROL id=" + name + " x=" + (x + view.getWidth()/2)
                        + " y=" + (y + view.getHeight()/2));
            } catch (Resources.NotFoundException ignored) { /* dynamically assigned ID */ }
        }
        if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup)view;
            for (int i = 0; i < group.getChildCount(); ++i) {
                View child = group.getChildAt(i);
                if (child.getVisibility() != View.VISIBLE) continue;
                // A popup's recycled rows often have no View ID. Use the
                // public MenuItem supplied by the visible ListView adapter.
                if (picker != null && picker.files != null && picker.files.editCopy
                        && group instanceof android.widget.ListView) {
                    android.widget.ListView list = (android.widget.ListView)group;
                    try {
                        Object value = list.getItemAtPosition(list.getFirstVisiblePosition()+i);
                        if (value instanceof android.view.MenuItem) {
                            android.view.MenuItem item = (android.view.MenuItem)value;
                            String id = child.getResources().getResourceEntryName(item.getItemId());
                            if (item.isVisible() && item.isEnabled() && id.matches("[A-Za-z0-9_]{1,80}"))
                                Log.i(TAG, "PREVIEW_MENU id=" + id + " x=" + (x - list.getScrollX()
                                        + child.getLeft() + child.getWidth()/2)
                                        + " y=" + (y - list.getScrollY() + child.getTop() + child.getHeight()/2));
                        }
                    } catch (RuntimeException unavailable) { /* No stable menu metadata */ }
                }
                controls(child, x - view.getScrollX(), y - view.getScrollY());
            }
        }
    }

    private boolean protectedWindow() {
        return (current.getWindow().getAttributes().flags
                & android.view.WindowManager.LayoutParams.FLAG_SECURE) != 0 || panels.hasSecurePanel();
    }

    private boolean previewAllowed(Activity owner, boolean previous) {
        if (grant == null || owner == null || owner.isFinishing() || owner.isDestroyed()
                || owner.isChangingConfigurations()
                || (owner.getWindow().getAttributes().flags
                    & android.view.WindowManager.LayoutParams.FLAG_SECURE) != 0) return false;
        Parcel data = Parcel.obtain(grant), reply = Parcel.obtain();
        try {
            data.writeInterfaceToken(ToastOverlay.GRANT);
            data.writeStrongBinder((IBinder) Activity.class.getMethod("getActivityToken").invoke(owner));
            data.writeBoolean(previous);
            if (!grant.transact(19, data, reply, 0)) return false;
            reply.readException();
            return reply.readBoolean() && reply.dataAvail() == 0;
        } catch (RemoteException | ReflectiveOperationException | RuntimeException unavailable) {
            return false;
        } finally {
            data.recycle();
            reply.recycle();
        }
    }

    private void dropPrevious() {
        if (previousFrame != null) previousFrame.recycle();
        previousFrame = null;
        previousOwner = null;
    }

    private void rememberPrevious(Activity owner) {
        dropPrevious();
        if (overlaidFrame || shell.previewObscured() || keyboard.visible() || toasts.visible()
                || cardPolicy() != Handset.REUSE_CARD || !previewAllowed(owner, false)) return;
        previousFrame = PhoneShell.previewImage(bitmap, 468, 1040);
        if (previousFrame != null) previousOwner = owner;
    }

    private Bitmap backPreview() {
        if (previousFrame == null || !shell.edgeMoving() || keyboard.visible()
                || panels.hasVisiblePanel() || protectedWindow()) return null;
        if (parked.isEmpty() || previousOwner != parked.peek().activity
                || !previewAllowed(previousOwner, true)) dropPrevious();
        return previousFrame;
    }

    private int cardPolicy() {
        return Handset.card(completeFrame, hiddenFrame || protectedWindow(), sheetInFrame || overlaidFrame,
                share.visible() || picker.visible());
    }

    // A Binder pause can reach this looper before the frame posted by the
    // share button. Only a fresh, complete app-only draw replaces that frame.
    private void snapshot(Activity owner, boolean home) {
        int decision = cardPolicy();
        if (decision == Handset.REPAINT_CARD) {
            try {
                boolean drawn = paintWindow(owner.getWindow().getDecorView(), false);
                decision = drawn ? cardPolicy() : 0;
            } catch (ReflectiveOperationException | RuntimeException failure) {
                // Previewing a card is optional. Do not fall back to the
                // preceding buffer, which may still contain the chooser.
                completeFrame = false;
                decision = 0;
            }
            Log.i(TAG, "PREVIEW_CARD_REFRESH visible=" + (decision == Handset.REUSE_CARD ? 1 : 0));
        }
        boolean allowed = decision == Handset.REUSE_CARD && previewAllowed(owner, false);
        shell.snapshot(owner, bitmap, !allowed, home);
        Log.i(TAG, "PREVIEW_CARD visible=" + (allowed ? 1 : 0));
    }

    private boolean paintWindow(View root, boolean includeShell) throws ReflectiveOperationException {
        completeFrame = false;
        keyboard.refresh(current, panels.keyboardWindow());
        int ime = keyboard.bottomInset(panels.keyboardWindow());
        window.keyboardInset(keyboard.visible(), ime, width, height);
        if (!window.prepare(width, height)) return false;
        hiddenFrame = protectedWindow();
        sheetInFrame = includeShell && (share.visible() || picker.visible());
        Canvas canvas = new Canvas(bitmap);
        canvas.drawColor(Color.WHITE);
        try {
            // Slide the foreground panel over the live app without
            // moving the complete task. Never retain a panel snapshot.
            boolean slide = includeShell && shell != null && shell.edgeMoving() && panels.webVisible();
            boolean dragging = includeShell && shell != null && !slide && shell.beginGesture(canvas, backPreview(), hiddenFrame);
            overlaidFrame = includeShell && shell != null && (dragging || slide || shell.shadeOpen());
            // Wait until insets and layout have run. Apps that already
            // moved the editor need no further translation.
            window.pan=keyboard.pan(window,ime);
            canvas.save();
            canvas.translate(0,-window.pan);
            root.draw(canvas);
            canvas.restore();
            if (!panels.draw(canvas, this, keyboard, ime, slide ? shell : null)) return false;
            keyboard.draw(canvas, current, panels.keyboardWindow());
            toasts.draw(canvas, width, height);
            if (includeShell && shell != null) {
                shell.appStatus(canvas, bitmap, statusHeight > 0 && !keyboard.visible() && !panels.hasVisiblePanel()
                        && (current.getWindow().getAttributes().flags & android.view.WindowManager.LayoutParams.FLAG_FULLSCREEN) == 0
                        && (root.getSystemUiVisibility() & View.SYSTEM_UI_FLAG_FULLSCREEN) == 0);
                if (dragging) shell.endGesture(canvas);
                shell.overlay(canvas, bitmap.getPixel(width / 2, height - 25));
            }
            if (includeShell) {
                sheetInFrame |= share.visible() || picker.visible();
                share.draw(canvas);
                picker.draw(canvas);
            }
            hiddenFrame |= protectedWindow();
            completeFrame = true;
            return true;
        } finally {
            canvas.setBitmap(null);
        }
    }

    private void draw(View root) throws RemoteException, ReflectiveOperationException {
        if (!paintWindow(root, true)) return;
        // Surface producers can wait for the first draw to start. During a
        // restore, defer publishing an empty layer but let draw callbacks run.
        if (switching && window.awaitingLayer() && SystemClock.uptimeMillis() < awaitLayerUntil) return;
        if (switching) controls(root, 0, 0);
        present(root);
        SoftwareWindow active = panels.keyboardWindow();
        if (active != null) active.input.presented(keyboard.visible());
    }

    private void present(View root) throws RemoteException {
        buffer.clear();
        bitmap.copyPixelsToBuffer(buffer);
        Parcel data = Parcel.obtain(surface), reply = Parcel.obtain();
        try {
            data.writeInterfaceToken(SURFACE);
            data.writeInt(++sequence);
            if (paired) {
                data.writeInt(root == null ? shell.peerPlacement() : 0);
                data.writeInt(shell.preferences());
            }
            if (!surface.transact(2, data, reply, 0)) throw new RemoteException("Present");
            reply.readException();
            if (reply.readInt() != sequence || reply.dataAvail() != 0)
                throw new RemoteException("Presentation acknowledgement");
            if (root == null) {
                Log.i(TAG, "PREVIEW_" + shell.frameName() + "_FRAME seq=" + sequence);
                return;
            }
            if (switching && sequence > 1) {
                String role = reusing ? "TOP" : restoring ? "PARENT" : "CHILD";
                Log.i(TAG, "PREVIEW_" + role + "_FRAME seq=" + sequence);
            }
            if (flow != null) flow.presented(root, sequence, panels.hasVisiblePanel());
            share.presented(sequence);
            picker.presented(sequence);
            panels.presented(sequence);
            toasts.presented(grant, sequence);
            boolean entering = switching && !reusing && !restoring && !current.isFinishing();
            switching = reusing = false;
            if (entering) enterComplete(current);
            if (sequence == 1) firstPresentation();
        } finally {
            reply.recycle();
            data.recycle();
        }
    }

    private void enterComplete(Activity owner) throws RemoteException {
        Parcel data = Parcel.obtain(grant), reply = Parcel.obtain();
        try {
            data.writeInterfaceToken(ToastOverlay.GRANT);
            data.writeStrongBinder((IBinder)Activity.class.getMethod("getActivityToken").invoke(owner));
            if (!grant.transact(21, data, reply, 0)) throw new RemoteException("Enter transition");
            reply.readException();
            if (reply.dataAvail()!=0) throw new RemoteException("Invalid enter acknowledgement");
        } catch (ReflectiveOperationException failure) {
            throw new IllegalStateException("Missing Activity token", failure);
        } finally {
            data.recycle();
            reply.recycle();
        }
    }

    private void firstPresentation() throws RemoteException {
        Parcel data = Parcel.obtain(grant), reply = Parcel.obtain();
        try {
            data.writeInterfaceToken(ToastOverlay.GRANT);
            if (!grant.transact(17, data, reply, 0)) throw new RemoteException("First presentation");
            reply.readException();
            if (reply.dataAvail() != 0) throw new RemoteException("Unexpected presentation reply");
        } finally {
            data.recycle();
            reply.recycle();
        }
    }

    private void overviewTick() {
        if (!parkedTask || resumePending) return;
        long start=SystemClock.uptimeMillis();
        try {
            if (parking) {
                if (!shell.command(grant, PhoneShell.STOPPED)) {
                    handler.postDelayed(overview, 32);
                    return;
                }
                parking = false;
                if (paired) {
                    taskCommand(shell.publishCard(buffer));
                    updatePeerIcon();
                }
                // Keep the last app frame on screen during a direct handoff.
                // The broker only accepts a switch after both tasks have stopped.
                if (!switchWhenStopped) drawOverview();
                if (paired) taskCommand(6);
                if (switchWhenStopped) {
                    switchWhenStopped = false;
                    if (taskCommand(5) == 1) Log.i(TAG, "PREVIEW_QUICK_SWITCH");
                    else drawOverview(); // The peer closed during the gesture.
                }
            }
            if ((input() || shell.clockChanged(true)) && !resumePending) drawOverview();
            if (!resumePending) {
                long elapsed=SystemClock.uptimeMillis()-start;
                handler.postDelayed(overview,shell.inMotion()?Math.max(1,16-elapsed):24);
            }
        } catch (Exception failure) {
            throw new IllegalStateException("Overview failed", failure);
        }
    }

    private void drawOverview() throws RemoteException {
        Canvas canvas = new Canvas(bitmap);
        try { shell.overview(canvas); }
        finally { canvas.setBitmap(null); }
        present(null);
    }

    private void updatePeerIcon() throws RemoteException {
        if (shell.hasPeer() && taskCommand(10) == 1) shell.peerIcon(buffer);
    }

    private int taskCommand(int code) throws RemoteException {
        Parcel data = Parcel.obtain(surface), reply = Parcel.obtain();
        try {
            data.writeInterfaceToken(SURFACE);
            if (!surface.transact(code, data, reply, 0)) throw new RemoteException("Task switch");
            reply.readException();
            int result = code == 5 || code >= 8 ? reply.readInt() : 0;
            if (reply.dataAvail() != 0) throw new RemoteException("Invalid task acknowledgement");
            return result;
        } finally {
            data.recycle();
            reply.recycle();
        }
    }

    private void animateResume() throws RemoteException {
        int code=shell.openingCommand();
        if (code==0) return;
        // The Activity is already stopped. Check its current policy in
        // addition to the decision made when taking its task snapshot.
        if (parked.isEmpty() || panels.hasSecurePanel() ||
                !previewAllowed(parked.peek().activity,false)) {
            shell.openingPublished();
            return;
        }
        // Peer compositing is exclusively owned by the paired broker.
        // If resources are tight, keep the live View transition instead.
        if (paired) return;
        if (code==12) {
            Canvas canvas = new Canvas(bitmap);
            try { shell.clearLaunchSlot(canvas); }
            finally { canvas.setBitmap(null); }
            buffer.clear();
            bitmap.copyPixelsToBuffer(buffer);
        }
        if (taskCommand(11)==1 && shell.publishCard(buffer)==8 && taskCommand(code)==1)
            shell.openingPublished();
    }

    private void unpark(boolean finish) throws RemoteException {
        if (!finish) animateResume();
        if (paired) taskCommand(7);
        shell.command(grant, PhoneShell.RESTORE_TASK);
        resumePending = true;
        finishOnResume = finish;
    }

    private void back() {
        if (shell != null && shell.back()) return;
        if (!keyboard.back() && !panels.back()) current.onBackPressed();
    }

    private void endPreview() throws RemoteException {
        Parcel data = Parcel.obtain(grant), reply = Parcel.obtain();
        try {
            data.writeInterfaceToken(ToastOverlay.GRANT);
            if (!grant.transact(16, data, reply, 0)) throw new RemoteException("Stop preview");
            reply.readException();
        } finally {
            data.recycle();
            reply.recycle();
        }
        current.finish();
        if (!current.isFinishing()) throw new RemoteException("Activity finish rejected");
    }

    private boolean input() throws RemoteException, ReflectiveOperationException {
        Parcel data = Parcel.obtain(surface), reply = Parcel.obtain();
        try {
            data.writeInterfaceToken(SURFACE);
            if (!surface.transact(3, data, reply, 0)) throw new RemoteException("Input");
            reply.readException();
            int action = reply.readInt();
            if (action == STOP) {
                if (parkedTask) {
                    unpark(true);
                    return false;
                }
                // Use Android's normal completion path. The Activity keeps its
                // window until its final onDestroy has returned.
                endPreview();
                return false;
            }
            if (action == -1) {
                if (shell != null) shell.idle();
                return false;
            }
            if (paired && action < -2) {
                if (action == -3) {
                    int preferences = reply.readInt();
                    if (preferences >= 4096) shell.preferences(preferences - 4096);
                    if (parkedTask) unpark(false);
                    return true;
                }
                if (action == -4) {
                    if (!parkedTask && !current.moveTaskToBack(true)) throw new RemoteException("Initial park");
                    return false;
                }
                shell.peerAvailable(action == -5);
                if (action == -5) updatePeerIcon();
                return parkedTask;
            }
            if (action == 3) {
                int scan = reply.readInt(), meta = reply.readInt(), value = reply.readInt();
                if (reply.dataAvail() != 0 || scan < 1 || scan > 127 || meta < 0 || meta > 7
                        || (value != 1 && value != 2)) throw new RemoteException("Invalid keyboard event");
                if (parkedTask) {
                    if (scan == 1 && value == 1 && !shell.parkedBack()) unpark(false);
                    else if (scan != 1) {
                        int result = shell.parkedKey(scan, meta, value == 2);
                        if (result == PhoneShell.RESUME) unpark(false);
                        else if (paired && result == PhoneShell.SWITCH) {
                            taskCommand(5);
                            return false;
                        }
                    }
                    return true;
                }
                if (picker.visible()) {
                    picker.key(scan, value == 2);
                    return true;
                }
                if (share.visible()) {
                    if (scan == 1 && value == 1) share.dismiss();
                    return true;
                }
                if (shell != null && shell.shadeOpen() && scan != 1) return true;
                if (scan == 1) {
                    // No predictive animation on the software display. Esc
                    // still reaches app overrides and the fragment back stack.
                    if (value == 1) back();
                } else {
                    if (flow != null) flow.key(current.getCurrentFocus());
                    keyboard.send(current, panels.keyboardWindow(), scan, meta, value == 2);
                }
                return true;
            }
            if (action < 0 || action > MotionEvent.ACTION_MOVE) throw new RemoteException("Input action");
            int x = reply.readInt(), y = reply.readInt();
            if (reply.dataAvail() != 0 || x < 0 || y < 0 || x >= width || y >= height)
                throw new RemoteException("Invalid pointer");
            if (picker.touch(action, x, y) || share.touch(action, x, y)) return true;
            if (shell != null) {
                int decision = shell.touch(parkedTask, action, x, y);
                if (decision == PhoneShell.PARK || decision == PhoneShell.HOME || decision == PhoneShell.QUICK_SWITCH) {
                    // Capture the app alone. The previous scanout may still
                    // include Control Center, its dimming or a drag indicator.
                    if (!paintWindow(current.getWindow().getDecorView(), false)) return true;
                    if (decision == PhoneShell.HOME) {
                        // Use the same ActivityClientController call an APK makes.
                        // Pre-pause picks up both shell and app-initiated requests.
                        if (!current.moveTaskToBack(true))
                            Log.w(TAG, "PREVIEW_HOME_DECLINED");
                    } else {
                        switchWhenStopped = decision == PhoneShell.QUICK_SWITCH;
                        snapshot(current, false);
                        parking = true;
                        shell.command(grant, PhoneShell.PARK_TASK);
                    }
                    return true;
                }
                if (paired && parkedTask && decision == PhoneShell.SWITCH) {
                    taskCommand(5);
                    return false;
                }
                if (decision == PhoneShell.RESUME || decision == PhoneShell.CLOSE) {
                    if (decision == PhoneShell.CLOSE) Log.i(TAG, "PREVIEW_OVERVIEW_CLOSE");
                    unpark(decision == PhoneShell.CLOSE);
                    return true;
                }
                if (decision == PhoneShell.BACK) {
                    Log.i(TAG, "PREVIEW_EDGE_BACK");
                    back();
                    return true;
                }
                if (decision == PhoneShell.CONSUME || parkedTask) return true;
                if (decision == PhoneShell.REPLAY) dispatchPointer(MotionEvent.ACTION_DOWN, shell.downX(), shell.downY());
            }
            return dispatchPointer(action, x, y);
        } finally {
            reply.recycle();
            data.recycle();
        }
    }

    private boolean dispatchPointer(int action, int x, int y) throws ReflectiveOperationException {
        if (flow != null && action != MotionEvent.ACTION_MOVE)
            flow.pointer(action == MotionEvent.ACTION_DOWN);
        if (keyboard.touch(action, x, y)) return true;
        long now = SystemClock.uptimeMillis();
        if (action == MotionEvent.ACTION_DOWN) {
            window.touchMode(true);
            downTime = now;
        }
        // The short obtain(x,y) overload describes an unknown tool even
        // after setSource(). Native pan/zoom and Compose need a real touch
        // stream with one stable pointer and a release at zero pressure.
        finger[0].id = 0;
        finger[0].toolType = MotionEvent.TOOL_TYPE_FINGER;
        MotionEvent.PointerCoords point = contact[0];
        point.clear();
        point.x = x;
        point.y = y;
        if (action != MotionEvent.ACTION_UP && action != MotionEvent.ACTION_CANCEL) {
            point.pressure = 1;
            point.size = .035f;
            point.touchMajor = point.toolMajor = 24;
            point.touchMinor = point.toolMinor = 18;
        }
        MotionEvent e = MotionEvent.obtain(downTime, now, action, 1, finger, contact,
                0, 0, 1f, 1f, 0, 0, InputDevice.SOURCE_TOUCHSCREEN, 0);
        try {
            if (!panels.touch(e)) {
                e.offsetLocation(0,window.pan);
                current.dispatchTouchEvent(e);
            }
        } finally {
            e.recycle();
        }
        return true;
    }

    private void tick() {
        if (current == null || current.isFinishing()) return;
        long start=SystemClock.uptimeMillis();
        try {
            if (surface == null) attach();
            if (needsActivation) {
                activate();
                // A stopped SurfaceView has to reconnect its producer.
                // Keep the last allowed transition frame during this
                // short handoff, without delaying a new Activity's enter.
                awaitLayerUntil = restoring ? SystemClock.uptimeMillis() + 800 : 0;
                needsActivation = false;
            }
            if (finishOnResume) {
                finishOnResume = false;
                endPreview();
                return;
            }
            if (parking || parkedTask) return;
            View root = current.getWindow().getDecorView();
            boolean editorChanged = keyboard.refresh(current, panels.keyboardWindow());
            if (!switching && !pendingInput && input()) {
                // Paired SEND already scheduled pause. Avoid a competing
                // presentation between the chooser and the receiving task.
                if (share.handingOff()) return;
                // Let View's main-thread click and invalidation callbacks
                // run before publishing the frame for this input packet.
                pendingInput = true;
                handler.post(frame);
                return;
            }
            if (current == null || current.isFinishing()) return;
            boolean overlayChanged = toasts.poll(grant);
            boolean panelChanged = panels.invalidated();
            if (switching || pendingInput || overlayChanged || panelChanged || editorChanged || share.changed() || picker.changed()
                    || (shell != null && shell.clockChanged(false)) || window.invalidated())
                draw(root);
            pendingInput = false;
            long elapsed=SystemClock.uptimeMillis()-start;
            handler.postDelayed(frame,shell!=null && shell.inMotion()?Math.max(1,16-elapsed):16);
        } catch (Exception error) {
            Log.e(TAG, "PREVIEW_EXCEPTION frame", error);
            throw new IllegalStateException("Software preview failed", error);
        }
    }

    private void releaseSurface() throws RemoteException {
        handler.removeCallbacks(frame);
        handler.removeCallbacks(overview);
        if (picker.files != null) picker.files.closeSession();
        if (shell != null) shell.reset();
        dropPrevious();
        current = null;
        toasts.clear();
        keyboard.close();
        if (window != null) {
            try {
                window.close();
                window = null;
                Log.i(TAG, "PREVIEW_DETACHED display=0");
            } catch (ReflectiveOperationException failure) {
                throw new IllegalStateException("Window detach failed", failure);
            }
        }
        if (buffer != null) SharedMemory.unmap(buffer);
        if (storage != null) storage.close();
        if (bitmap != null) bitmap.recycle();
        buffer = null;
        storage = null;
        bitmap = null;
        if (surface == null) return;
        Parcel data = Parcel.obtain(surface), reply = Parcel.obtain();
        try {
            data.writeInterfaceToken(SURFACE);
            data.writeInt(sequence);
            if (!surface.transact(4, data, reply, 0)) throw new RemoteException("Surface close");
            reply.readException();
            surface = null;
        } finally {
            reply.recycle();
            data.recycle();
        }
    }

    private void recreating(Activity activity) {
        Parcel data = Parcel.obtain(grant), reply = Parcel.obtain();
        try {
            data.writeInterfaceToken(ToastOverlay.GRANT);
            data.writeStrongBinder((IBinder) Activity.class.getMethod("getActivityToken").invoke(activity));
            if (!grant.transact(18, data, reply, 0)) throw new RemoteException("Window recreation");
            reply.readException();
        } catch (RemoteException | ReflectiveOperationException failure) {
            throw new IllegalStateException("Window recreation failed", failure);
        } finally {
            data.recycle();
            reply.recycle();
        }
    }

    @Override public void onActivityPostDestroyed(Activity activity) {
        if (activity == previousOwner) dropPrevious();
        if (web != null) web.destroy(activity);
        panels.destroy(activity);
        if (current != activity) {
            // CLEAR_TOP can destroy stopped windows without another resume.
            // Drop the exact window before the next ancestor regains focus.
            java.util.Iterator<Stopped> stack = parked.iterator();
            while (stack.hasNext()) {
                Stopped stopped = stack.next();
                if (stopped.activity != activity) continue;
                if (activity.isChangingConfigurations() && current == null && stopped == parked.peek())
                    recreating(activity);
                stack.remove();
                // A result callback may finish the stopped root before
                // another onResume. It still owns the display attachment.
                // A configuration relaunch destroys the old instance with
                // the same activity token. Keep the display session alive
                // until the finishing instance actually retires.
                if (current == null && activity == rootActivity && parked.isEmpty() && !retiring
                        && activity.isFinishing() && !activity.isChangingConfigurations()) {
                    window = stopped.window;
                    rootActivity = null;
                    try {
                        releaseSurface();
                    } catch (RemoteException error) {
                        throw new IllegalStateException("Stopped root detach failed", error);
                    }
                    Log.i(TAG, "PREVIEW_DESTROYED");
                    return;
                }
                try {
                    if (stopped.window != null) stopped.window.close();
                } catch (ReflectiveOperationException error) {
                    throw new IllegalStateException("Stopped window detach failed", error);
                }
                if (activity == rootActivity) rootActivity = null;
                Log.i(TAG, "PREVIEW_STOPPED_REMOVED depth=" + parked.size());
                break;
            }
            return;
        }
        if (retiring || activity != rootActivity || activity.isChangingConfigurations()) {
            try {
                if (window != null) window.close();
            } catch (ReflectiveOperationException error) {
                throw new IllegalStateException("Child detach failed", error);
            }
            if (activity == rootActivity) rootActivity = null;
            current = null;
            window = null;
            Log.i(TAG, retiring ? "PREVIEW_RETIRED" : "PREVIEW_CHILD_DESTROYED");
            retiring = false;
            return;
        }
        if (!parked.isEmpty()) throw new IllegalStateException("Root destroyed with stopped ancestors");
        Log.i(TAG, "PREVIEW_DESTROYED");
        try {
            releaseSurface();
        } catch (RemoteException error) {
            throw new IllegalStateException("Software preview close failed", error);
        }
    }
    @Override public void onActivityPrePaused(Activity activity) {
        // Intent dispatchers can finish before the posted draw acquires a
        // display. The grant already knows which Activity owns the handoff.
        if (current == activity && activity.isFinishing() && grant != null) {
            Parcel data = Parcel.obtain(grant), reply = Parcel.obtain();
            try {
                data.writeInterfaceToken(ToastOverlay.GRANT);
                if (!grant.transact(15, data, reply, 0)) throw new RemoteException("Activity handoff");
                reply.readException();
                retiring = reply.readBoolean();
                if (reply.dataAvail() != 0) throw new RemoteException("Invalid Activity state");
            } catch (RemoteException failure) {
                throw new IllegalStateException("Unable to identify retiring Activity", failure);
            } finally {
                data.recycle();
                reply.recycle();
            }
        }
        if (shell == null || parking || parkedTask || activity != current || activity.isFinishing()
                || surface == null || window == null) return;
        try {
            // A normal child launch / singleTop delivery also pauses the top.
            // Only the manager knows if this pause is a move to the background.
            if (shell.command(grant, PhoneShell.APP_PARKING)) {
                snapshot(activity, true);
                parking = true;
                Log.i(TAG, "PREVIEW_HOME_PARK");
            } else {
                rememberPrevious(activity);
            }
        } catch (RemoteException error) {
            throw new IllegalStateException("Home request failed", error);
        }
    }
    @Override public void onActivityPaused(Activity activity) {
        try {
            keyboard.close();
            if (window != null) window.keyboardInset(false, 0, width, height);
            share.pause(activity);
            picker.pause(activity);
            if (web != null) web.pause(activity);
            panels.pause(activity);
        } catch (ReflectiveOperationException error) {
            throw new IllegalStateException("Panel pause failed", error);
        }
        handler.removeCallbacks(frame);
    }
    @Override public void onActivityPostPaused(Activity activity) {
        if (current != activity) return;
        if (activity.isFinishing()) {
            Log.i(TAG, retiring ? "PREVIEW_RETIRING_PAUSED" : activity == rootActivity ? "PREVIEW_PAUSED" : "PREVIEW_CHILD_PAUSED");
        } else {
            try {
                if (window != null) window.focus(false);
            } catch (ReflectiveOperationException error) {
                throw new IllegalStateException("Parent focus loss failed", error);
            }
            Log.i(TAG, "PREVIEW_PARENT_PAUSED");
        }
    }
    @Override public void onActivityPostStopped(Activity activity) {
        if (current != activity) return;
        if (activity.isFinishing()) {
            Log.i(TAG, retiring ? "PREVIEW_RETIRING_STOPPED" : activity == rootActivity ? "PREVIEW_STOPPED" : "PREVIEW_CHILD_STOPPED");
        } else {
            // A startup visit may cover the caller before its first draw.
            parked.push(new Stopped(activity, window));
            window = null;
            current = null;
            Log.i(TAG, "PREVIEW_PARENT_STOPPED");
            if (parking) {
                parkedTask = true;
                handler.post(overview);
            }
        }
    }
    @Override public void onActivityDestroyed(Activity activity) {}
    @Override public void onActivityCreated(Activity activity, Bundle state) {}
    @Override public void onActivityStarted(Activity activity) {}
    @Override public void onActivityResumed(Activity activity) {}
    @Override public void onActivityStopped(Activity activity) {}
    @Override public void onActivitySaveInstanceState(Activity activity, Bundle state) {}
}
