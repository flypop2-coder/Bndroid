package org.bndroid.address;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.ContentUris;
import android.content.Intent;
import android.database.Cursor;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.net.Uri;
import android.os.Bundle;
import android.provider.ContactsContract.CommonDataKinds;
import android.provider.ContactsContract.Contacts;
import android.provider.ContactsContract.Data;
import android.text.TextUtils;
import android.util.Log;
import android.view.Gravity;
import android.widget.LinearLayout;
import android.widget.TextView;

import static android.view.ViewGroup.LayoutParams.MATCH_PARENT;

/** Read the committed contact through Android using the URI from the parent. */
public final class DetailActivity extends Activity {
    private static final String TAG = "bndroid-address";
    private static final int INK = 0xff142f3d, BLUE = 0xff225bcb, GRAY = 0xff4b6473, WHITE = 0xffffffff;
    private TextView feedback;
    private String name, phone, email;
    private boolean starred;

    private void readContact() {
        Intent intent = getIntent();
        Uri uri = intent.getData();
        if (!Intent.ACTION_VIEW.equals(intent.getAction()) || uri == null
                || !intent.hasExtra("starred") || ContentUris.parseId(uri) <= 0
                || !uri.equals(ContentUris.withAppendedId(Contacts.CONTENT_URI, ContentUris.parseId(uri))))
            throw new IllegalArgumentException("Invalid contact address");
        try (Cursor record = getContentResolver().query(uri, new String[]{Contacts.DISPLAY_NAME,
                Contacts.STARRED}, null, null, null)) {
            if (record == null || record.getCount() != 1 || !record.moveToFirst())
                throw new IllegalStateException("Contact unavailable");
            name = record.getString(0);
            starred = record.getInt(1) == 1;
            if (starred != intent.getBooleanExtra("starred", false) || TextUtils.isEmpty(name))
                throw new IllegalStateException("Unexpected saved contact");
        }
        Uri data = Uri.withAppendedPath(uri, Contacts.Data.CONTENT_DIRECTORY);
        try (Cursor fields = getContentResolver().query(data, new String[]{Data.MIMETYPE, Data.DATA1},
                null, null, null)) {
            if (fields == null) throw new IllegalStateException("No field cursor");
            while (fields.moveToNext()) {
                String kind = fields.getString(0);
                if (CommonDataKinds.Phone.CONTENT_ITEM_TYPE.equals(kind)) phone = fields.getString(1);
                if (CommonDataKinds.Email.CONTENT_ITEM_TYPE.equals(kind)) email = fields.getString(1);
            }
        }
        if (phone == null || email == null) throw new IllegalStateException("Incomplete card");
        Log.i(TAG, "ADDRESS_VIEW source=provider fields=3 starred=" + (starred ? 1 : 0));
    }

    private int dp(int n) { return Math.round(n * getResources().getDisplayMetrics().density); }

    private GradientDrawable box(int color, int radius) {
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(color);
        shape.setCornerRadius(dp(radius));
        return shape;
    }

    private TextView label(LinearLayout parent, String value, int height, int size, int color) {
        TextView text = new TextView(this);
        text.setGravity(Gravity.CENTER_VERTICAL);
        text.setTextSize(size);
        text.setTextColor(color);
        text.setText(value);
        text.setSingleLine(true);
        text.setEllipsize(TextUtils.TruncateAt.END);
        parent.addView(text, new LinearLayout.LayoutParams(MATCH_PARENT, dp(height)));
        return text;
    }

    private void copy(String value, String message, String field) {
        ClipboardManager clipboard = getSystemService(ClipboardManager.class);
        clipboard.setPrimaryClip(ClipData.newPlainText("contact", value));
        ClipData saved = clipboard.getPrimaryClip();
        if (saved == null || saved.getItemCount() != 1 || !value.equals(saved.getItemAt(0).getText())) {
            feedback.setText(getString(R.string.failed));
            return;
        }
        Log.i(TAG, "ADDRESS_COPY field=" + field + " readback=1");
        feedback.setText(message);
    }

    private void field(LinearLayout page, String title, String value, int labelId, int copyId, boolean number) {
        label(page, title, 43, 14, GRAY);
        LinearLayout row = new LinearLayout(this);
        row.setGravity(Gravity.CENTER_VERTICAL);
        row.setPadding(dp(16), 0, dp(8), 0);
        row.setBackground(box(WHITE, 16));
        page.addView(row, new LinearLayout.LayoutParams(MATCH_PARENT, dp(78)));
        boolean empty = value.isEmpty();
        TextView display = label(row, empty ? getString(R.string.empty) : value, 60, 16, empty ? GRAY : INK);
        display.setId(labelId);
        display.setSingleLine(false);
        display.setMaxLines(2);
        display.setLayoutParams(new LinearLayout.LayoutParams(0, dp(60), 1));
        if (!empty) {
            TextView button = label(row, getString(R.string.copy), 48, 15, BLUE);
            button.setId(copyId);
            button.setGravity(Gravity.CENTER);
            button.setBackground(box(0xffe3ecff, 12));
            button.setLayoutParams(new LinearLayout.LayoutParams(dp(60), dp(48)));
            button.setContentDescription(getString(R.string.copy_field, title));
            button.setOnClickListener(v -> copy(value, getString(number ? R.string.copied_phone : R.string.copied_email), number ? "phone" : "email"));
        }
    }

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        readContact();
        LinearLayout page = new LinearLayout(this);
        page.setOrientation(LinearLayout.VERTICAL);
        page.setPadding(dp(22), dp(18), dp(22), dp(20));
        page.setBackgroundColor(0xfff1f5fa);
        TextView back = label(page, getString(R.string.back), 58, 17, BLUE);
        back.setId(R.id.back_to_card);
        back.setOnClickListener(v -> finish());
        LinearLayout header = new LinearLayout(this);
        header.setOrientation(LinearLayout.VERTICAL);
        header.setGravity(Gravity.CENTER);
        header.setPadding(dp(12), 0, dp(12), 0);
        header.setBackground(box(INK, 22));
        page.addView(header, new LinearLayout.LayoutParams(MATCH_PARENT, dp(212)));
        TextView avatar = label(header, name.substring(0, name.offsetByCodePoints(0, 1)), 68, 27, INK);
        avatar.setGravity(Gravity.CENTER);
        avatar.setLayoutParams(new LinearLayout.LayoutParams(dp(68), dp(68)));
        avatar.setBackground(box(0xffbcdeff, 34));
        TextView person = label(header, name, 56, 24, WHITE);
        person.setId(R.id.saved_name);
        person.setTypeface(Typeface.DEFAULT_BOLD);
        person.setGravity(Gravity.CENTER);
        label(header, starred ? getString(R.string.starred) : getString(R.string.saved), 25, 14, starred ? 0xffffd68e : 0xffbcdeff)
                .setGravity(Gravity.CENTER);
        field(page, getString(R.string.phone), phone, R.id.saved_number, R.id.copy_number, true);
        field(page, getString(R.string.email), email, R.id.saved_email, R.id.copy_email, false);
        feedback = label(page, getString(R.string.recent), 55, 15, BLUE);
        feedback.setId(R.id.feedback);
        feedback.setGravity(Gravity.CENTER);
        label(page, getString(R.string.clipboard), 32, 13, GRAY).setGravity(Gravity.CENTER);
        setContentView(page);
    }
}
