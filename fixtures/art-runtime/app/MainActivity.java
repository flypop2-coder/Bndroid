package org.bndroid.counter;

import android.app.Activity;
import android.os.Bundle;
import android.util.Log;
import android.widget.TextView;

public final class MainActivity extends Activity {
    private int count;
    private TextView label;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        setContentView(R.layout.main);
        label = findViewById(R.id.count);
        count = state == null ? 0 : state.getInt("count");
        findViewById(R.id.increment).setOnClickListener(v -> show(CounterMath.next(count)));
        findViewById(R.id.reset).setOnClickListener(v -> show(0));
        show(count);
    }

    @Override protected void onStart() {
        super.onStart();
        if (label == null || !label.getText().toString().equals(getString(R.string.value, count)))
            throw new IllegalStateException("Missing counter view");
        Log.i("bndroid-counter", "COUNTER_ACTIVITY_OK package=" + getPackageName()
                + " pid=" + android.os.Process.myPid() + " layout=1 started=1");
    }

    private void show(int value) {
        count = value;
        label.setText(getString(R.string.value, count));
        Log.i("bndroid-counter", "Displayed count=" + count);
    }

    @Override protected void onSaveInstanceState(Bundle state) {
        state.putInt("count", count);
        super.onSaveInstanceState(state);
    }
}
