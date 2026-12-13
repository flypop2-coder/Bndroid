package org.bndroid.transfer;

import android.app.Activity;
import android.content.ClipData;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.net.Uri;
import android.os.Bundle;
import android.os.Process;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.WindowInsets;
import android.widget.Button;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import java.io.IOException;
import java.io.InputStream;
import java.nio.ByteBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.StandardCharsets;
import java.util.Locale;

/** A share is staged only after the user confirms this exact preview. */
public final class ExportSheet extends Activity {
    private static final int INK = 0xff10213c, GRAY = 0xff596782;
    private LinearLayout content;
    private byte[] data;
    private boolean text, active, pending;
    private final Runnable response = new Runnable() {
        @Override public void run() {
            if (isFinishing() || isDestroyed()) return;
            if (Outbox.offer(ExportSheet.this).equals("saved")) {
                done(R.string.success);
            } else {
                content.postDelayed(this, 400);
            }
        }
    };

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().setHideOverlayWindows(true);
        getWindow().setDecorFitsSystemWindows(false);
        ScrollView area = new ScrollView(this);
        area.setFillViewport(true);
        area.setBackgroundColor(0xffeff4fc);
        area.setOnApplyWindowInsetsListener((view, window) -> {
            android.graphics.Insets bars = window.getInsets(WindowInsets.Type.systemBars());
            view.setPadding(bars.left, bars.top, bars.right, bars.bottom);
            return window;
        });
        content = new LinearLayout(this);
        content.setOrientation(LinearLayout.VERTICAL);
        content.setPadding(px(22), px(27), px(22), px(32));
        content.setGravity(Gravity.CENTER);
        area.addView(content, -1, -2);
        setContentView(area);
        getWindow().getInsetsController().setSystemBarsAppearance(
                android.view.WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                        | android.view.WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS,
                android.view.WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                        | android.view.WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS);
        if (!Outbox.offer(this).equals("empty")) {
            done(R.string.used);
            return;
        }
        title(R.string.title);
        try {
            Intent request = getIntent();
            if (!Intent.ACTION_SEND.equals(request.getAction()) ||
                    (request.getClipData() != null && request.getClipData().getItemCount() != 1))
                throw new IllegalArgumentException("Single share only");
            ClipData clip = request.getClipData();
            Uri attached = clip == null ? null : clip.getItemAt(0).getUri();
            if (request.hasExtra(Intent.EXTRA_STREAM) || attached != null) {
                Uri uri = request.hasExtra(Intent.EXTRA_STREAM)
                        ? request.getParcelableExtra(Intent.EXTRA_STREAM, Uri.class) : attached;
                if (uri == null || !"content".equals(uri.getScheme()) || uri.getAuthority() == null
                        || uri.getAuthority().contains("@") || (attached != null && !attached.equals(uri)))
                    throw new IllegalArgumentException("One content URI needed");
                // An app may share our own read-only input back to us. Require
                // proof that the sender had the exact URI grant at launch.
                int read = Intent.FLAG_GRANT_READ_URI_PERMISSION;
                if (LocalFile.AUTHORITY.equals(uri.getAuthority())) {
                    if (getInitialCaller().checkContentUriPermission(uri, read) != PackageManager.PERMISSION_GRANTED)
                        throw new IllegalArgumentException("Original read grant needed");
                } else if (uri.getAuthority().startsWith(getPackageName()+".")
                        || checkUriPermission(uri, Process.myPid(), Process.myUid(), read)
                                != PackageManager.PERMISSION_GRANTED) {
                    throw new IllegalArgumentException("Explicit read access needed");
                }
                boolean plain = "text/plain".equals(request.getType());
                boolean image = request.getType() != null && request.getType().startsWith("image/");
                new Thread(() -> readFile(uri, plain, image), "SharedFile").start();
                return;
            }
            CharSequence value = request.getCharSequenceExtra(Intent.EXTRA_TEXT);
            if (value == null || value.length() == 0 || value.length() > Outbox.MAX_BYTES)
                throw new IllegalArgumentException("Missing text");
            preview(value.toString().getBytes(StandardCharsets.UTF_8), true, null);
        } catch (RuntimeException invalid) {
            done(R.string.error);
        }
    }

    @Override protected void onResume() { super.onResume(); active = true; }
    @Override protected void onPause() { active = false; super.onPause(); }
    @Override protected void onDestroy() {
        content.removeCallbacks(response);
        data = null;
        super.onDestroy();
    }

    private static Bitmap thumbnail(byte[] source) {
        BitmapFactory.Options options = new BitmapFactory.Options();
        options.inJustDecodeBounds = true;
        try {
            BitmapFactory.decodeByteArray(source, 0, source.length, options);
            int w = options.outWidth, h = options.outHeight;
            if (w <= 0 || h <= 0 || w > 16384 || h > 16384 || (long) w * h > 48000000L) return null;
            options.inSampleSize = 1;
            while (Math.max(w, h) / options.inSampleSize > 560) options.inSampleSize *= 2;
            options.inJustDecodeBounds = false;
            return BitmapFactory.decodeByteArray(source, 0, source.length, options);
        } catch (RuntimeException invalid) {
            return null;
        }
    }

    private void readFile(Uri uri, boolean plain, boolean image) {
        try (InputStream source = getContentResolver().openInputStream(uri)) {
            if (source == null) throw new IOException("No stream");
            byte[] result = LocalFile.read(source, Outbox.MAX_BYTES);
            Bitmap picture = image ? thumbnail(result) : null;
            runOnUiThread(() -> preview(result, plain, picture));
        } catch (IOException | RuntimeException unavailable) {
            runOnUiThread(() -> done(R.string.error));
        }
    }

    private int px(int value) {
        return Math.round(TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, value, getResources().getDisplayMetrics()));
    }

    private LinearLayout.LayoutParams row(int gap, int height) {
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(-1, height < 0 ? height : px(height));
        params.topMargin = px(gap);
        return params;
    }

    private TextView line(CharSequence label, int size, int color, int gap) {
        TextView body = new TextView(this);
        body.setText(label);
        body.setTextColor(color);
        body.setTextSize(size);
        body.setGravity(Gravity.CENTER);
        body.setLineSpacing(0, 1.15f);
        content.addView(body, row(gap, -2));
        return body;
    }

    private void title(int id) {
        content.removeAllViews();
        ImageView transfer = new ImageView(this);
        transfer.setImageResource(R.drawable.transfer);
        content.addView(transfer, px(69), px(69));
        TextView status = line(getString(id), 23, INK, 19);
        status.setTypeface(Typeface.DEFAULT_BOLD);
    }

    private GradientDrawable plate(int color) {
        GradientDrawable box = new GradientDrawable();
        box.setColor(color);
        box.setCornerRadius(px(20));
        return box;
    }

    private void action(int label, boolean important, Runnable run) {
        Button button = new Button(this);
        button.setText(label);
        button.setTextSize(17);
        button.setAllCaps(false);
        button.setFilterTouchesWhenObscured(true);
        button.setTextColor(important ? Color.WHITE : INK);
        button.setBackground(plate(important ? 0xff2165db : 0xffe0e8f7));
        button.setOnClickListener(v -> {
            if (active && hasWindowFocus()) run.run();
        });
        content.addView(button, row(12, 54));
    }

    private void preview(byte[] proposed, boolean plain, Bitmap picture) {
        if (isDestroyed() || isFinishing()) return;
        if (proposed.length == 0 || proposed.length > Outbox.MAX_BYTES) {
            done(R.string.error);
            return;
        }
        String value = null;
        if (plain) {
            try {
                String decoded = StandardCharsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(proposed)).toString();
                if (decoded.indexOf(0) < 0) value = decoded;
            } catch (CharacterCodingException binary) { /* Keep bytes as a file. */ }
        }
        data = proposed;
        text = value != null;
        title(R.string.confirm);
        line(getString(R.string.subtitle), 15, GRAY, 10);
        String info = getString(text ? R.string.text : R.string.file) + "  ·  "
                + String.format(Locale.getDefault(), "%,d B", data.length);
        TextView kind = line(info, 14, 0xff2165db, 21);
        kind.setTypeface(Typeface.DEFAULT_BOLD);
        if (text) {
            String sample = value.length() > 320 ? value.substring(0, 320) + "…" : value;
            TextView card = line(sample, 16, INK, 10);
            card.setGravity(Gravity.START);
            card.setMaxLines(6);
            card.setEllipsize(android.text.TextUtils.TruncateAt.END);
            card.setPadding(px(17), px(16), px(17), px(16));
            card.setBackground(plate(Color.WHITE));
        } else if (picture != null) {
            ImageView card = new ImageView(this);
            card.setImageBitmap(picture);
            card.setScaleType(ImageView.ScaleType.FIT_CENTER);
            card.setBackground(plate(Color.WHITE));
            card.setClipToOutline(true);
            content.addView(card, row(12, 192));
        }
        content.addView(new View(this), -1, px(14));
        action(R.string.save, true, this::approve);
        action(R.string.cancel, false, this::finish);
    }

    private void approve() {
        if (pending || data == null) return;
        pending = true;
        byte[] current = data;
        data = null;
        title(R.string.waiting);
        line(getString(R.string.wait_hint), 16, GRAY, 15);
        new Thread(() -> {
            try {
                Outbox.confirm(this, current, text);
                runOnUiThread(() -> {
                    if (isDestroyed() || isFinishing()) return;
                    content.post(response);
                });
            } catch (IOException | RuntimeException error) {
                runOnUiThread(() -> done(R.string.error));
            }
        }, "ConfirmCopy").start();
    }

    private void done(int message) {
        if (isDestroyed() || isFinishing()) return;
        data = null;
        content.removeCallbacks(response);
        title(message);
        action(R.string.done, true, this::finish);
    }
}
