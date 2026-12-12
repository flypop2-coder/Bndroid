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
    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        if (!getComponentName().equals(getIntent().getComponent()) || getIntent().getAction() != null
                || isTaskRoot() || getTaskId() < 0)
            throw new IllegalStateException("Unexpected task identity");
        Intent request = getIntent();
        long session = request.getLongExtra("session", -1);
        String title = request.getStringExtra("title");
        if (!getPackageName().equals(getCallingPackage())
                || !new ComponentName(this, MainActivity.class).equals(getCallingActivity())
                || session <= 0 || !request.getBooleanExtra("canEdit", false)
                || !getString(R.string.heading).equals(title))
            throw new IllegalStateException("Unexpected task caller or extras");
        setContentView(R.layout.details);
        ((TextView)findViewById(R.id.heading)).setText(title);
        try (DataInputStream input = new DataInputStream(openFileInput("count"))) {
            int value = input.readInt();
            if (request.getIntExtra("count", ~value) != value)
                throw new IllegalStateException("Intent and stored count differ");
            findViewById(R.id.apply).setOnClickListener(v -> {
                setResult(RESULT_OK, new Intent().putExtra("updated", CounterMath.next(value))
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
}
