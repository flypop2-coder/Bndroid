package org.bndroid.counter;

import android.app.Activity;
import android.content.ComponentName;
import android.content.Intent;
import android.os.Bundle;
import android.util.Log;
import android.widget.TextView;

/** Preview an adjustment. Only the caller can commit it to the Counter. */
public final class StepActivity extends Activity {
    static final String ACTION = "org.bndroid.counter.PICK_STEP";

    private long session;
    private int count, task, changes;
    private boolean large, pending, paused;
    private TextView range;

    static boolean valid(int step) {
        return step == 1 || step == 5 || step == 10 || step == 20 || step == 50 || step == 100;
    }

    static int add(int count, int step) {
        if (!valid(step)) throw new IllegalArgumentException("Invalid step");
        for (int i = 0; i < step; ++i) count = CounterMath.next(count);
        return count;
    }

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        Intent intent = getIntent();
        session = intent.getLongExtra("session", -1);
        if (isTaskRoot() || getTaskId() < 0 || !getComponentName().equals(intent.getComponent())
                || !getPackageName().equals(getCallingPackage())
                || !new ComponentName(this, DetailsActivity.class).equals(getCallingActivity())
                || !intent.hasExtra("count") || session <= 0)
            throw new IllegalStateException("Invalid step request");
        boolean routed = intent.getBooleanExtra("routed", false);
        if (!intent.hasExtra("routed") || intent.getFlags() != 0 || intent.getData() != null
                || (routed ? !ACTION.equals(intent.getAction()) || !getPackageName().equals(intent.getPackage())
                        : intent.getAction() != null || intent.getPackage() != null))
            throw new IllegalStateException("Wrong Activity route");
        Log.i("bndroid-counter", "COUNTER_ROUTE_DELIVERED action=" + (routed ? 1 : 0));
        count = intent.getIntExtra("count", 0);
        task = getTaskId();
        setContentView(R.layout.steps);
        findViewById(R.id.time).addOnAttachStateChangeListener(new android.view.View.OnAttachStateChangeListener() {
            @Override public void onViewAttachedToWindow(android.view.View view) {
                view.addOnLayoutChangeListener(new android.view.View.OnLayoutChangeListener() {
                    @Override public void onLayoutChange(android.view.View clock, int l, int t, int r, int b,
                            int oldL, int oldT, int oldR, int oldB) {
                        clock.removeOnLayoutChangeListener(this);
                        if (r <= l || b <= t || !((TextView)clock).getText().toString()
                                .matches("(?:[01][0-9]|2[0-3]):[0-5][0-9]"))
                            throw new IllegalStateException("Missing TextClock time");
                        Log.i("bndroid-counter", "COUNTER_CLOCK_ATTACHED");
                    }
                });
            }
            @Override public void onViewDetachedFromWindow(android.view.View view) {
                Log.i("bndroid-counter", "COUNTER_CLOCK_DETACHED");
            }
        });
        range = findViewById(R.id.range);
        range.setOnClickListener(v -> {
            if (pending) return;
            pending = true;
            // Enter the large range via the manifest. Use an explicit
            // SINGLE_TOP flag to return to the small range.
            Intent change = new Intent(this, StepActivity.class)
                    .putExtra("session", session).putExtra("large", !large);
            if (large) change.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP);
            startActivity(change);
        });
        render();
        findViewById(R.id.cancel).setOnClickListener(v -> finish());
        Log.i("bndroid-counter", "COUNTER_STEP_OPEN count=" + count + " caller=details");
    }

    @Override protected void onPause() {
        super.onPause();
        paused = true;
    }

    @Override protected void onNewIntent(Intent change) {
        super.onNewIntent(change);
        if (!pending || !paused || !change.hasExtra("large") || change.getBooleanExtra("large", large) == large
                || !getComponentName().equals(change.getComponent()) || change.getAction() != null
                || change.getFlags() != (large ? Intent.FLAG_ACTIVITY_SINGLE_TOP : 0)
                || change.getLongExtra("session", -1) != session || getTaskId() != task
                || !getPackageName().equals(getCallingPackage())
                || !new ComponentName(this, DetailsActivity.class).equals(getCallingActivity())
                || !getIntent().hasExtra("count") || range != findViewById(R.id.range)
                || !range.isAttachedToWindow())
            throw new IllegalStateException("Lost step selection state");
        large = !large;
        pending = false;
        ++changes;
        render();
        Log.i("bndroid-counter", "COUNTER_RANGE_CHANGED revision=" + changes + " large=" + (large ? 1 : 0));
    }

    @Override protected void onResume() {
        super.onResume();
        if (pending) throw new IllegalStateException("Missing Intent before resume");
        paused = false;
        if (changes > 0) Log.i("bndroid-counter", "COUNTER_RANGE_RESUMED revision=" + changes);
    }

    private void render() {
        bind(R.id.one, large ? 20 : 1);
        bind(R.id.five, large ? 50 : 5);
        bind(R.id.ten, large ? 100 : 10);
        range.setText(large ? R.string.small_steps : R.string.large_steps);
    }

    private void bind(int id, int step) {
        TextView choice = findViewById(id);
        choice.setText(getString(R.string.preview, step, add(count, step)));
        choice.setOnClickListener(v -> {
            setResult(RESULT_OK, new Intent().putExtra("step", step).putExtra("session", session));
            finish();
        });
    }
}
