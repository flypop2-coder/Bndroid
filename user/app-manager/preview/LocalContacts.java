package org.bndroid.preview;

import android.Manifest;
import android.content.ContentProvider;
import android.content.ContentProviderOperation;
import android.content.ContentProviderResult;
import android.content.ContentValues;
import android.content.Context;
import android.content.OperationApplicationException;
import android.content.pm.PackageManager;
import android.content.pm.ProviderInfo;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.os.Process;
import android.provider.ContactsContract;
import android.util.Log;

import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.List;

/** A new, session-local contacts provider in the app process. Never exported or synced. */
public final class LocalContacts extends ContentProvider {
    private static final String TAG = "bndroid-preview";
    private final boolean writable;
    private ContactStore store;
    private boolean dirty;

    private LocalContacts(boolean writable) {
        this.writable = writable;
    }

    static void install(Context context, ProviderInfo info, int grants, String digest, boolean traceSearch) {
        if (info == null || !LocalContacts.class.getName().equals(info.name) || info.exported
                || !ContactsContract.AUTHORITY.equals(info.authority) || info.applicationInfo.uid != Process.myUid()
                || !context.getPackageName().equals(info.packageName) || (grants & 1) == 0 || (grants & ~7) != 0)
            throw new IllegalStateException("Invalid address book profile");
        String[] permissions = {Manifest.permission.READ_CONTACTS, Manifest.permission.WRITE_CONTACTS,
                Manifest.permission.GET_ACCOUNTS};
        for (int i = 0; i < permissions.length; ++i) {
            if ((context.checkSelfPermission(permissions[i]) == PackageManager.PERMISSION_GRANTED)
                    != ((grants & (1 << i)) != 0))
                throw new IllegalStateException("Inconsistent address book grants");
        }
        int initial;
        try {
            // The real ContentResolver acquires this transport through the
            // current ActivityThread. No additional process or remote publication.
            LocalContacts local = new LocalContacts((grants & 2) != 0);
            local.attachInfo(context, info);
            initial = ContactImport.load(local.store, digest);
            local.store.traceSearch = traceSearch;
            Object transport = ContentProvider.class.getMethod("getIContentProvider").invoke(local);
            Class<?> holder = Class.forName("android.app.ContentProviderHolder");
            Object record = holder.getConstructor(ProviderInfo.class).newInstance(info);
            holder.getField("provider").set(record, transport);
            holder.getField("noReleaseNeeded").setBoolean(record, true);
            Class<?> type = Class.forName("android.app.ActivityThread");
            Object thread = type.getMethod("currentActivityThread").invoke(null);
            Method install = type.getDeclaredMethod("installProvider", Context.class, holder,
                    ProviderInfo.class, boolean.class, boolean.class, boolean.class);
            install.setAccessible(true);
            if (install.invoke(thread, context, record, info, false, true, true) != record)
                throw new IllegalStateException("Temporary provider registration failed");
        } catch (ReflectiveOperationException failure) {
            throw new IllegalStateException("Could not install address book", failure);
        }
        Log.i(TAG, "PREVIEW_CONTACTS_READY grants=" + grants + " initial=" + initial);
    }

    @Override public boolean onCreate() {
        store = new ContactStore();
        return true;
    }

    @Override public String getType(Uri uri) {
        List<String> path = ContactStore.path(uri);
        boolean item = path.size() == 2 && path.get(1).matches("[0-9]+");
        switch (path.get(0)) {
            case "contacts":
                if (path.size() >= 3 && path.get(path.size() - 1).equals("data"))
                    return ContactsContract.Data.CONTENT_TYPE;
                if (path.size() >= 3 && path.get(path.size() - 1).equals("entities"))
                    return ContactsContract.RawContactsEntity.CONTENT_TYPE;
                return item || path.size() >= 3 && "lookup".equals(path.get(1))
                        ? ContactsContract.Contacts.CONTENT_ITEM_TYPE : ContactsContract.Contacts.CONTENT_TYPE;
            case "raw_contacts": return item ? ContactsContract.RawContacts.CONTENT_ITEM_TYPE
                    : ContactsContract.RawContacts.CONTENT_TYPE;
            case "phone_lookup": case "phone_lookup_enterprise":
                return ContactsContract.CommonDataKinds.Phone.CONTENT_TYPE;
            case "data_enterprise":
            case "data":
                if (path.size() > 1 && path.get(1).equals("phones"))
                    return ContactsContract.CommonDataKinds.Phone.CONTENT_TYPE;
                if (path.size() > 1 && path.get(1).equals("emails"))
                    return ContactsContract.CommonDataKinds.Email.CONTENT_TYPE;
                if (item) {
                    try (Cursor row = store.query(uri, new String[]{"mimetype"}, null, null, null)) {
                        return row.moveToFirst() ? row.getString(0) : null;
                    }
                }
                return ContactsContract.Data.CONTENT_TYPE;
            case "groups": return item ? ContactsContract.Groups.CONTENT_ITEM_TYPE
                    : ContactsContract.Groups.CONTENT_TYPE;
            case "provider_status": return "vnd.android.cursor.dir/provider_status";
            default: return null;
        }
    }

    @Override public synchronized Cursor query(Uri uri, String[] projection, String selection,
                                               String[] args, String sortOrder) {
        Cursor result = store.query(uri, projection, selection, args, sortOrder);
        try {
            result.setNotificationUri(getContext().getContentResolver(), ContactsContract.AUTHORITY_URI);
            return result;
        } catch (RuntimeException error) {
            result.close();
            throw error;
        }
    }

    @Override public Bundle call(String method, String arg, Bundle extras) {
        Bundle result = new Bundle();
        switch (method) {
            case "queryDefaultAccountForNewContacts":
                result.putInt("key_default_account_state", 2); // DEFAULT_ACCOUNT_STATE_LOCAL
                break;
            case "queryDefaultAccount":
                result.putParcelable("key_default_account", null);
                break;
            case "querySimAccounts":
                result.putParcelableArrayList("key_sim_accounts", new ArrayList<>());
                break;
            case "queryEligibleDefaultAccounts":
                result.putParcelableArrayList("key_eligible_default_accounts", new ArrayList<>());
                break;
            default: return null;
        }
        return result;
    }

    private void checkWrite() {
        // Android bypasses manifest provider checks for the same UID.
        if (!writable) throw new SecurityException("Temporary address book is read-only");
    }

    private void begin() {
        checkWrite();
        store.db.beginTransaction();
    }

    private void end(boolean outer, boolean success) {
        try {
            if (success) store.db.setTransactionSuccessful();
        } finally {
            store.db.endTransaction();
        }
        if (outer) {
            boolean notify = success && dirty;
            dirty = false;
            if (notify) getContext().getContentResolver().notifyChange(ContactsContract.AUTHORITY_URI, null, 0);
        }
    }

    @Override public synchronized Uri insert(Uri uri, ContentValues values) {
        boolean outer = !store.db.inTransaction(), success = false;
        begin();
        try {
            Uri result = store.insert(uri, values);
            dirty = success = true;
            return result;
        } finally {
            end(outer, success);
        }
    }

    @Override public int delete(Uri uri, String selection, String[] args) {
        return change(uri, null, selection, args);
    }

    @Override public int update(Uri uri, ContentValues values, String selection, String[] args) {
        if (values == null || values.size() == 0) throw new IllegalArgumentException("Missing contact update");
        return change(uri, values, selection, args);
    }

    private synchronized int change(Uri uri, ContentValues values, String selection, String[] args) {
        boolean outer = !store.db.inTransaction(), success = false;
        begin();
        try {
            int count = store.change(uri, values, selection, args);
            dirty |= count > 0;
            success = true;
            return count;
        } finally {
            end(outer, success);
        }
    }

    @Override public synchronized ContentProviderResult[] applyBatch(ArrayList<ContentProviderOperation> ops)
            throws OperationApplicationException {
        if (ops.size() > 128 || store.db.inTransaction())
            throw new OperationApplicationException("Invalid contacts batch");
        for (ContentProviderOperation op : ops) {
            if (op.isExceptionAllowed() || op.isCall())
                throw new OperationApplicationException("Expected an atomic contact batch");
        }
        boolean success = false;
        begin();
        try {
            ContentProviderResult[] results = super.applyBatch(ops);
            success = true;
            return results;
        } finally {
            end(true, success);
        }
    }

    @Override public synchronized int bulkInsert(Uri uri, ContentValues[] rows) {
        if (rows.length > 128 || store.db.inTransaction()) throw new IllegalArgumentException("Invalid batch");
        boolean success = false;
        begin();
        try {
            for (ContentValues row : rows) store.insert(uri, row);
            dirty = rows.length > 0;
            success = true;
            return rows.length;
        } finally {
            end(true, success);
        }
    }
}
