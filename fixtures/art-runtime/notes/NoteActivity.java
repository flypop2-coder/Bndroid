package org.bndroid.notes;

import android.app.Activity;
import android.app.NotificationManager;
import android.content.Intent;
import android.os.Bundle;
import android.text.Editable;
import android.text.TextWatcher;
import android.util.Log;
import android.view.View;
import android.widget.EditText;
import android.widget.TextView;
import android.widget.Toast;

import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** A session-local editor. No note contents or raw key events in diagnostics. */
public final class NoteActivity extends Activity {
    private static final String TAG = "bndroid-notes";
    private final ExecutorService worker = Executors.newSingleThreadExecutor();
    private EditText body;
    private TextView state, count, version;
    private View previous, next, save, restore, clear, find;
    private static final int CHOOSE_REVISION = 71, PICK_FILES = 72;
    private long selected;
    private int number, total;
    private boolean busy, checkTouchInput, checkLanguages;
    private int edits;
    private ClipCheck clips;
    private SaveAlerts alerts;
    private int pendingNotice;
    private android.widget.ImageView attachment;
    private android.net.Uri previousPicture;
    private int incoming;
    private int quickAction, publishedActions = -1;
    private boolean foreground;

    private void shortcuts() {
        if (!BuildConfig.SDK_DEVICE || isFinishing() || isDestroyed()) return;
        int available = total == 0 ? 0 : 1;
        if (foreground && !busy && publishedActions != available) {
            publishedActions = available;
            NoteActions.publish(this, total > 0);
        }
        if (!foreground || busy || quickAction == 0) return;
        int action = quickAction;
        quickAction = 0;
        View button = findViewById(action);
        if (button != null && button.isEnabled() && button.isShown()) button.performClick();
    }

    @Override protected void onPostResume() {
        super.onPostResume();
        foreground = true;
        if (BuildConfig.SDK_DEVICE) body.post(this::shortcuts);
    }

    @Override protected void onPause() {
        foreground = false;
        super.onPause();
    }

    static void systemBars(Activity activity) {
        if (android.os.Build.VERSION.SDK_INT < 30) return;
        android.view.WindowInsetsController controller = activity.getWindow().getInsetsController();
        int mask = android.view.WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                | android.view.WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
        if (controller != null) controller.setSystemBarsAppearance(mask, mask);
    }

    @android.annotation.TargetApi(30)
    private void followKeyboard() {
        View page = findViewById(R.id.editor_page);
        View side = findViewById(R.id.side_actions);
        final int padding = page.getPaddingBottom();
        page.setOnApplyWindowInsetsListener((view, insets) -> {
            int ime = insets.getInsets(android.view.WindowInsets.Type.ime()).bottom;
            if (side != null) side.setVisibility(ime == 0 ? View.VISIBLE : View.GONE);
            int bottom = BuildConfig.SDK_DEVICE ? Math.max(padding, ime) : padding + ime;
            view.setPadding(view.getPaddingLeft(), view.getPaddingTop(), view.getPaddingRight(), bottom);
            if (BuildConfig.CAPTURE) Log.i(TAG, "NOTE_IME bottom=" + ime);
            return insets;
        });
    }

    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        if (BuildConfig.CAPTURE) {
            NotificationManager notifications = getSystemService(NotificationManager.class);
            if (notifications.areNotificationsEnabled()
                    || notifications.getImportance() != NotificationManager.IMPORTANCE_NONE
                    || notifications.isNotificationPolicyAccessGranted())
                throw new IllegalStateException("Unexpected notification grant");
            Log.i(TAG, "NOTE_NOTIFICATIONS_DISABLED");
            if (checkSelfPermission(android.Manifest.permission.ACCESS_NETWORK_STATE)
                    != android.content.pm.PackageManager.PERMISSION_DENIED)
                throw new IllegalStateException("Unexpected network state permission");
            try {
                getSystemService(android.net.ConnectivityManager.class).getActiveNetwork();
                throw new IllegalStateException("Network state exposed without a declaration");
            } catch (SecurityException expected) {
                Log.i(TAG, "NOTE_NETWORK_DENIED");
            }
            if (checkSelfPermission(android.Manifest.permission.INTERNET)
                    != android.content.pm.PackageManager.PERMISSION_DENIED)
                throw new IllegalStateException("Unexpected stream permission");
            try {
                java.io.FileDescriptor fd = android.system.Os.socket(android.system.OsConstants.AF_INET6,
                        android.system.OsConstants.SOCK_STREAM, 0);
                android.system.Os.close(fd);
                throw new IllegalStateException("Created an undeclared Internet socket");
            } catch (android.system.ErrnoException expected) {
                if (expected.errno != android.system.OsConstants.EACCES) throw new IllegalStateException(expected);
                Log.i(TAG, "NOTE_LOOPBACK_DENIED");
            }
            if (checkSelfPermission(android.Manifest.permission.WAKE_LOCK)
                    != android.content.pm.PackageManager.PERMISSION_DENIED)
                throw new IllegalStateException("Unexpected wake lock grant");
            android.os.PowerManager power = getSystemService(android.os.PowerManager.class);
            try {
                power.newWakeLock(android.os.PowerManager.PARTIAL_WAKE_LOCK, "bndroid:notes").acquire(1000);
                throw new IllegalStateException("Wake lock accepted without a declaration");
            } catch (SecurityException expected) {
                Log.i(TAG, "NOTE_POWER_DENIED");
            }
        }
        setContentView(R.layout.note);
        if (BuildConfig.SDK_DEVICE) systemBars(this);
        body = findViewById(R.id.body);
        if (BuildConfig.SDK_DEVICE) body.setHint(R.string.system_hint);
        attachment = findViewById(R.id.attachment);
        attachment.setOnClickListener(v -> {
            attachment.setImageDrawable(null);
            attachment.setVisibility(View.GONE);
            state.setText(body.length() == 0 ? R.string.empty : R.string.edited);
            Log.i(TAG, "NOTE_IMAGE_CLOSED");
        });
        if (android.os.Build.VERSION.SDK_INT >= 30) followKeyboard();
        count = findViewById(R.id.count);
        state = findViewById(R.id.state);
        if (BuildConfig.NOTICES) alerts = new SaveAlerts(this, state);
        version = findViewById(R.id.version);
        previous = findViewById(R.id.previous);
        next = findViewById(R.id.next);
        clear = findViewById(R.id.clear);
        restore = findViewById(R.id.restore);
        save = findViewById(R.id.save);
        if (BuildConfig.PICKER) {
            View picker = findViewById(R.id.pick_files);
            picker.setVisibility(View.VISIBLE);
            picker.setOnClickListener(v -> {
                Intent request = new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
                        .setType("*/*").putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
                        .putExtra(Intent.EXTRA_MIME_TYPES, new String[]{"text/plain", "image/png", "image/jpeg", "image/webp"});
                startActivityForResult(request, PICK_FILES);
            });
        }
        View share = findViewById(R.id.share);
        share.setEnabled(false);
        share.setAlpha(0.36f);
        share.setOnClickListener(v -> {
            Intent send = new Intent(Intent.ACTION_SEND).setType("text/plain")
                    .putExtra(Intent.EXTRA_TEXT, body.getText().toString());
            startActivity(Intent.createChooser(send, getString(R.string.share)));
        });
        find = findViewById(R.id.find_versions);
        if (android.os.Build.VERSION.SDK_INT < 31) find.setVisibility(View.GONE);
        find.setOnClickListener(v -> startActivityForResult(new Intent(this, VersionSearchActivity.class), CHOOSE_REVISION));
        state.setText(R.string.empty);
        count.setText(getString(R.string.count, 0));
        body.addTextChangedListener(new TextWatcher() {
            public void beforeTextChanged(CharSequence text, int start, int removed, int added) {}
            public void onTextChanged(CharSequence text, int start, int removed, int added) {}
            public void afterTextChanged(Editable text) {
                share.setEnabled(text.length() > 0);
                share.setAlpha(text.length() > 0 ? 1f : 0.36f);
                edits++;
                count.setText(getString(R.string.count, text.length()));
                state.setText(R.string.edited);
                if (BuildConfig.CAPTURE && checkLanguages && "Bndroid\n42你好 B1你好日本語한글".contentEquals(text)) {
                    checkLanguages = false;
                    Log.i(TAG, "NOTE_LANGUAGES_MATCH kana=1 hangul=1");
                }
                if (BuildConfig.CAPTURE && checkTouchInput && "Bndroid\n42你好 B1你好".contentEquals(text)) {
                    checkTouchInput = false;
                    checkLanguages = true;
                    Log.i(TAG, "NOTE_TOUCH_MATCH latin=1 number=1 pinyin=1");
                }
            }
        });
        save.setOnClickListener(v -> transact(body.getText().toString(), 0));
        restore.setOnClickListener(v -> transact(null, 0));
        previous.setOnClickListener(v -> transact(null, -1));
        next.setOnClickListener(v -> transact(null, 1));
        clear.setOnClickListener(v -> {
            body.setText("");
            state.setText(R.string.cleared);
            if (BuildConfig.CAPTURE && body.length() == 0) Log.i(TAG, "NOTE_CLEARED");
        });
        if (BuildConfig.SDK_DEVICE && saved != null) {
            selected = saved.getLong("revision");
            total = saved.getInt("total");
            number = saved.getInt("number");
            pendingNotice = saved.getInt("notice");
            Picture picture = (Picture)getLastNonConfigurationInstance();
            if (picture != null) {
                previousPicture = picture.source;
                attachment.setImageBitmap(picture.bitmap);
                attachment.setVisibility(View.VISIBLE);
            }
        }
        buttons();
        body.requestFocus();
        if (BuildConfig.CAPTURE) clips = new ClipCheck(body);
        if (BuildConfig.PERSISTENT) {
            ((TextView)findViewById(R.id.session)).setText(R.string.persisted);
        }
        Intent intent = getIntent();
        if (BuildConfig.SDK_DEVICE) {
            quickAction = saved == null ? NoteActions.view(intent) : saved.getInt("quick");
        }
        if (saved == null && Intent.ACTION_VIEW.equals(intent.getAction()) && "text/plain".equals(intent.getType())
                && "content".equals(intent.getScheme()) && intent.getData() != null) {
            readDocument(intent.getData(), false);
            return;
        }
        if (saved == null && receiveMultiple(intent)) return;
        if (saved == null && Intent.ACTION_SEND.equals(intent.getAction()) && receiveFile(intent)) return;
        if (saved == null && Intent.ACTION_SEND.equals(intent.getAction()) && "text/plain".equals(intent.getType())) {
            CharSequence text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT);
            if (text != null && text.length() > 0 && text.length() <= 2000) {
                body.setText(text.toString());
                body.setSelection(body.length());
                state.setText(R.string.shared);
                return;
            }
        }
        if ((BuildConfig.PERSISTENT || BuildConfig.SDK_DEVICE) && saved == null && getDatabasePath("notebook.db").isFile()) {
            transact(null, 0);
        }
    }

    @Override protected void onSaveInstanceState(Bundle state) {
        super.onSaveInstanceState(state);
        state.putLong("revision", selected);
        state.putInt("total", total);
        state.putInt("number", number);
        state.putInt("notice", pendingNotice);
        if (BuildConfig.SDK_DEVICE) state.putInt("quick", quickAction);
    }

    // The transient preview stays in-process across rotation. Never put
    // image bytes in the Binder transaction or persist a borrowed URI.
    private static final class Picture {
        final android.graphics.Bitmap bitmap;
        final android.net.Uri source;
        Picture(android.graphics.Bitmap bitmap, android.net.Uri source) {
            this.bitmap = bitmap;
            this.source = source;
        }
    }

    @Override public Object onRetainNonConfigurationInstance() {
        if (attachment.getVisibility() == View.VISIBLE &&
                attachment.getDrawable() instanceof android.graphics.drawable.BitmapDrawable) {
            return new Picture(((android.graphics.drawable.BitmapDrawable)attachment.getDrawable()).getBitmap(),
                    previousPicture);
        }
        return null;
    }

    @Override protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        if (BuildConfig.SDK_DEVICE && NoteActions.view(intent) != 0) {
            quickAction = NoteActions.view(intent);
            body.post(this::shortcuts);
            return;
        }
        if (BuildConfig.SDK_DEVICE && !busy && Intent.ACTION_VIEW.equals(intent.getAction())
                && "text/plain".equals(intent.getType()) && "content".equals(intent.getScheme())
                && intent.getData() != null) {
            setIntent(intent);
            readDocument(intent.getData(), body.length() != 0);
            return;
        }
        if (receiveMultiple(intent)) return;
        if (!Intent.ACTION_SEND.equals(intent.getAction()) || receiveFile(intent)
                || !"text/plain".equals(intent.getType())) return;
        CharSequence text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT);
        if (text == null || text.length() == 0) return;
        setIntent(intent);
        appendText(text);
    }

    // A multi-file share and a picker selection are a single draft edit.
    // Accept only the ordered read grants that correspond to the stream list.
    private boolean receiveMultiple(Intent intent) {
        if (!BuildConfig.SDK_DEVICE || !Intent.ACTION_SEND_MULTIPLE.equals(intent.getAction())) return false;
        try {
            android.content.ClipData clip = intent.getClipData();
            java.util.ArrayList<android.net.Uri> items = intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM);
            if (clip == null || items == null || items.isEmpty() || items.size() > 8
                    || clip.getItemCount() != items.size()
                    || (intent.getFlags() & Intent.FLAG_GRANT_READ_URI_PERMISSION) == 0)
                throw new IllegalArgumentException("Invalid attachments");
            for (int i = 0; i < items.size(); i++) {
                android.net.Uri uri = items.get(i);
                if (uri == null || !uri.equals(clip.getItemAt(i).getUri()))
                    throw new IllegalArgumentException("Mismatched streams");
            }
            importSelection(intent);
        } catch (RuntimeException invalid) {
            state.setText(R.string.invalid_file);
        }
        return true;
    }

    private boolean receiveFile(Intent intent) {
        if (!intent.hasExtra(Intent.EXTRA_STREAM)) return false;
        android.net.Uri uri = intent.getParcelableExtra(Intent.EXTRA_STREAM);
        if (uri == null || !"content".equals(uri.getScheme())) {
            state.setText(R.string.invalid_file);
            return true;
        }
        if ("text/plain".equals(intent.getType())) {
            readDocument(uri, true);
            return true;
        }
        if (intent.getType() == null || !intent.getType().startsWith("image/")) return false;
        int request = ++incoming;
        android.net.Uri previous = previousPicture;
        state.setText(R.string.reading);
        worker.execute(() -> {
            try {
                android.graphics.Bitmap picture = SharedPicture.read(getContentResolver(), uri, intent, previous);
                runOnUiThread(() -> {
                    if (isFinishing() || isDestroyed() || request != incoming) {
                        picture.recycle();
                        return;
                    }
                    previousPicture = uri;
                    attachment.setImageBitmap(picture);
                    attachment.setVisibility(View.VISIBLE);
                    state.setText(R.string.picture_preview);
                    Log.i(TAG, "NOTE_IMAGE_RECEIVED width=" + picture.getWidth() + " height=" + picture.getHeight());
                });
            } catch (java.io.IOException | RuntimeException failure) {
                if (BuildConfig.INBOX_CHECK) Log.e(TAG, "NOTE_IMAGE_FAILED", failure);
                runOnUiThread(() -> {
                    if (request == incoming && !isFinishing() && !isDestroyed()) state.setText(R.string.invalid_file);
                });
            }
        });
        return true;
    }

    private void appendText(CharSequence text) {
        String separator = body.length() == 0 ? "" : "\n";
        if (body.length() + separator.length() + text.length() > 2000) {
            state.setText(R.string.share_full);
            return;
        }
        body.append(separator + text);
        body.setSelection(body.length());
        state.setText(R.string.shared);
        Log.i(TAG, "NOTE_SEND_RECEIVED");
    }

    private String documentText(android.net.Uri uri) throws java.io.IOException {
        android.content.ContentResolver resolver = getContentResolver();
        if (!"text/plain".equals(resolver.getType(uri))) throw new java.io.IOException();
        byte[] bytes = new byte[8193];
        int length = 0;
        try (java.io.InputStream stream = resolver.openInputStream(uri)) {
            if (stream == null) throw new java.io.IOException();
            while (length < bytes.length) {
                int n = stream.read(bytes, length, bytes.length - length);
                if (n < 0) break;
                if (n == 0) throw new java.io.IOException();
                length += n;
            }
        }
        if (length == bytes.length) throw new java.io.IOException();
        String raw = java.nio.charset.StandardCharsets.UTF_8.newDecoder()
                .decode(java.nio.ByteBuffer.wrap(bytes, 0, length)).toString();
        String text = raw.startsWith("\ufeff") ? raw.substring(1) : raw;
        if (text.isEmpty() || text.length() > 2000 || text.indexOf(0) >= 0)
            throw new java.io.IOException();
        return text;
    }

    private void readDocument(android.net.Uri uri, boolean append) {
        busy = true;
        buttons();
        body.setEnabled(false);
        state.setText(R.string.reading);
        worker.execute(() -> {
            try {
                String text = documentText(uri);
                runOnUiThread(() -> showDocument(text, append));
            } catch (java.io.IOException | RuntimeException failure) {
                runOnUiThread(() -> showDocument(null, append));
            }
        });
    }

    // Validate the complete result before touching the draft. Selection order
    // determines the order of the paragraphs, with a single image preview.
    private void importSelection(Intent data) {
        if (busy) return;
        busy = true;
        buttons();
        body.setEnabled(false);
        state.setText(R.string.reading);
        worker.execute(() -> {
            Selection selection = new Selection();
            int error = 0;
            try {
                android.content.ClipData clip = data.getClipData();
                int count = clip == null ? 1 : clip.getItemCount();
                if (count < 1 || count > 8 || (clip != null && data.getData() != null))
                    throw new java.io.IOException();
                java.util.Set<android.net.Uri> seen = new java.util.HashSet<>();
                for (int i = 0; i < count; ++i) {
                    android.net.Uri uri = clip == null ? data.getData() : clip.getItemAt(i).getUri();
                    if (uri == null || !"content".equals(uri.getScheme()) || !seen.add(uri))
                        throw new java.io.IOException();
                    String mime = getContentResolver().getType(uri);
                    if (BuildConfig.PICKER_CHECK) checkItem(data, uri);
                    if ("text/plain".equals(mime)) {
                        if (selection.text.length() > 0) selection.text.append('\n');
                        selection.text.append(documentText(uri));
                        ++selection.paragraphs;
                    } else if (mime != null && mime.startsWith("image/")) {
                        if (selection.bitmap != null) {
                            error = R.string.one_picture;
                            break;
                        }
                        selection.bitmap = SharedPicture.read(getContentResolver(), uri,
                                new Intent().setType(mime), null);
                    } else throw new java.io.IOException();
                }
            } catch (java.io.IOException | RuntimeException failure) {
                if (BuildConfig.PICKER_CHECK) Log.e(TAG, "NOTE_PICK_FAILED", failure);
                error = R.string.invalid_file;
            }
            int reason = error;
            runOnUiThread(() -> applySelection(selection, reason));
        });
    }

    private static final class Selection {
        android.graphics.Bitmap bitmap;
        StringBuilder text = new StringBuilder();
        int paragraphs;
    }

    private void applySelection(Selection selection, int error) {
        if (isFinishing() || isDestroyed()) {
            if (selection.bitmap != null) selection.bitmap.recycle();
            return;
        }
        busy = false;
        buttons();
        body.setEnabled(true);
        body.requestFocus();
        int extra = selection.text.length() + (selection.paragraphs > 0 && body.length() > 0 ? 1 : 0);
        if (error == 0 && body.length() + extra > 2000) error = R.string.share_full;
        if (error != 0) {
            if (selection.bitmap != null) selection.bitmap.recycle();
            state.setText(error);
            return;
        }
        if (selection.paragraphs > 0) appendText(selection.text);
        if (selection.bitmap != null) {
            attachment.setImageBitmap(selection.bitmap);
            attachment.setVisibility(View.VISIBLE);
        }
        state.setText(selection.bitmap == null ? R.string.imported : R.string.picture_preview);
        if (BuildConfig.PICKER_CHECK) {
            try {
                byte[] digest = java.security.MessageDigest.getInstance("SHA-256")
                        .digest(body.getText().toString().getBytes(java.nio.charset.StandardCharsets.UTF_8));
                StringBuilder hash = new StringBuilder();
                for (byte b : digest) hash.append(String.format(java.util.Locale.ROOT, "%02x", b & 255));
                Log.i(TAG, "NOTE_PICK_APPLIED texts=" + selection.paragraphs
                        + " images=" + (selection.bitmap == null ? 0 : 1) + " draft=" + hash);
            } catch (java.security.NoSuchAlgorithmException impossible) { throw new AssertionError(impossible); }
        }
    }

    // Automated sample files only. Never probe writes to an arbitrary provider.
    private void checkItem(Intent data, android.net.Uri uri) throws java.io.IOException {
        if (!"org.bndroid.session.picker".equals(uri.getAuthority())
                || (data.getFlags() & (Intent.FLAG_GRANT_READ_URI_PERMISSION
                    | Intent.FLAG_GRANT_WRITE_URI_PERMISSION)) != Intent.FLAG_GRANT_READ_URI_PERMISSION
                || new java.io.File("/system/etc/bndroid-pick-0.bin").exists())
            throw new java.io.IOException("Unexpected picker grant");
        android.content.ContentResolver resolver = getContentResolver();
        try (android.database.Cursor cursor = resolver.query(uri,
                new String[]{"_display_name", "_size", "_data"}, null, null, null)) {
            if (cursor == null || !cursor.moveToFirst() || cursor.getString(0).isEmpty()
                    || cursor.getLong(1) <= 0 || !cursor.isNull(2) || cursor.moveToNext()) throw new java.io.IOException();
        }
        for (String mode : new String[]{"rw", "r"}) {
            android.net.Uri target = "r".equals(mode) ? uri.buildUpon().appendPath("other").build() : uri;
            try (android.os.ParcelFileDescriptor file = resolver.openFileDescriptor(target, mode)) {
                if (file != null) throw new java.io.IOException("Unexpected access");
            } catch (java.io.FileNotFoundException | SecurityException expected) {}
        }
    }

    private void showDocument(String text, boolean append) {
        if (isFinishing() || isDestroyed()) return;
        if (text != null && !append) {
            body.setText(text);
            body.setSelection(body.length());
        }
        busy = false;
        buttons();
        body.setEnabled(true);
        body.requestFocus();
        if (text != null && append) appendText(text);
        else state.setText(text == null ? R.string.invalid_file : R.string.imported);
    }

    private void buttons() {
        if (BuildConfig.PICKER) findViewById(R.id.pick_files).setEnabled(!busy);
        previous.setEnabled(!busy && number > 1);
        next.setEnabled(!busy && number < total);
        restore.setEnabled(!busy && total != 0);
        find.setEnabled(!busy && total != 0);
        save.setEnabled(!busy);
        clear.setEnabled(!busy);
        version.setText(total == 0 ? getString(R.string.history) :
                getString(R.string.version, number, total));
        if (BuildConfig.SDK_DEVICE && !busy && foreground) body.post(this::shortcuts);
    }

    private boolean checkResume;

    @Override public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        if (BuildConfig.CAPTURE && focused && checkResume) {
            checkResume = false;
            body.post(() -> {
                android.view.inputmethod.InputMethodManager manager =
                        getSystemService(android.view.inputmethod.InputMethodManager.class);
                if (body.hasWindowFocus() && manager.isActive(body)
                        && !body.getRootWindowInsets().isVisible(android.view.WindowInsets.Type.ime()))
                    Log.i(TAG, "NOTE_EDITOR_RESUMED active=1 visible=0");
            });
        }
    }

    @Override protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (BuildConfig.PICKER && request == PICK_FILES) {
            if (result != RESULT_OK || data == null) {
                Log.i(TAG, "NOTE_PICK_CANCELLED");
                return;
            }
            importSelection(data);
            return;
        }
        if (BuildConfig.CAPTURE && request == CHOOSE_REVISION && result == RESULT_OK) checkResume = true;
        if (request != CHOOSE_REVISION || result != RESULT_OK || data == null) return;
        long id = data.getLongExtra("revision", 0);
        if (id > 0) transact(null, 2, id);
    }

    private void transact(String write, int direction) {
        transact(write, direction, selected);
    }

    private void transact(String write, int direction, long id) {
        if (busy) return;
        busy = true;
        buttons();
        int before = edits;
        state.setText(write == null ? R.string.reading : R.string.saving);
        worker.execute(() -> {
            try {
                if (write != null) {
                    try (NoteStore store = new NoteStore(getApplicationContext())) {
                        store.save(write);
                    }
                }
                NoteStore.Revision result;
                try (NoteStore store = new NoteStore(getApplicationContext())) {
                    result = store.read(id, direction);
                }
                if (result == null && BuildConfig.PERSISTENT && write == null && direction == 0) {
                    runOnUiThread(() -> {
                        if (isDestroyed() || isFinishing()) return;
                        busy = false;
                        state.setText(edits == before ? R.string.empty : R.string.edited);
                        buttons();
                    });
                    return;
                }
                if (result == null || (write != null && !write.equals(result.text)))
                    throw new IllegalStateException("Missing revision after reopen");
                runOnUiThread(() -> complete(result, write != null, direction, before));
            } catch (RuntimeException error) {
                if (BuildConfig.CAPTURE) {
                    Log.e(TAG, "NOTE_DATABASE_ERROR", error);
                }
                runOnUiThread(() -> {
                    if (isDestroyed() || isFinishing()) return;
                    busy = false;
                    state.setText(R.string.error);
                    buttons();
                });
            }
        });
    }

    private void complete(NoteStore.Revision row, boolean wrote, int direction, int before) {
        if (isFinishing() || isDestroyed()) return;
        busy = false;
        // Text typed while a query is running must survive its completion.
        if (wrote || before == edits || total == 0) {
            selected = row.id;
            number = row.number;
            total = row.total;
        }
        buttons();
        if (before != edits) {
            state.setText(R.string.edited);
            return;
        }
        if (!wrote) {
            body.setText(row.text);
            body.setSelection(body.length());
        }
        state.setText(wrote ? R.string.saved : R.string.restored);
        if (BuildConfig.CAPTURE && row.text.contentEquals(body.getText())) {
            String expected = number == 1 ? "Bndroid" : "Bndroid\n42你好";
            if (total > 2 || !expected.equals(row.text))
                throw new IllegalStateException("Wrong notebook version");
            if (direction == 2) {
                Log.i(TAG, "NOTE_FOUND version=" + number + " total=" + total);
                return;
            }
            String action = wrote ? (total == 1 ? "FIRST" : "SAVED") :
                    direction < 0 ? "PREVIOUS" : direction > 0 ? "LATEST" : "RESTORED";
            Log.i(TAG, "NOTE_" + action + " version=" + number + " total=" + total);
            if (wrote && total == 2) {
                Log.i(TAG, "NOTE_SAMPLE_MATCH");
                clips.clear();
            }
            if (direction > 0 && number == 2 && total == 2) {
                Log.i(TAG, "NOTE_SQLITE_OK wal=1 reopen=1 rollback=1 integrity=1 versions=2");
                checkTouchInput = true;
            }
        }
        if (wrote) savedNotice(number);
    }

    @Override public void onRequestPermissionsResult(int request, String[] permissions, int[] grants) {
        super.onRequestPermissionsResult(request, permissions, grants);
        if (BuildConfig.SDK_DEVICE && request == 73 && pendingNotice > 0) {
            int revision = pendingNotice;
            pendingNotice = 0;
            savedNotice(revision);
        }
    }

    private void savedNotice(int revision) {
        if (BuildConfig.SDK_DEVICE && android.os.Build.VERSION.SDK_INT >= 33) {
            if (checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) ==
                    android.content.pm.PackageManager.PERMISSION_GRANTED) {
                if (getSystemService(NotificationManager.class).areNotificationsEnabled()) {
                    SaveAlerts.notifyDevice(this, revision);
                    return;
                }
            } else if (!getPreferences(MODE_PRIVATE).getBoolean("asked", false)) {
                getPreferences(MODE_PRIVATE).edit().putBoolean("asked", true).apply();
                pendingNotice = revision;
                requestPermissions(new String[]{android.Manifest.permission.POST_NOTIFICATIONS}, 73);
                return;
            }
        }
        if (alerts != null) {
            alerts.update(revision);
            return;
        }
        boolean cancel = BuildConfig.CAPTURE && revision == 1;
        Toast notice = Toast.makeText(this, getString(R.string.saved_notice, revision),
                cancel ? Toast.LENGTH_LONG : Toast.LENGTH_SHORT);
        if (BuildConfig.CAPTURE) {
            notice.addCallback(new Toast.Callback() {
                @Override public void onToastShown() {
                    Log.i(TAG, "NOTE_TOAST_SHOWN version=" + revision);
                    if (cancel) body.postDelayed(notice::cancel, 900);
                }
                @Override public void onToastHidden() {
                    Log.i(TAG, "NOTE_TOAST_HIDDEN version=" + revision);
                }
            });
        }
        notice.show();
    }

    @Override protected void onDestroy() {
        if (alerts != null) alerts.close();
        if (clips != null) clips.close();
        worker.shutdown();
        super.onDestroy();
    }
}
