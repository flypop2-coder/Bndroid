package org.bndroid.counter;

import android.app.Activity;
import android.os.Bundle;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;
import android.content.ActivityNotFoundException;
import android.content.ComponentName;
import android.content.pm.PackageManager;
import android.util.Log;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup.LayoutParams;
import android.view.WindowManager;
import android.widget.PopupWindow;
import android.widget.TextView;

import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.FileNotFoundException;
import java.io.IOException;

public class MainActivity extends Activity {
    private int count;
    private boolean visiting, received;
    private boolean permissionPending, requesting;
    private int request = 41;
    private long session;
    private TextView label, clipStatus;
    private ClipboardManager clipboard;
    private final ClipboardManager.OnPrimaryClipChangedListener clipListener = () -> {
        if (clipStatus != null && !isFinishing()) {
            Log.i("bndroid-counter", "COUNTER_CLIP_CHANGED");
        }
    };
    private WatchCheck watch; // FileObserver holds only a weak reference.

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        // A routing Activity may finish before ever receiving a window.
        // The application-only profile has no screen or navigation service.
        if (getClass() == MainActivity.class && getPackageManager().hasSystemFeature(PackageManager.FEATURE_TOUCHSCREEN)) {
            Intent source = getIntent().putExtra("forwarded", true);
            startActivity(new Intent(this, CounterActivity.class)
                    .putExtra("original", source).putExtra("self", true));
            finish();
            if (!isFinishing()) throw new IllegalStateException("Launcher finish rejected");
            return;
        }
        if (shouldShowRequestPermissionRationale(android.Manifest.permission.CAMERA))
            throw new IllegalStateException("Unexpected previous permission decision");
        setContentView(R.layout.main);
        label = findViewById(R.id.count);
        clipStatus = findViewById(R.id.clip_status);
        clipboard = getSystemService(ClipboardManager.class);
        clipboard.addPrimaryClipChangedListener(clipListener);
        findViewById(R.id.copy_count).setOnClickListener(v -> copyCount());
        findViewById(R.id.share_count).setOnClickListener(v -> {
            Intent send = new Intent(Intent.ACTION_SEND).setType("text/plain")
                    .putExtra(Intent.EXTRA_TEXT, Integer.toString(count));
            startActivity(Intent.createChooser(send, getString(R.string.share_count)));
        });
        findViewById(R.id.share_card).setOnClickListener(v -> {
            android.net.Uri uri = CountCard.uri(count);
            Intent send = new Intent(Intent.ACTION_SEND).setType("image/png")
                    .putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            send.setClipData(ClipData.newRawUri(getString(R.string.share_card), uri));
            startActivity(Intent.createChooser(send, getString(R.string.share_card)));
        });
        findViewById(R.id.paste_count).setOnClickListener(v -> pasteCount());
        count = state == null ? readCount() : state.getInt("count");
        for (int id : new int[] {R.id.increment, R.id.reset, R.id.details}) {
            findViewById(id).setOnFocusChangeListener((view, active) -> {
                if (active && !view.isInTouchMode())
                    Log.i("bndroid-counter", "COUNTER_FOCUS " + getResources().getResourceEntryName(id));
            });
        }
        findViewById(R.id.increment).setOnClickListener(v -> show(CounterMath.next(count)));
        findViewById(R.id.reset).setOnClickListener(this::reset);
        findViewById(R.id.details).setOnClickListener(v -> openDetails());
        show(count);
        watch = WatchCheck.start(this);
        ProfileCheck.verify(this);
        DeviceCheck.verify(this);
        PipeCheck.start();
        LoopbackCheck.start();
        BroadcastCheck.start(this);
        ContentCheck.start(this);
        PowerCheck.verify(this);
        AlarmCheck.start(this);
        CountService.verify(this);
    }

    private void copyCount() {
        try {
            clipboard.setPrimaryClip(ClipData.newPlainText(getString(R.string.label), Integer.toString(count)));
            clipStatus.setText(R.string.clip_copied);
            Log.i("bndroid-counter", "COUNTER_CLIP_COPIED");
        } catch (SecurityException | IllegalStateException error) {
            clipStatus.setText(R.string.clip_failed);
        }
    }

    private void pasteCount() {
        ClipData clip;
        try {
            clip = clipboard.getPrimaryClip();
        } catch (SecurityException | IllegalStateException error) {
            clipStatus.setText(R.string.clip_failed);
            return;
        }
        CharSequence value = clip != null && clip.getItemCount() == 1 ? clip.getItemAt(0).getText() : null;
        String text = value == null ? "" : value.toString().trim();
        if (!text.matches("[0-9]{1,4}")) {
            clipStatus.setText(R.string.clip_number);
            return;
        }
        show(Integer.parseInt(text));
        clipStatus.setText(R.string.clip_pasted);
        Log.i("bndroid-counter", "COUNTER_CLIP_PASTED");
    }

    @Override protected void onDestroy() {
        if (clipboard != null) clipboard.removePrimaryClipChangedListener(clipListener);
        if (getClass() == MainActivity.class && isFinishing() && label == null)
            Log.i("bndroid-counter", "COUNTER_ENTRY_DESTROYED");
        super.onDestroy();
    }

    @Override public void onRequestPermissionsResult(int code, String[] permissions, int[] grants) {
        super.onRequestPermissionsResult(code, permissions, grants);
        if (code != 19 || !permissionPending || requesting || permissions.length != 1
                || !android.Manifest.permission.CAMERA.equals(permissions[0])
                || grants.length != 1 || grants[0] != PackageManager.PERMISSION_DENIED
                || checkSelfPermission(permissions[0]) != PackageManager.PERMISSION_DENIED
                || shouldShowRequestPermissionRationale(permissions[0]))
            throw new IllegalStateException("Unexpected permission callback");
        permissionPending = false;
        Log.i("bndroid-counter", "COUNTER_PERMISSION_RESULT request=19 denied=1 async=1");
    }

    private void openDetails() {
        try {
            if (getPackageManager().getActivityInfo(new ComponentName(this, DetailsActivity.class), 0).exported)
                throw new IllegalStateException("Expected an internal Activity");
        } catch (PackageManager.NameNotFoundException error) {
            throw new IllegalStateException("Missing task metadata", error);
        }
        if (request == 41) {
            for (Intent bad : new Intent[] {
                    new Intent().setClassName(this, getPackageName() + ".AbsentActivity"),
                    new Intent().setClassName("org.example.absent", "org.example.absent.AbsentActivity"),
                    new Intent(this, DetailsActivity.class).putExtra("nested", new Bundle()),
                    new Intent(this, DetailsActivity.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                    new Intent(StepActivity.ACTION),
                    new Intent(StepActivity.ACTION).setPackage(getPackageName() + ".other"),
                    new Intent(getPackageName() + ".AMBIGUOUS").setPackage(getPackageName()),
                    new Intent(getPackageName() + ".NO_DEFAULT").setPackage(getPackageName()),
                    new Intent(StepActivity.ACTION).setPackage(getPackageName()).putExtra("nested", new Bundle()),
                    new Intent(StepActivity.ACTION).setPackage(getPackageName())
                            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)}) {
                try {
                    startActivity(bad);
                    throw new IllegalStateException("Invalid navigation unexpectedly succeeded");
                } catch (ActivityNotFoundException expected) {
                    // Invalid destinations and data must leave the root interactive.
                }
            }
            Log.i("bndroid-counter", "COUNTER_TARGETS_CHECKED");
        }
        visiting = true;
        received = false;
        session = android.os.SystemClock.elapsedRealtimeNanos();
        Intent details = new Intent(this, DetailsActivity.class)
                .putExtra("count", count).putExtra("session", session)
                .putExtra("title", getString(R.string.heading)).putExtra("canEdit", true);
        startActivityForResult(details, ++request);
    }

    @Override protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (!visiting || received || request != requestCode)
            throw new IllegalStateException("Stale Activity result");
        if (resultCode == RESULT_OK) {
            int step = data == null ? 0 : data.getIntExtra("step", 0);
            if (!StepActivity.valid(step) || data.getLongExtra("session", -1) != session
                    || data.getIntExtra("updated", count) != StepActivity.add(count, step)
                    || !getString(R.string.heading).equals(data.getStringExtra("title")))
                throw new IllegalStateException("Invalid Activity result");
            show(data.getIntExtra("updated", count));
        } else if (resultCode != RESULT_CANCELED || data != null) {
            throw new IllegalStateException("Invalid cancellation");
        }
        received = true;
        Log.i("bndroid-counter", "COUNTER_RESULT request=" + requestCode
                + " result=" + resultCode + " count=" + count);
    }

    @Override protected void onResume() {
        super.onResume();
        if (isFinishing()) return;
        if (request == 41 && !permissionPending) {
            permissionPending = true;
            requesting = true;
            requestPermissions(new String[] {android.Manifest.permission.CAMERA}, 19);
            requesting = false;
        }
        if (visiting) {
            if (!received || count != readCount()) throw new IllegalStateException("Parent state lost");
            visiting = false;
            Log.i("bndroid-counter", "COUNTER_PARENT_RESUMED count=" + count);
        }
    }

    @Override protected void onStart() {
        super.onStart();
        if (isFinishing()) return;
        if (label == null || !label.getText().toString().equals(getString(R.string.value, count)))
            throw new IllegalStateException("Missing counter view");
        if (!visiting) Log.i("bndroid-counter", "COUNTER_ACTIVITY_OK package=" + getPackageName()
                + " pid=" + android.os.Process.myPid() + " layout=1 started=1");
    }

    private int readCount() {
        try (DataInputStream in = new DataInputStream(openFileInput("count"))) {
            return in.readInt();
        } catch (FileNotFoundException firstLaunch) {
            return 0;
        } catch (IOException error) {
            throw new IllegalStateException("Could not read count", error);
        }
    }

    private void reset(View anchor) {
        if (count <= 1) {
            show(0);
            return;
        }
        View content = getLayoutInflater().inflate(R.layout.reset, null, false);
        PopupWindow panel = new PopupWindow(content, Math.min(anchor.getWidth(),
                Math.round(280 * getResources().getDisplayMetrics().density)), LayoutParams.WRAP_CONTENT, true);
        TextView prompt = content.findViewById(R.id.prompt);
        prompt.setText(getString(R.string.reset_prompt, count));
        content.findViewById(R.id.keep_count).setOnClickListener(v -> panel.dismiss());
        content.findViewById(R.id.confirm_reset).setOnClickListener(v -> {
            if (!content.isAttachedToWindow() || !content.hasWindowFocus() || !panel.isShowing())
                throw new IllegalStateException("Reset requires the foreground confirmation");
            panel.dismiss();
            show(0);
        });
        panel.setOnDismissListener(() -> Log.i("bndroid-counter", "COUNTER_RESET_DISMISSED count=" + count));
        panel.setOutsideTouchable(true);
        panel.showAtLocation(anchor, Gravity.CENTER, 0, 0);
        View window = content.getRootView();
        WindowManager.LayoutParams attributes = (WindowManager.LayoutParams)window.getLayoutParams();
        attributes.flags |= WindowManager.LayoutParams.FLAG_DIM_BEHIND;
        attributes.dimAmount = 0.5f;
        getWindowManager().updateViewLayout(window, attributes);
        Log.i("bndroid-counter", "COUNTER_RESET_PROMPT count=" + count);
    }

    private void show(int value) {
        try (DataOutputStream out = new DataOutputStream(openFileOutput("count", MODE_PRIVATE))) {
            out.writeInt(value);
        } catch (IOException error) {
            throw new IllegalStateException("Could not save count", error);
        }
        count = readCount();
        if (count != value) throw new IllegalStateException("Incorrect saved count");
        clipStatus.setText("");
        label.setText(getString(R.string.value, count));
        Log.i("bndroid-counter", "Displayed count=" + count);
    }

    @Override protected void onSaveInstanceState(Bundle state) {
        state.putInt("count", count);
        super.onSaveInstanceState(state);
    }
}
