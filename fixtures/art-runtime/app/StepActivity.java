package org.bndroid.counter;

import android.app.Activity;
import android.content.ComponentName;
import android.content.Intent;
import android.os.Bundle;
import android.util.Log;
import android.widget.TextView;

/** Preview an adjustment. Only the caller can commit it to the Counter. */
public final class StepActivity extends Activity {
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
        int count = intent.getIntExtra("count", 0);
        setContentView(R.layout.steps);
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
