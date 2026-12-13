package org.bndroid.preview;

import android.content.ContentValues;
import android.database.Cursor;
import android.database.sqlite.SQLiteDatabase;
import android.database.sqlite.SQLiteQueryBuilder;
import android.net.Uri;
import android.os.Bundle;
import android.telephony.PhoneNumberUtils;
import android.util.Log;
import android.provider.ContactsContract;
import android.provider.ContactsContract.CommonDataKinds;
import android.text.TextUtils;

import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** One process-local address book. No aggregation, sync, SIM or remote accounts. */
final class ContactStore {
    static final String PHONE = CommonDataKinds.Phone.CONTENT_ITEM_TYPE;
    static final String EMAIL = CommonDataKinds.Email.CONTENT_ITEM_TYPE;
    static final String NAME = CommonDataKinds.StructuredName.CONTENT_ITEM_TYPE;
    private static final String POSTAL = CommonDataKinds.StructuredPostal.CONTENT_ITEM_TYPE;
    private static final String COMMON =
            "contact_id,display_name,display_name_alt,sort_key,sort_key_alt,lookup,starred,pinned," +
            "has_phone_number,photo_id,photo_file_id,photo_uri,photo_thumb_uri,custom_ringtone," +
            "send_to_voicemail,in_visible_group,display_name_source,phonetic_name,phonetic_name_style," +
            "contact_last_updated_timestamp,is_user_profile,contact_status,contact_presence," +
            "times_contacted,last_time_contacted,name_raw_contact_id,phonebook_label,phonebook_bucket," +
            "phonebook_label_alt,phonebook_bucket_alt,contact_chat_capability,contact_status_ts," +
            "contact_status_res_package,contact_status_label,contact_status_icon";
    private static final String RAW =
            "account_name,account_type,data_set,account_type_and_data_set,sourceid,version,dirty,deleted," +
            "aggregation_mode,raw_contact_is_user_profile,raw_contact_is_read_only,metadata_dirty," +
            "sync1,sync2,sync3,sync4";
    final SQLiteDatabase db = SQLiteDatabase.create(null);
    private final Map<String, Map<String, String>> fields = new HashMap<>();
    private final long started = System.currentTimeMillis();
    boolean traceSearch;

    ContactStore() {
        db.setForeignKeyConstraintsEnabled(true);
        db.execSQL("CREATE TABLE raw(_id INTEGER PRIMARY KEY AUTOINCREMENT, starred INTEGER DEFAULT 0," +
                "pinned INTEGER DEFAULT 0,custom_ringtone TEXT,send_to_voicemail INTEGER DEFAULT 0," +
                "sourceid TEXT,version INTEGER DEFAULT 1,dirty INTEGER DEFAULT 1,aggregation_mode INTEGER DEFAULT 0," +
                "sync1 TEXT,sync2 TEXT,sync3 TEXT,sync4 TEXT,changed INTEGER NOT NULL)");
        db.execSQL("CREATE TABLE items(_id INTEGER PRIMARY KEY AUTOINCREMENT, raw_contact_id INTEGER NOT NULL " +
                "REFERENCES raw(_id) ON DELETE CASCADE, mimetype TEXT NOT NULL, is_primary INTEGER DEFAULT 0," +
                "is_super_primary INTEGER DEFAULT 0, data_version INTEGER DEFAULT 1, res_package TEXT," +
                "data1 TEXT,data2 TEXT,data3 TEXT,data4 TEXT,data5 TEXT,data6 TEXT,data7 TEXT,data8 TEXT," +
                "data9 TEXT,data10 TEXT,data11 TEXT,data12 TEXT,data13 TEXT,data14 TEXT,data15 BLOB," +
                "data_sync1 TEXT,data_sync2 TEXT,data_sync3 TEXT,data_sync4 TEXT)");
        db.execSQL("CREATE INDEX owner_kind ON items(raw_contact_id,mimetype)");
        // A local RawContact owns one stable aggregate. Prefer an assigned
        // display name, then the first phone or email when a name is absent.
        db.execSQL("CREATE VIEW identity_rows AS SELECT r.*, " +
                "coalesce((SELECT coalesce(nullif(data1,''),nullif(trim(coalesce(data2,'') || ' ' || " +
                "coalesce(data3,'')),'')) FROM items WHERE raw_contact_id=r._id AND mimetype='" + NAME +
                "' ORDER BY is_super_primary DESC,is_primary DESC,_id LIMIT 1)," +
                "(SELECT data1 FROM items WHERE raw_contact_id=r._id AND mimetype IN ('" + PHONE + "','" +
                EMAIL + "') ORDER BY is_super_primary DESC,is_primary DESC,_id LIMIT 1),'') AS label," +
                "exists(SELECT 1 FROM items WHERE raw_contact_id=r._id AND mimetype='" + PHONE +
                "' AND length(data1)>0) AS phone FROM raw r");
        db.execSQL("CREATE VIEW identities AS SELECT _id AS contact_id,label AS display_name," +
                "label AS display_name_alt,label AS sort_key,label AS sort_key_alt,'local-' || _id AS lookup," +
                "starred,pinned,phone AS has_phone_number,NULL AS photo_id,NULL AS photo_file_id," +
                "NULL AS photo_uri,NULL AS photo_thumb_uri,custom_ringtone,send_to_voicemail,1 AS in_visible_group," +
                "40 AS display_name_source,NULL AS phonetic_name,0 AS phonetic_name_style," +
                "changed AS contact_last_updated_timestamp,0 AS is_user_profile,NULL AS contact_status," +
                "NULL AS contact_presence,0 AS contact_chat_capability,NULL AS contact_status_ts," +
                "NULL AS contact_status_res_package,NULL AS contact_status_label,NULL AS contact_status_icon," +
                "0 AS times_contacted,0 AS last_time_contacted,_id AS name_raw_contact_id," +
                "upper(substr(label,1,1)) AS phonebook_label,0 AS phonebook_bucket," +
                "upper(substr(label,1,1)) AS phonebook_label_alt,0 AS phonebook_bucket_alt," +
                "NULL AS account_name,NULL AS account_type,NULL AS data_set,NULL AS account_type_and_data_set," +
                "sourceid,version,dirty,0 AS deleted,aggregation_mode,0 AS raw_contact_is_user_profile," +
                "0 AS raw_contact_is_read_only,0 AS metadata_dirty,sync1,sync2,sync3,sync4 FROM identity_rows");
        db.execSQL("CREATE VIEW contacts AS SELECT contact_id AS _id," + COMMON +
                ",display_name AS snippet FROM identities");
        db.execSQL("CREATE VIEW raw_contacts AS SELECT contact_id AS _id," + COMMON + "," + RAW + " FROM identities");
        db.execSQL("CREATE VIEW data AS SELECT i.*,c.*,i.data1 AS number,i.data4 AS normalized_number," +
                "i.data1 AS address,i.data2 AS type,i.data3 AS label,NULL AS group_sourceid,i.data1 AS snippet," +
                "0 AS is_read_only,0 AS carrier_presence,0 AS times_used,0 AS last_time_used," +
                "NULL AS preferred_phone_account_component_name,NULL AS preferred_phone_account_id," +
                "NULL AS mode,NULL AS chat_capability,NULL AS status,NULL AS status_ts," +
                "NULL AS status_res_package,NULL AS status_label,NULL AS status_icon " +
                "FROM items i JOIN identities c ON c.contact_id=i.raw_contact_id");
        // PhoneLookup._ID is the aggregate ID, not the ID of the Data row.
        db.execSQL("CREATE VIEW phone_lookup AS SELECT c.contact_id AS _id,c.*,i._id AS data_id," +
                "i.data1 AS number,i.data4 AS normalized_number,i.data2 AS type,i.data3 AS label," +
                "0 AS is_sip_number FROM items i JOIN identities c ON c.contact_id=i.raw_contact_id " +
                "WHERE i.mimetype=" + literal(PHONE));
        db.execSQL("CREATE VIEW entities AS SELECT c.contact_id AS _id,c.*,i._id AS data_id,i.raw_contact_id," +
                "i.mimetype,i.is_primary,i.is_super_primary,i.data_version,i.res_package," +
                "i.data1,i.data2,i.data3,i.data4,i.data5,i.data6,i.data7,i.data8,i.data9,i.data10,i.data11," +
                "i.data12,i.data13,i.data14,i.data15,i.data_sync1,i.data_sync2,i.data_sync3,i.data_sync4," +
                "0 AS is_read_only,0 AS carrier_presence,0 AS times_used,0 AS last_time_used," +
                "NULL AS preferred_phone_account_component_name,NULL AS preferred_phone_account_id," +
                "NULL AS mode,NULL AS chat_capability,NULL AS status,NULL AS status_ts," +
                "NULL AS status_res_package,NULL AS status_label,NULL AS status_icon," +
                "NULL AS group_sourceid,NULL AS presence_data_id " +
                "FROM identities c LEFT JOIN items i ON c.contact_id=i.raw_contact_id");
        db.execSQL("CREATE VIEW provider_status AS SELECT 1 AS _id,CASE WHEN exists(SELECT 1 FROM raw)" +
                " THEN 0 ELSE 2 END AS status," + started + " AS database_creation_timestamp");
        db.execSQL("CREATE VIEW directories AS SELECT 0 AS _id,'Local' AS displayName, " +
                "'com.android.contacts' AS authority,NULL AS accountName,NULL AS accountType," +
                "'android' AS packageName,0 AS typeResourceId,0 AS exportSupport,0 AS shortcutSupport,0 AS photoSupport");
        db.execSQL("CREATE VIEW groups AS SELECT 0 AS _id,NULL AS account_name,NULL AS account_type," +
                "NULL AS data_set,NULL AS sourceid,NULL AS title,0 AS title_res,NULL AS notes,0 AS system_id," +
                "0 AS group_visible,0 AS auto_add,0 AS favorites,0 AS deleted,0 AS dirty,0 AS version," +
                "0 AS should_sync,0 AS group_is_read_only,0 AS summ_count,0 AS summ_phones," +
                "NULL AS sync1,NULL AS sync2,NULL AS sync3,NULL AS sync4,0 AS group_count_per_account WHERE 0");
        db.execSQL("CREATE VIEW settings AS SELECT 0 AS _id,NULL AS account_name,NULL AS account_type," +
                "NULL AS data_set,1 AS ungrouped_visible,0 AS should_sync,0 AS any_unsynced," +
                "(SELECT count(*) FROM raw) AS summ_count,(SELECT count(*) FROM contacts WHERE has_phone_number) AS summ_phones");
        db.execSQL("CREATE VIEW deleted_contacts AS SELECT 0 AS _id,0 AS contact_id,0 AS contact_deleted_timestamp WHERE 0");
        db.execSQL("CREATE VIEW accounts AS SELECT 0 AS _id,NULL AS account_name,NULL AS account_type,NULL AS data_set WHERE 0");
        for (String table : new String[]{"raw", "items", "contacts", "raw_contacts", "data", "phone_lookup", "entities",
                "provider_status", "directories", "groups", "settings", "deleted_contacts", "accounts"}) {
            LinkedHashMap<String, String> columns = new LinkedHashMap<>();
            try (Cursor cursor = db.rawQuery("SELECT * FROM " + table + " LIMIT 0", null)) {
                for (String name : cursor.getColumnNames()) columns.put(name, name);
            }
            fields.put(table, columns);
        }
    }

    private static String literal(String text) {
        return android.database.DatabaseUtils.sqlEscapeString(text);
    }

    private static long id(String text) {
        if (!text.matches("[1-9][0-9]{0,17}")) throw new IllegalArgumentException("Invalid local contact ID");
        return Long.parseLong(text);
    }

    private SQLiteQueryBuilder builder(String table) {
        SQLiteQueryBuilder sql = new SQLiteQueryBuilder();
        sql.setTables(table);
        sql.setStrict(true);
        sql.setStrictGrammar(true);
        sql.setStrictColumns(true);
        sql.setProjectionMap(fields.get(table));
        return sql;
    }

    static List<String> path(Uri uri) {
        if (!"content".equals(uri.getScheme()) || !ContactsContract.AUTHORITY.equals(uri.getAuthority())
                || uri.toString().length() > 1024 || uri.getPath() == null || uri.getPath().indexOf(0) >= 0
                || uri.getPathSegments().isEmpty())
            throw new IllegalArgumentException("Invalid local contacts URI");
        return uri.getPathSegments();
    }

    private static String kind(String path) {
        switch (path) {
            case "phones": return PHONE;
            case "emails": return EMAIL;
            case "postals": return POSTAL;
            default: return null;
        }
    }

    private static String filter(String value) {
        if (value.indexOf(0) >= 0) throw new IllegalArgumentException("Invalid contact search");
        String needle = literal(value.toLowerCase(java.util.Locale.ROOT));
        String phone = normalized(value);
        String digits = phone.isEmpty() ? "" : " OR (mimetype=" + literal(PHONE)
                + " AND instr(data4," + literal(phone) + ")>0)";
        return "(instr(lower(display_name)," + needle + ")>0 OR contact_id IN " +
                "(SELECT raw_contact_id FROM items WHERE instr(lower(data1)," + needle + ")>0" + digits + "))";
    }

    private static String normalized(String text) {
        if (text == null || !text.matches("[+0-9 ().-]+")) return "";
        String number = PhoneNumberUtils.normalizeNumber(text);
        return number.equals("+") ? "" : number;
    }

    private static final class Target {
        String table;
        String where;
        boolean record;
        boolean filtering;
        void search(String value) {
            filtering = true;
            add(filter(value));
        }
        Target(String table) { this.table = table; }
        void add(String condition) {
            where = where == null ? condition : where + " AND " + condition;
        }
    }

    private static boolean isFilter(String segment) {
        return "filter".equals(segment) || "filter_enterprise".equals(segment);
    }

    private Target queryTarget(Uri uri) {
        List<String> p = path(uri);
        String base = p.get(0), second = p.size() > 1 ? p.get(1) : "";
        Target target = new Target(base);
        int n = p.size();
        // The enterprise endpoints combine personal and managed data. Only
        // the personal, user-0 directory exists in this guest.
        switch (base) {
            case "contacts_corp":
                target.table = "contacts";
                target.add("0");
                break;
            case "contacts":
                if (second.equals("enterprise") && n == 2) break;
                if (isFilter(second) && n <= 3) {
                    if (n == 3) target.search(p.get(2));
                } else if (second.equals("lookup") && n >= 3 && n <= 5) {
                    // A lookup key identifies the aggregate. A supplied numeric
                    // ID is only a hint and may be stale. Apply the same key to
                    // child Data/Entity queries instead of returning every row.
                    String last = p.get(n - 1);
                    boolean child = n >= 4 && (last.equals("entities") || last.equals("data"));
                    if (n == 5 && !child) throw new IllegalArgumentException("Invalid contact lookup");
                    if (n == (child ? 5 : 4)) id(p.get(3));
                    if (child) target.table = last;
                    String key = p.get(2);
                    target.record = true;
                    if (!key.matches("local-[1-9][0-9]{0,17}")) target.add("0");
                    else target.add("contact_id=" + id(key.substring(6)));
                } else if (second.equals("strequent") && (n == 2
                        || ((n == 3 || n == 4) && p.get(2).equals("filter")))) {
                    target.add("starred=1");
                    if (uri.getBooleanQueryParameter("strequent_phone_only", false))
                        target.add("has_phone_number=1");
                    if (n == 4) target.search(p.get(3));
                } else if (second.equals("frequent") && n == 2) {
                    target.add("0"); // No usage history in this profile.
                } else if (n == 3 && ("data".equals(p.get(2)) || "entities".equals(p.get(2)))) {
                    target.table = p.get(2);
                    target.record = true;
                    target.add("contact_id=" + id(second));
                } else if (n == 2) {
                    target.record = true;
                    target.add("_id=" + id(second));
                } else if (n != 1) throw new IllegalArgumentException("Unsupported contact path");
                break;
            case "raw_contacts":
                if (n == 3 && ("data".equals(p.get(2)) || "entity".equals(p.get(2)))) {
                    target.table = "data".equals(p.get(2)) ? "data" : "entities";
                    target.add("contact_id=" + id(second));
                } else if (n == 2) target.add("_id=" + id(second));
                else if (n != 1) throw new IllegalArgumentException("Unsupported raw contact path");
                break;
            case "data_enterprise":
            case "data":
                target.table = "data";
                if (kind(second) != null || second.equals("contactables") || second.equals("callables")) {
                    if (second.equals("contactables"))
                        target.add("mimetype IN (" + literal(PHONE) + "," + literal(EMAIL) + ")");
                    else if (second.equals("callables"))
                        target.add("mimetype IN (" + literal(PHONE) + ","
                                + literal(CommonDataKinds.SipAddress.CONTENT_ITEM_TYPE) + ")");
                    else target.add("mimetype=" + literal(kind(second)));
                    if ((n == 3 || n == 4) && isFilter(p.get(2))) {
                        if (n == 4) target.search(p.get(3));
                    } else if (n == 3) target.add("_id=" + id(p.get(2)));
                    else if (n != 2) throw new IllegalArgumentException("Unsupported data path");
                } else if (n == 2) target.add("_id=" + id(second));
                else if (n != 1) throw new IllegalArgumentException("Unsupported data path");
                break;
            case "phone_lookup_enterprise":
            case "phone_lookup":
                if (n != 2) throw new IllegalArgumentException("Missing phone");
                target.table = "phone_lookup";
                String phone = normalized(second);
                target.add(phone.isEmpty() ? "number=" + literal(second)
                        : "(number=" + literal(second) + " OR normalized_number=" + literal(phone) + ")");
                break;
            case "raw_contact_entities_corp":
                target.add("0");
                // Fall through to the same projection, with no work rows.
            case "raw_contact_entities":
                if (n != 1) throw new IllegalArgumentException("Unsupported raw entity path");
                target.table = "entities";
                break;
            case "profile": target.table = "contacts"; target.add("0"); break;
            case "groups":
                if (second.equals("summary") && n == 2) break;
                if (n == 2) target.add("_id=" + id(second));
                else if (n != 1) throw new IllegalArgumentException("Unsupported group path");
                break;
            case "directories_enterprise":
            case "directories":
                target.table = "directories";
                if (n == 2) target.add("_id=" + ("0".equals(second) ? 0 : id(second)));
                else if (n != 1) throw new IllegalArgumentException("Unsupported directory path");
                break;
            case "provider_status": case "settings": case "deleted_contacts": case "accounts":
                if (n != 1) throw new IllegalArgumentException("Unsupported provider path");
                break;
            default:
                if (traceSearch && base.matches("[a-z_]{1,48}"))
                    Log.w("bndroid-preview", "PREVIEW_BOOK_UNSUPPORTED table=" + base);
                throw new IllegalArgumentException("Unsupported address book table");
        }
        String directory = uri.getQueryParameter("directory");
        if (directory != null && !"0".equals(directory)) target.add("0");
        return target;
    }

    Cursor query(Uri uri, String[] columns, String selection, String[] args, String order) {
        Target target = queryTarget(uri);
        SQLiteQueryBuilder sql = builder(target.table);
        if (target.where != null) sql.appendWhere(target.where);
        if (traceSearch && path(uri).get(0).equals("directories_enterprise"))
            Log.i("bndroid-preview", "PREVIEW_BOOK_DIRECTORIES personal=1 managed=0");
        if (columns != null && columns.length > 128) throw new IllegalArgumentException("Projection too large");
        // _count is an aggregate only when explicitly requested. Including
        // it in the default projection would collapse normal contact lists.
        if (columns != null && columns.length == 1 && "_count".equals(columns[0])) {
            Map<String, String> count = new LinkedHashMap<>(fields.get(target.table));
            count.put("_count", "COUNT(*) AS _count");
            sql.setProjectionMap(count);
        }
        if (order != null) order = order.replaceAll("(?i)COLLATE\\s+LOCALIZED\\b", "COLLATE NOCASE");
        String limit = uri.getQueryParameter("limit");
        if (limit != null && !limit.matches("[0-9]{1,4}")) throw new IllegalArgumentException("Invalid contact limit");
        if (traceSearch && columns != null) {
            for (String column : columns) {
                if (column != null && column.matches("[_a-zA-Z][_a-zA-Z0-9]{0,63}") && !column.equals("_count")
                        && !fields.get(target.table).containsKey(column))
                    Log.w("bndroid-preview", "PREVIEW_BOOK_COLUMN table=" + target.table + " column=" + column);
            }
        }
        Cursor result = sql.query(db, columns, selection, args, null, null, order, limit);
        try {
            if (target.table.equals("contacts") && uri.getBooleanQueryParameter(
                    ContactsContract.Contacts.EXTRA_ADDRESS_BOOK_INDEX, false)
                    && (columns == null || !java.util.Arrays.asList(columns).contains("_count")))
                setIndex(result, sql, selection, args, order, limit);
            if (traceSearch) {
                if (target.record)
                    Log.i("bndroid-preview", "PREVIEW_BOOK_RECORD table=" + target.table + " rows=" + result.getCount());
                Log.i("bndroid-preview", "PREVIEW_BOOK_QUERY table=" + target.table
                        + " filtered=" + (target.filtering ? 1 : 0) + " rows=" + result.getCount());
            }
            return result;
        } catch (RuntimeException error) {
            result.close();
            throw error;
        }
    }

    // Compute index sections with the same row order and restrictions, even if
    // the caller omits the display name and label from its own projection.
    private void setIndex(Cursor result, SQLiteQueryBuilder sql, String selection, String[] args,
                          String order, String limit) {
        String column = order != null && order.startsWith("sort_key_alt")
                ? "phonebook_label_alt" : "phonebook_label";
        java.util.ArrayList<String> labels = new java.util.ArrayList<>();
        int[] lengths = new int[256];
        try (Cursor index = sql.query(db, new String[]{column}, selection, args, null, null, order, limit)) {
            while (index.moveToNext()) {
                String label = index.getString(0);
                if (TextUtils.isEmpty(label) || !Character.isLetter(label.codePointAt(0))) label = "#";
                if (labels.isEmpty() || !label.equals(labels.get(labels.size() - 1))) labels.add(label);
                lengths[labels.size() - 1]++;
            }
        }
        Bundle extras = new Bundle();
        extras.putStringArray(ContactsContract.Contacts.EXTRA_ADDRESS_BOOK_INDEX_TITLES,
                labels.toArray(new String[0]));
        extras.putIntArray(ContactsContract.Contacts.EXTRA_ADDRESS_BOOK_INDEX_COUNTS,
                java.util.Arrays.copyOf(lengths, labels.size()));
        result.setExtras(extras);
    }

    private static void validate(ContentValues values) {
        if (values == null || values.size() > 32) throw new IllegalArgumentException("Invalid address book record");
        for (String key : values.keySet()) {
            Object value = values.get(key);
            if (value != null && !(value instanceof Number) && !(value instanceof Boolean)
                    && (!(value instanceof String) || ((String)value).length() > 1024))
                throw new IllegalArgumentException("Only scalar contact fields are supported");
        }
    }

    private ContentValues writable(ContentValues supplied, boolean raw, boolean insert) {
        validate(supplied);
        ContentValues values = new ContentValues(supplied);
        if (raw) {
            for (String key : new String[]{"account_name", "account_type", "data_set"}) {
                if (values.get(key) != null) throw new IllegalArgumentException("Only local contacts are supported");
                values.remove(key);
            }
            values.put("changed", System.currentTimeMillis());
        }
        for (String key : values.keySet()) {
            if (!fields.get(raw ? "raw" : "items").containsKey(key) || key.equals("_id")
                    || (!insert && (key.equals("mimetype") || key.equals("raw_contact_id"))))
                throw new IllegalArgumentException("Invalid address book column");
        }
        return values;
    }

    Uri insert(Uri uri, ContentValues values) {
        List<String> p = path(uri);
        boolean raw = "raw_contacts".equals(p.get(0));
        if (p.size() != 1 || (!raw && !"data".equals(p.get(0))))
            throw new IllegalArgumentException("Insert a local raw contact or data row");
        String table = raw ? "raw" : "items";
        if (android.database.DatabaseUtils.queryNumEntries(db, table) >= (raw ? 256 : 2048))
            throw new IllegalStateException("Temporary contacts capacity reached");
        ContentValues row = writable(values, raw, true);
        if (!raw && (TextUtils.isEmpty(row.getAsString("mimetype")) || row.getAsLong("raw_contact_id") == null))
            throw new IllegalArgumentException("Missing contact or MIME type");
        if (!raw && PHONE.equals(row.getAsString("mimetype")) && !row.containsKey("data4"))
            row.put("data4", normalized(row.getAsString("data1")));
        long result = db.insertOrThrow(table, null, row);
        if (!raw) touch("SELECT raw_contact_id FROM items WHERE _id=" + result);
        return android.content.ContentUris.withAppendedId(uri, result);
    }

    private void touch(String ownerIds) {
        db.execSQL("UPDATE raw SET version=version+1,changed=? WHERE _id IN (" + ownerIds + ")",
                new Object[]{System.currentTimeMillis()});
    }

    int change(Uri uri, ContentValues values, String selection, String[] args) {
        List<String> p = path(uri);
        String table = p.get(0);
        boolean raw = table.equals("raw_contacts") || table.equals("contacts");
        if ((!raw && !table.equals("data")) || p.size() > 2)
            throw new IllegalArgumentException("Unsupported address book change");
        SQLiteQueryBuilder sql = builder(table);
        if (p.size() == 2) sql.appendWhere("_id=" + id(p.get(1)));
        StringBuilder ids = new StringBuilder();
        try (Cursor cursor = sql.query(db, new String[]{"_id"}, selection, args, null, null, null)) {
            while (cursor.moveToNext()) {
                if (ids.length() > 0) ids.append(',');
                ids.append(cursor.getLong(0));
            }
        }
        if (ids.length() == 0) return 0;
        String where = "_id IN (" + ids + ")";
        if (!raw) touch("SELECT raw_contact_id FROM items WHERE " + where);
        if (values == null) return db.delete(raw ? "raw" : "items", where, null);
        ContentValues row = writable(values, raw, false);
        int changed = db.update(raw ? "raw" : "items", row, where, null);
        if (!raw && row.containsKey("data1") && !row.containsKey("data4")) {
            // One selection can update different MIME types. Only Phone
            // rows use DATA4 for the normalized number.
            ContentValues number = new ContentValues();
            number.put("data4", normalized(row.getAsString("data1")));
            db.update("items", number, where + " AND mimetype=?", new String[]{PHONE});
        }
        return changed;
    }
}
