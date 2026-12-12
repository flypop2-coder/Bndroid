package org.bndroid.counter;

import android.app.Activity;
import android.os.Bundle;
import android.content.Intent;
import android.content.ActivityNotFoundException;
import android.content.ComponentName;
import android.content.pm.PackageManager;
import android.util.Log;
import android.widget.TextView;

import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.FileNotFoundException;
import java.io.IOException;

public final class MainActivity extends Activity {
    private int count;
    private boolean visiting;
    private TextView label;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        setContentView(R.layout.main);
        label = findViewById(R.id.count);
        count = state == null ? readCount() : state.getInt("count");
        findViewById(R.id.increment).setOnClickListener(v -> show(CounterMath.next(count)));
        findViewById(R.id.reset).setOnClickListener(v -> show(0));
        findViewById(R.id.details).setOnClickListener(v -> openDetails());
        show(count);
    }

    private void openDetails() {
        try {
            if (getPackageManager().getActivityInfo(new ComponentName(this, DetailsActivity.class), 0).exported)
                throw new IllegalStateException("Expected an internal Activity");
        } catch (PackageManager.NameNotFoundException error) {
            throw new IllegalStateException("Missing task metadata", error);
        }
        for (String pkg : new String[] {getPackageName(), "org.example.absent"}) {
            try {
                startActivity(new Intent().setClassName(pkg, pkg + ".AbsentActivity"));
                throw new IllegalStateException("Invalid navigation unexpectedly succeeded");
            } catch (ActivityNotFoundException expected) {
                // Missing local and foreign destinations must not suspend the task.
            }
        }
        Log.i("bndroid-counter", "COUNTER_TARGETS_CHECKED");
        visiting = true;
        startActivity(new Intent(this, DetailsActivity.class));
    }

    @Override protected void onResume() {
        super.onResume();
        if (visiting) {
            if (count != readCount()) throw new IllegalStateException("Parent state lost");
            visiting = false;
            Log.i("bndroid-counter", "COUNTER_PARENT_RESUMED count=" + count);
        }
    }

    @Override protected void onStart() {
        super.onStart();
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

    private void show(int value) {
        try (DataOutputStream out = new DataOutputStream(openFileOutput("count", MODE_PRIVATE))) {
            out.writeInt(value);
        } catch (IOException error) {
            throw new IllegalStateException("Could not save count", error);
        }
        count = readCount();
        if (count != value) throw new IllegalStateException("Incorrect saved count");
        label.setText(getString(R.string.value, count));
        Log.i("bndroid-counter", "Displayed count=" + count);
    }

    @Override protected void onSaveInstanceState(Bundle state) {
        state.putInt("count", count);
        super.onSaveInstanceState(state);
    }
}
