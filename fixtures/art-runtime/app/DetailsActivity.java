package org.bndroid.counter;

import android.app.Activity;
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
        setContentView(R.layout.details);
        try (DataInputStream input = new DataInputStream(openFileInput("count"))) {
            int value = input.readInt();
            ((TextView)findViewById(R.id.current)).setText(getString(R.string.value, value));
            Log.i("bndroid-counter", "COUNTER_DETAILS_OPEN count=" + value);
        } catch (IOException error) {
            throw new IllegalStateException("Could not open saved count", error);
        }
        findViewById(R.id.back).setOnClickListener(v -> finish());
    }
}
