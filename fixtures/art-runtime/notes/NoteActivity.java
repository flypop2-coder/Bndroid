package org.bndroid.notes;

import android.app.Activity;
import android.content.SharedPreferences;
import android.os.Bundle;
import android.text.Editable;
import android.text.TextWatcher;
import android.util.Log;
import android.widget.EditText;
import android.widget.TextView;

/** Single-session scratchpad. Captures verify content without logging user text. */
public final class NoteActivity extends Activity {
    private EditText body;
    private TextView state, count;
    private SharedPreferences notes;

    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        setContentView(R.layout.note);
        notes = getSharedPreferences("notebook", MODE_PRIVATE);
        body = findViewById(R.id.body);
        count = findViewById(R.id.count);
        state = findViewById(R.id.state);
        body.setShowSoftInputOnFocus(false);
        state.setText(R.string.empty);
        count.setText(getString(R.string.count, 0));
        body.addTextChangedListener(new TextWatcher() {
            public void beforeTextChanged(CharSequence text, int start, int removed, int added) {}
            public void onTextChanged(CharSequence text, int start, int removed, int added) {}
            public void afterTextChanged(Editable text) {
                count.setText(getString(R.string.count, text.length()));
                state.setText(R.string.edited);
            }
        });
        findViewById(R.id.save).setOnClickListener(v -> {
            String text = body.getText().toString();
            boolean savedNote = notes.edit().putString("body", text).commit();
            state.setText(savedNote ? R.string.saved : R.string.error);
            if (BuildConfig.CAPTURE && savedNote && text.equals(notes.getString("body", null))) {
                Log.i("bndroid-notes", "NOTE_SAVED");
                if ("Bndroid\n42".equals(text)) Log.i("bndroid-notes", "NOTE_SAMPLE_MATCH");
            }
        });
        findViewById(R.id.clear).setOnClickListener(v -> {
            body.setText("");
            if (BuildConfig.CAPTURE && body.length() == 0) Log.i("bndroid-notes", "NOTE_CLEARED");
        });
        findViewById(R.id.restore).setOnClickListener(v -> {
            String restored = notes.getString("body", null);
            if (restored == null) {
                state.setText(R.string.empty);
                return;
            }
            body.setText(restored);
            body.setSelection(body.length());
            state.setText(R.string.restored);
            if (BuildConfig.CAPTURE && restored.contentEquals(body.getText()))
                Log.i("bndroid-notes", "NOTE_RESTORED");
        });
        body.requestFocus();
    }
}
