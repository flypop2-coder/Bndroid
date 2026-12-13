package org.bndroid.counter;

import android.app.Activity;
import android.content.ComponentName;
import android.content.Intent;
import android.os.Bundle;
import android.util.Log;
import android.widget.TextView;

import java.io.DataInputStream;
import java.io.IOException;

/** An internal page launched by an ordinary explicit Android Intent. */
public final class DetailsActivity extends Activity {
    static final String ACTION = "org.bndroid.counter.DETAILS";
    private static final int PICK_STEP = 71;
    private int step = 1;
    private long session;
    private boolean selecting, returned;

    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        if (!getComponentName().equals(getIntent().getComponent()) || getIntent().getAction() != null
                || isTaskRoot() || getTaskId() < 0)
            throw new IllegalStateException("Unexpected task identity");
        Intent request = getIntent();
        session = request.getLongExtra("session", -1);
        String title = request.getStringExtra("title");
        if (!getPackageName().equals(getCallingPackage())
                || !new ComponentName(this, CounterActivity.class).equals(getCallingActivity())
                || session <= 0 || !request.getBooleanExtra("canEdit", false)
                || !getString(R.string.heading).equals(title))
            throw new IllegalStateException("Unexpected task caller or extras");
        setContentView(R.layout.details);
        ((TextView)findViewById(R.id.heading)).setText(title);
        try (DataInputStream input = new DataInputStream(openFileInput("count"))) {
            int value = input.readInt();
            if (request.getIntExtra("count", ~value) != value)
                throw new IllegalStateException("Intent and stored count differ");
            findViewById(R.id.steps).setOnClickListener(v -> {
                if (selecting) return;
                selecting = true;
                Intent pick = step == 1 ? new Intent(StepActivity.ACTION).setPackage(getPackageName())
                        : new Intent(this, StepActivity.class);
                startActivityForResult(pick.putExtra("routed", step == 1).putExtra("count", value)
                        .putExtra("session", session), PICK_STEP);
            });
            findViewById(R.id.apply).setOnClickListener(v -> {
                setResult(RESULT_OK, new Intent().putExtra("updated", StepActivity.add(value, step))
                        .putExtra("step", step)
                        .putExtra("title", title).putExtra("session", session));
                finish();
            });
            ((TextView)findViewById(R.id.current)).setText(getString(R.string.value, value));
            Log.i("bndroid-counter", "COUNTER_DETAILS_OPEN count=" + value);
        } catch (IOException error) {
            throw new IllegalStateException("Could not open saved count", error);
        }
        findViewById(R.id.back).setOnClickListener(v -> finish());
    }

    @Override protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request != PICK_STEP || !selecting || returned)
            throw new IllegalStateException("Unexpected step callback");
        if (result == RESULT_OK) {
            int chosen = data == null ? 0 : data.getIntExtra("step", 0);
            if (!StepActivity.valid(chosen) || data.getLongExtra("session", -1) != session)
                throw new IllegalStateException("Invalid step result");
            step = chosen;
            ((TextView)findViewById(R.id.apply)).setText(step == 1
                    ? getString(R.string.apply) : getString(R.string.apply_step, step));
        } else if (result != RESULT_CANCELED || data != null) {
            throw new IllegalStateException("Invalid step cancellation");
        }
        returned = true;
        Log.i("bndroid-counter", "COUNTER_STEP_RESULT request=" + request + " result=" + result + " step=" + step);
    }

    @Override protected void onResume() {
        super.onResume();
        if (!selecting) return;
        if (!returned || isTaskRoot() || !new ComponentName(this, CounterActivity.class).equals(getCallingActivity()))
            throw new IllegalStateException("Wrong parent after step selection");
        selecting = returned = false;
        Log.i("bndroid-counter", "COUNTER_DETAILS_RESUMED step=" + step);
    }
}
