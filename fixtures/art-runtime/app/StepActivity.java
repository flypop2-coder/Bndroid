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

    static boolean valid(int step) {
        return step == 1 || step == 5 || step == 10;
    }

    static int add(int count, int step) {
        if (!valid(step)) throw new IllegalArgumentException("Invalid step");
        for (int i = 0; i < step; ++i) count = CounterMath.next(count);
        return count;
    }

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        Intent intent = getIntent();
        long session = intent.getLongExtra("session", -1);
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
        int count = intent.getIntExtra("count", 0);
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
        bind(R.id.one, 1, count, session);
        bind(R.id.five, 5, count, session);
        bind(R.id.ten, 10, count, session);
        findViewById(R.id.cancel).setOnClickListener(v -> finish());
        Log.i("bndroid-counter", "COUNTER_STEP_OPEN count=" + count + " caller=details");
    }

    private void bind(int id, int step, int count, long session) {
        TextView choice = findViewById(id);
        choice.setText(getString(R.string.preview, step, add(count, step)));
        choice.setOnClickListener(v -> {
            setResult(RESULT_OK, new Intent().putExtra("step", step).putExtra("session", session));
            finish();
        });
    }
}
