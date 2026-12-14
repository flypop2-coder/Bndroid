package org.bndroid.expansion;

import android.app.Activity;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Bundle;
import android.view.Gravity;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.security.MessageDigest;
import java.util.Arrays;

import static android.view.ViewGroup.LayoutParams.MATCH_PARENT;
import static android.view.ViewGroup.LayoutParams.WRAP_CONTENT;

/** All artwork comes from Android's real expansion directory. No network or storage permissions. */
public final class Postcards extends Activity {
    private final Bitmap[] pictures = new Bitmap[2];
    private final TextView[] selectors = new TextView[2];
    private TextView title, description, index;
    private ImageView image;
    private int current;

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().setDecorFitsSystemWindows(false);
        getWindow().setStatusBarColor(0);
        getWindow().setNavigationBarColor(0);
        FrameLayout canvas = new FrameLayout(this);
        canvas.setBackgroundColor(0xff101c33);
        setContentView(canvas);
        try {
            readAlbum();
        } catch (Exception failure) {
            android.util.Log.e("Postcards", "Album unavailable", failure);
            TextView warning = label(18, true);
            warning.setText(R.string.error);
            warning.setGravity(Gravity.CENTER);
            canvas.addView(warning, new FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT));
            return;
        }
        image = new ImageView(this);
        image.setScaleType(ImageView.ScaleType.CENTER_CROP);
        image.setId(R.id.artwork);
        canvas.addView(image, new FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT));
        View overlay = new View(this);
        overlay.setBackground(new GradientDrawable(GradientDrawable.Orientation.TOP_BOTTOM,
                new int[] {0x86071431, 0x08071431, 0x00071431, 0x08071431, 0x35071431, 0xe4081831, 0xfa08152b}));
        canvas.addView(overlay, new FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT));
        LinearLayout header = new LinearLayout(this);
        header.setGravity(Gravity.CENTER_VERTICAL);
        TextView album = label(17, true);
        album.setText(R.string.app_name);
        album.setLetterSpacing(.04f);
        header.addView(album, new LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f));
        index = label(13, true);
        index.setLetterSpacing(.12f);
        header.addView(index);
        FrameLayout.LayoutParams top = new FrameLayout.LayoutParams(MATCH_PARENT, dp(42), Gravity.TOP);
        top.setMargins(dp(24), dp(44), dp(24), 0);
        canvas.addView(header, top);
        LinearLayout caption = new LinearLayout(this);
        caption.setOrientation(LinearLayout.VERTICAL);
        title = label(31, true);
        title.setId(R.id.title);
        caption.addView(title);
        description = label(15, false);
        description.setTextColor(0xf0e8f5ff);
        description.setPadding(0, dp(6), 0, dp(24));
        caption.addView(description);
        LinearLayout strip = new LinearLayout(this);
        strip.setBackground(pill(0x43d8ebff));
        strip.setPadding(dp(4), dp(4), dp(4), dp(4));
        for (int i = 0; i < 2; ++i) {
            final int page = i;
            TextView selector = selectors[i] = label(15, true);
            selector.setId(i == 0 ? R.id.lake_button : R.id.coast_button);
            selector.setText(i == 0 ? R.string.lake : R.string.coast);
            selector.setGravity(Gravity.CENTER);
            selector.setOnClickListener(v -> show(page));
            strip.addView(selector, new LinearLayout.LayoutParams(0, dp(44), 1f));
        }
        caption.addView(strip, new LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT));
        FrameLayout.LayoutParams bottom = new FrameLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT, Gravity.BOTTOM);
        bottom.setMargins(dp(24), 0, dp(24), dp(44));
        canvas.addView(caption, bottom);
        image.setOnClickListener(v -> show(1-current));
        show(state != null && state.getInt("page") == 1 ? 1 : 0);
    }

    private void readAlbum() throws Exception {
        String suffix = "." + getPackageName() + ".obb";
        String[] names = {"main.2" + suffix, "patch.3" + suffix};
        String[] expected = {
            "90893c43770cb345afa6262c95ca98cd0666cc7330cbdb6cedc41b3ccc79e15a",
            "7645a9487ede31ac0fd7383bebb11407a86fa4344498d965ae82ad0fcc169975"
        };
        File root = getObbDir();
        String[] entries = root == null ? null : root.list();
        if (entries == null || !Arrays.asList(entries).containsAll(Arrays.asList(names))) {
            throw new IOException("Missing main or patch");
        }
        boolean readOnly = !root.canWrite();
        for (int i = 0; i < names.length; ++i) {
            File file = new File(root, names[i]);
            if (readOnly && file.canWrite()) throw new IOException("Unexpected writable expansion");
            if (file.length() < 1 || file.length() > 512 * 1024) throw new IOException("Invalid image size");
            ByteArrayOutputStream bytes = new ByteArrayOutputStream((int) file.length());
            try (FileInputStream stream = new FileInputStream(file)) {
                byte[] buffer = new byte[16384];
                for (int n; (n = stream.read(buffer)) != -1;) {
                    if (bytes.size() + n > 512 * 1024) throw new IOException("Image too large");
                    bytes.write(buffer, 0, n);
                }
            }
            byte[] data = bytes.toByteArray();
            StringBuilder digest = new StringBuilder();
            for (byte b : MessageDigest.getInstance("SHA-256").digest(data)) {
                digest.append(Character.forDigit((b >> 4) & 15, 16)).append(Character.forDigit(b & 15, 16));
            }
            if (!digest.toString().equals(expected[i])) throw new IOException("Wrong image");
            Bitmap picture = BitmapFactory.decodeByteArray(data, 0, data.length);
            if (picture == null) throw new IOException("Cannot decode image");
            pictures[i] = picture;
        }
        if (readOnly && new File(root, "extra").mkdir()) throw new IOException("Unexpected mutable mount");
        android.util.Log.i("Postcards", "POSTCARDS_READ count=2 readonly=" + (readOnly ? 1 : 0));
    }

    private void show(int page) {
        current = page;
        image.setImageBitmap(pictures[page]);
        title.setText(page == 0 ? R.string.alpine_title : R.string.coast_title);
        description.setText(page == 0 ? R.string.alpine_line : R.string.coast_line);
        image.setContentDescription(title.getText());
        index.setText(page == 0 ? "01 / 02" : "02 / 02");
        for (int i = 0; i < 2; ++i) {
            selectors[i].setSelected(page == i);
            selectors[i].setTextColor(page == i ? 0xff17294a : 0xfff5fbff);
            selectors[i].setBackground(page == i ? pill(0xfff7fbff) : null);
        }
    }

    private int dp(int value) {
        return Math.round(getResources().getDisplayMetrics().density * value);
    }

    private TextView label(int size, boolean bold) {
        TextView text = new TextView(this);
        text.setTextSize(size);
        text.setTextColor(0xffffffff);
        text.setTypeface(Typeface.create(bold ? "sans-serif-medium" : "sans-serif", Typeface.NORMAL));
        text.setShadowLayer(dp(8), 0, dp(1), 0x40010713);
        return text;
    }

    private GradientDrawable pill(int fill) {
        GradientDrawable result = new GradientDrawable();
        result.setColor(fill);
        result.setCornerRadius(dp(28));
        return result;
    }

    @Override protected void onSaveInstanceState(Bundle state) {
        state.putInt("page", current);
        super.onSaveInstanceState(state);
    }
}
