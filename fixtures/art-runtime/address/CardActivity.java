package org.bndroid.address;

import android.Manifest;
import android.accounts.AccountManager;
import android.app.Activity;
import android.app.AppOpsManager;
import android.app.role.RoleManager;
import android.view.textservice.TextServicesManager;
import android.content.ContentProviderOperation;
import android.content.ContentProviderResult;
import android.content.ContentResolver;
import android.content.ContentUris;
import android.content.ContentValues;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.OperationApplicationException;
import android.content.pm.PackageManager;
import android.content.pm.ProviderInfo;
import android.content.pm.ShortcutManager;
import android.database.ContentObserver;
import android.database.Cursor;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.StateListDrawable;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.Process;
import android.os.RemoteException;
import android.provider.ContactsContract;
import android.provider.ContactsContract.CommonDataKinds;
import android.provider.ContactsContract.Contacts;
import android.provider.ContactsContract.Data;
import android.provider.ContactsContract.RawContacts;
import android.telephony.PhoneNumberUtils;
import android.text.InputFilter;
import android.text.InputType;
import android.util.Log;
import android.view.Gravity;
import android.view.View;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.TextView;

import java.util.ArrayList;
import java.util.Collections;

import static android.view.ViewGroup.LayoutParams.MATCH_PARENT;

/** One editable contact, accessed exclusively through Android's public provider API. */
public final class CardActivity extends Activity {
    private static final int INK = 0xff142f3d, GRAY = 0xff4b6473, BLUE = 0xff225bcb,
            PALE = 0xffe3ecff, WHITE = 0xffffffff, RED = 0xffa5343f;
    private static final String TAG = "bndroid-address";
    private static final String[] TYPES = {CommonDataKinds.StructuredName.CONTENT_ITEM_TYPE,
            CommonDataKinds.Phone.CONTENT_ITEM_TYPE, CommonDataKinds.Email.CONTENT_ITEM_TYPE};
    private final EditText[] fields = new EditText[3];
    private final long[] ids = new long[3];
    private TextView person, status, avatar, sample, save, mark, find, remove, cancel, details;
    private long contact;
    private String pending;
    private String savedNumber;
    private boolean favorite, confirming;
    private final ContentObserver observer = new ContentObserver(new Handler(Looper.getMainLooper())) {
        @Override public void onChange(boolean self, Uri uri) {
            if (isDestroyed()) return;
            if (self || pending == null || !ContactsContract.AUTHORITY_URI.equals(uri))
                throw new IllegalStateException("Unexpected change notification");
            refresh(pending);
            Log.i(TAG, "ADDRESS_COMMIT event=" + pending);
            pending = null;
            controls();
        }
    };

    private int dp(int n) { return Math.round(n * getResources().getDisplayMetrics().density); }

    private GradientDrawable box(int color, int radius) {
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(color);
        shape.setCornerRadius(dp(radius));
        return shape;
    }

    private LinearLayout row(LinearLayout parent, int height) {
        LinearLayout line = new LinearLayout(this);
        line.setGravity(Gravity.CENTER_VERTICAL);
        parent.addView(line, new LinearLayout.LayoutParams(MATCH_PARENT, dp(height)));
        return line;
    }

    private void gap(LinearLayout line) {
        line.addView(new View(this), new LinearLayout.LayoutParams(dp(10), 1));
    }

    private TextView text(LinearLayout parent, String value, int color, int size, int height, boolean bold) {
        TextView label = new TextView(this);
        label.setText(value);
        label.setGravity(Gravity.CENTER_VERTICAL);
        label.setTextSize(size);
        label.setSingleLine(true);
        label.setTextColor(color);
        if (bold) label.setTypeface(Typeface.DEFAULT_BOLD);
        boolean vertical = parent.getOrientation() == LinearLayout.VERTICAL;
        parent.addView(label, new LinearLayout.LayoutParams(vertical ? MATCH_PARENT : 0,
                dp(height), vertical ? 0 : 1));
        return label;
    }

    private TextView button(LinearLayout line, int id, String title, int color, int background, Runnable task) {
        TextView button = text(line, title, color, 16, 48, true);
        button.setGravity(Gravity.CENTER);
        button.setId(id);
        StateListDrawable states = new StateListDrawable();
        states.addState(new int[]{android.R.attr.state_pressed}, box(background == BLUE ? INK : 0xffcbdbfa, 13));
        states.addState(new int[0], box(background, 13));
        button.setBackground(states);
        button.setOnClickListener(v -> task.run());
        return button;
    }

    private EditText input(LinearLayout form, int id, String hint, int type) {
        EditText field = new EditText(this);
        field.setId(id);
        field.setSingleLine(true);
        field.setInputType(type);
        field.setHint(hint);
        field.setTextSize(17);
        field.setTextColor(INK);
        field.setHintTextColor(0xff718795);
        field.setPadding(dp(14), 0, dp(14), 0);
        field.setBackground(box(WHITE, 12));
        field.setFilters(new InputFilter[]{new InputFilter.LengthFilter(64)});
        field.setShowSoftInputOnFocus(false);
        form.addView(field, new LinearLayout.LayoutParams(MATCH_PARENT, dp(50)));
        return field;
    }

    private void layout() {
        LinearLayout page = new LinearLayout(this);
        page.setOrientation(LinearLayout.VERTICAL);
        page.setPadding(dp(22), dp(24), dp(22), dp(18));
        page.setBackgroundColor(0xfff1f5fa);
        page.setFocusableInTouchMode(true);
        page.requestFocus();
        text(page, getString(R.string.app_name), INK, 32, 55, true);
        text(page, getString(R.string.session), GRAY, 14, 30, false);
        LinearLayout card = row(page, 110);
        card.setPadding(dp(16), 0, dp(16), 0);
        card.setBackground(box(INK, 20));
        avatar = new TextView(this);
        avatar.setGravity(Gravity.CENTER);
        avatar.setTextSize(24);
        avatar.setTextColor(INK);
        avatar.setBackground(box(0xffbcdeff, 30));
        card.addView(avatar, new LinearLayout.LayoutParams(dp(56), dp(56)));
        gap(card);
        LinearLayout info = new LinearLayout(this);
        info.setOrientation(LinearLayout.VERTICAL);
        card.addView(info, new LinearLayout.LayoutParams(0, dp(74), 1));
        person = text(info, "", WHITE, 21, 40, true);
        person.setId(R.id.person);
        status = text(info, "", 0xffb6d8ee, 14, 30, false);
        status.setId(R.id.status);
        details = new TextView(this);
        details.setId(R.id.details);
        details.setText(getString(R.string.details));
        details.setTextColor(0xffd4eaff);
        details.setGravity(Gravity.CENTER);
        details.setTextSize(16);
        details.setOnClickListener(v -> openDetails());
        card.addView(details, new LinearLayout.LayoutParams(dp(62), dp(52)));
        text(page, getString(R.string.name), GRAY, 14, 37, true);
        fields[0] = input(page, R.id.editor, getString(R.string.enter_name), InputType.TYPE_CLASS_TEXT);
        text(page, getString(R.string.phone), GRAY, 14, 37, true);
        fields[1] = input(page, R.id.phone, getString(R.string.phone_hint), InputType.TYPE_CLASS_PHONE);
        text(page, getString(R.string.email), GRAY, 14, 37, true);
        fields[2] = input(page, R.id.email, getString(R.string.email_hint), InputType.TYPE_CLASS_TEXT
                | InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS);
        LinearLayout actions = row(page, 72);
        sample = button(actions, R.id.rename, getString(R.string.sample), BLUE, PALE, this::sample);
        gap(actions);
        save = button(actions, R.id.add, getString(R.string.save), WHITE, BLUE, this::save);
        LinearLayout tools = row(page, 55);
        mark = button(tools, R.id.star, getString(R.string.star), BLUE, WHITE, this::star);
        gap(tools);
        find = button(tools, R.id.find, getString(R.string.find), BLUE, WHITE, this::lookup);
        gap(tools);
        remove = button(tools, R.id.remove, getString(R.string.remove), RED, 0xffffe9eb, this::remove);
        LinearLayout guard = row(page, 57);
        cancel = button(guard, R.id.cancel, getString(R.string.cancel), GRAY, WHITE, () -> {
            confirming = false;
            status.setText(getString(R.string.kept));
            controls();
        });
        text(page, getString(R.string.help), GRAY, 13, 32, false);
        setContentView(page);
    }

    private void controls() {
        boolean active = pending == null;
        for (EditText field : fields) field.setEnabled(active && !confirming);
        for (TextView action : new TextView[]{sample, save, mark, find, remove}) {
            boolean allowed = active && (contact != 0 || action == save || action == sample)
                    && (!confirming || action == remove);
            action.setEnabled(allowed);
            action.setAlpha(allowed ? 1 : 0.4f);
        }
        sample.setText(contact == 0 ? getString(R.string.sample) : getString(R.string.change));
        save.setText(contact == 0 ? getString(R.string.save) : getString(R.string.update));
        mark.setText(favorite ? getString(R.string.unstar) : getString(R.string.star));
        remove.setText(confirming ? getString(R.string.confirm) : getString(R.string.remove));
        cancel.setVisibility(confirming ? View.VISIBLE : View.INVISIBLE);
        details.setVisibility(contact == 0 ? View.GONE : View.VISIBLE);
        details.setEnabled(active && !confirming);
        details.setAlpha(details.isEnabled() ? 1 : 0.4f);
    }

    private void openDetails() {
        if (pending != null || contact == 0 || confirming) return;
        Uri saved = ContentUris.withAppendedId(Contacts.CONTENT_URI, contact);
        startActivity(new Intent(Intent.ACTION_VIEW, saved, this, DetailActivity.class)
                .putExtra("starred", favorite));
    }

    private void sample() {
        if (contact == 0) {
            fields[0].setText("林夏");
            fields[1].setText("+1 202 555 0142");
            fields[2].setText("lin@example.org");
        } else {
            fields[0].setText("林小夏");
            if ("+1 202 555 0142".contentEquals(fields[1].getText()))
                fields[1].setText("+1 (202) 555-0117");
        }
        status.setText(getString(R.string.unsaved));
    }

    private void verifyProfile() throws Exception {
        PackageManager pm = getPackageManager();
        ProviderInfo provider = pm.resolveContentProvider(ContactsContract.AUTHORITY, 0);
        AppOpsManager ops = getSystemService(AppOpsManager.class);
        if (provider == null || provider.exported || provider.applicationInfo.uid != Process.myUid()
                || AccountManager.get(this).getAccounts().length != 0
                || checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_DENIED
                || checkSelfPermission(Manifest.permission.READ_PHONE_STATE) != PackageManager.PERMISSION_DENIED)
            throw new IllegalStateException("Unexpected provider or device access");
        for (String permission : new String[]{Manifest.permission.READ_CONTACTS,
                Manifest.permission.WRITE_CONTACTS, Manifest.permission.GET_ACCOUNTS}) {
            if (pm.checkPermission(permission, getPackageName()) != PackageManager.PERMISSION_GRANTED
                    || pm.checkPermission(permission, "org.example.other") != PackageManager.PERMISSION_DENIED
                    || ops.unsafeCheckOpNoThrow(AppOpsManager.permissionToOp(permission),
                            Process.myUid(), getPackageName()) != AppOpsManager.MODE_ALLOWED)
                throw new IllegalStateException("Permission and AppOps disagree");
        }
        RoleManager roles = getSystemService(RoleManager.class);
        TextServicesManager text = getSystemService(TextServicesManager.class);
        if (roles == null || roles.isRoleAvailable(RoleManager.ROLE_DIALER)
                || roles.isRoleHeld(RoleManager.ROLE_DIALER) || text == null
                || text.isSpellCheckerEnabled() || text.getCurrentSpellCheckerInfo() != null
                || !text.getEnabledSpellCheckerInfos().isEmpty())
            throw new IllegalStateException("Unexpected dialer role or spelling provider");
        Log.i(TAG, "ADDRESS_SERVICES dialer=0 held=0 spelling=0 providers=0");
        // Only matching, data-free subscriptions may receive sticky power state.
        IntentFilter filter = new IntentFilter(Intent.ACTION_BATTERY_CHANGED);
        filter.addCategory(Intent.CATEGORY_DEFAULT);
        if (registerReceiver(null, filter) == null) throw new IllegalStateException("Missing power state");
        filter.addDataScheme("content");
        filter.addDataAuthority(ContactsContract.AUTHORITY, null);
        filter.addDataPath("/contacts", android.os.PatternMatcher.PATTERN_PREFIX);
        filter.addDataType("vnd.android.cursor.item/*");
        if (registerReceiver(null, filter) != null) throw new IllegalStateException("Mismatched power state");
        ShortcutManager shortcuts = getSystemService(ShortcutManager.class);
        shortcuts.disableShortcuts(Collections.singletonList("card"), "Unavailable");
        shortcuts.enableShortcuts(Collections.singletonList("card"));
        if (!shortcuts.getDynamicShortcuts().isEmpty()) throw new IllegalStateException("Unexpected shortcut");
        // A deliberately failed delete must roll back its earlier insert.
        ArrayList<ContentProviderOperation> rollback = new ArrayList<>();
        rollback.add(ContentProviderOperation.newInsert(RawContacts.CONTENT_URI)
                .withValue(RawContacts.ACCOUNT_TYPE, null).build());
        rollback.add(ContentProviderOperation.newDelete(ContentUris.withAppendedId(RawContacts.CONTENT_URI, 999))
                .withExpectedCount(1).build());
        try {
            getContentResolver().applyBatch(ContactsContract.AUTHORITY, rollback);
            throw new IllegalStateException("Expected a failed contact batch");
        } catch (OperationApplicationException expected) {
            try (Cursor list = getContentResolver().query(RawContacts.CONTENT_URI,
                    new String[]{RawContacts._ID}, null, null, null)) {
                if (list == null || list.getCount() != 0) throw new IllegalStateException("Partial batch");
            }
        }
        Log.i(TAG, "ADDRESS_READY empty=1 rollback=1 permissions=1 accounts=0");
    }

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        layout();
        try {
            verifyProfile();
        } catch (Exception failure) {
            throw new IllegalStateException("Temporary address book unavailable", failure);
        }
        getContentResolver().registerContentObserver(Contacts.CONTENT_URI, true, observer);
        refresh("empty");
        controls();
    }

    @Override protected void onDestroy() {
        getContentResolver().unregisterContentObserver(observer);
        super.onDestroy();
    }

    private void save() {
        String name = fields[0].getText().toString().trim();
        if (name.isEmpty()) {
            status.setText(getString(R.string.enter_name));
            return;
        }
        ArrayList<ContentProviderOperation> rows = new ArrayList<>();
        if (contact == 0) rows.add(ContentProviderOperation.newInsert(RawContacts.CONTENT_URI)
                .withValue(RawContacts.ACCOUNT_TYPE, null).withValue(RawContacts.ACCOUNT_NAME, null).build());
        for (int i = 0; i < fields.length; ++i) {
            String value = fields[i].getText().toString().trim();
            ContentProviderOperation.Builder op;
            if (contact == 0) {
                op = ContentProviderOperation.newInsert(Data.CONTENT_URI).withValueBackReference(Data.RAW_CONTACT_ID, 0)
                        .withValue(Data.MIMETYPE, TYPES[i]);
            } else {
                op = ContentProviderOperation.newUpdate(ContentUris.withAppendedId(Data.CONTENT_URI, ids[i]))
                        .withExpectedCount(1);
            }
            rows.add(op.withValue(Data.DATA1, value).build());
        }
        pending = contact == 0 ? "insert" : "update";
        controls();
        try {
            ContentProviderResult[] results = getContentResolver().applyBatch(ContactsContract.AUTHORITY, rows);
            if (results.length != rows.size()) throw new IllegalStateException("Incomplete address book write");
        } catch (OperationApplicationException | RemoteException error) {
            throw new IllegalStateException("Could not save local contact", error);
        }
    }

    private void lookup() {
        String needle = fields[0].getText().toString().trim();
        Uri uri = Uri.withAppendedPath(Contacts.CONTENT_FILTER_URI, Uri.encode(needle));
        try (Cursor match = getContentResolver().query(uri, new String[]{Contacts._ID}, null, null, null)) {
            if (match == null || !match.moveToFirst() || match.getLong(0) != contact) {
                status.setText(getString(R.string.missing));
                return;
            }
        }
        refresh("find");
        Log.i(TAG, "ADDRESS_SEARCH match=1 fields=3");
    }

    private void star() {
        pending = "star";
        controls();
        ContentValues values = new ContentValues();
        values.put(Contacts.STARRED, favorite ? 0 : 1);
        if (getContentResolver().update(ContentUris.withAppendedId(Contacts.CONTENT_URI, contact),
                values, null, null) != 1) throw new IllegalStateException("Favorite not saved");
    }

    private void remove() {
        if (!confirming) {
            confirming = true;
            status.setText(getString(R.string.delete_prompt));
            controls();
            return;
        }
        confirming = false;
        pending = "delete";
        controls();
        if (getContentResolver().delete(ContentUris.withAppendedId(Contacts.CONTENT_URI, contact),
                null, null) != 1) throw new IllegalStateException("Delete failed");
    }

    private void checkNumber(String number, boolean present) {
        if (number == null || number.isEmpty() || number.equals("+")) return;
        Uri lookup = Uri.withAppendedPath(ContactsContract.PhoneLookup.CONTENT_FILTER_URI, Uri.encode(number));
        try (Cursor matches = getContentResolver().query(lookup, new String[]{ContactsContract.PhoneLookup._ID,
                ContactsContract.PhoneLookup.NORMALIZED_NUMBER}, null, null, null)) {
            if (matches == null || matches.getCount() != (present ? 1 : 0)
                    || (present && (!matches.moveToFirst() || matches.getLong(0) != contact
                    || !number.equals(matches.getString(1)))))
                throw new IllegalStateException("Incorrect number lookup");
        }
    }

    private void refresh(String event) {
        ContentResolver resolver = getContentResolver();
        try (Cursor list = resolver.query(Contacts.CONTENT_URI, new String[]{Contacts._ID, Contacts.DISPLAY_NAME,
                Contacts.STARRED, Contacts.HAS_PHONE_NUMBER, Contacts.LOOKUP_KEY}, null, null, Contacts.SORT_KEY_PRIMARY)) {
            if (list == null || list.getCount() > 1) throw new IllegalStateException("Unexpected contacts");
            try (Cursor counts = resolver.query(Contacts.CONTENT_URI, new String[]{Contacts._COUNT},
                    Contacts.IN_VISIBLE_GROUP + "=1", null, null)) {
                if (counts == null || counts.getCount() != 1 || !counts.moveToFirst()
                        || counts.getLong(counts.getColumnIndexOrThrow(Contacts._COUNT)) != list.getCount())
                    throw new IllegalStateException("Incorrect visible contact count");
            }
            if (!list.moveToFirst()) {
                if (!event.equals("empty") && !event.equals("delete")) throw new IllegalStateException("Lost contact");
                try (Cursor data = resolver.query(Data.CONTENT_URI, new String[]{Data._ID}, null, null, null)) {
                    if (data == null || data.getCount() != 0) throw new IllegalStateException("Orphaned data");
                }
                checkNumber(savedNumber, false);
                savedNumber = null;
                contact = 0;
                favorite = false;
                avatar.setText("＋");
                person.setText(getString(R.string.none));
                status.setText(event.equals("delete") ? getString(R.string.deleted) : getString(R.string.start));
                for (EditText field : fields) field.setText("");
                return;
            }
            contact = list.getLong(0);
            String name = list.getString(1);
            favorite = list.getInt(2) == 1;
            if (name == null || name.isEmpty() || list.getString(4) == null)
                throw new IllegalStateException("Missing name or lookup key");
            boolean[] seen = new boolean[3];
            try (Cursor data = resolver.query(Data.CONTENT_URI, new String[]{Data._ID, Data.MIMETYPE, Data.DATA1},
                    Data.CONTACT_ID + "=?", new String[]{Long.toString(contact)}, Data._ID + " ASC")) {
                while (data.moveToNext()) {
                    for (int i = 0; i < TYPES.length; ++i) {
                        if (!TYPES[i].equals(data.getString(1))) continue;
                        if (seen[i]) throw new IllegalStateException("Duplicate contact data");
                        ids[i] = data.getLong(0);
                        seen[i] = true;
                        fields[i].setText(data.getString(2));
                    }
                }
            }
            if (!seen[0] || !seen[1] || !seen[2] || !name.contentEquals(fields[0].getText())
                    || list.getInt(3) != (fields[1].length() > 0 ? 1 : 0))
                throw new IllegalStateException("Incomplete provider result");
            String phone = fields[1].getText().toString();
            String number = phone.matches("[+0-9 ().-]+") ? PhoneNumberUtils.normalizeNumber(phone) : "";
            if (!number.equals(savedNumber)) checkNumber(savedNumber, false);
            checkNumber(number, true);
            savedNumber = number;
            avatar.setText(name.substring(0, name.offsetByCodePoints(0, 1)));
            person.setText(name);
            status.setText(event.equals("find") ? getString(R.string.loaded) : favorite ? getString(R.string.favorited) : getString(R.string.saved));
        }
    }
}
