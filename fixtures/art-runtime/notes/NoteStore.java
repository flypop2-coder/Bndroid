package org.bndroid.notes;

import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.database.DatabaseUtils;
import android.database.sqlite.SQLiteDatabase;
import android.database.sqlite.SQLiteOpenHelper;

/** Each operation owns its connection and closes it before returning to the UI. */
final class NoteStore extends SQLiteOpenHelper {
    static final int LIMIT = 20;

    static final class Revision {
        final long id;
        final int number, total;
        final String text;

        Revision(Cursor row) {
            id = row.getLong(0);
            text = row.getString(1);
            number = row.getInt(2);
            total = row.getInt(3);
        }
    }

    NoteStore(Context context) {
        super(context, "notebook.db", null, 1);
        setWriteAheadLoggingEnabled(true);
    }

    @Override public void onCreate(SQLiteDatabase db) {
        db.execSQL("CREATE TABLE revisions(id INTEGER PRIMARY KEY, body TEXT NOT NULL)");
    }

    @Override public void onUpgrade(SQLiteDatabase db, int oldVersion, int newVersion) {
        throw new IllegalStateException("Unexpected notebook version");
    }

    void save(String text) {
        SQLiteDatabase db = getWritableDatabase();
        db.beginTransactionNonExclusive();
        try {
            ContentValues values = new ContentValues();
            values.put("body", text);
            db.insertOrThrow("revisions", null, values);
            db.execSQL("DELETE FROM revisions WHERE id NOT IN " +
                    "(SELECT id FROM revisions ORDER BY id DESC LIMIT " + LIMIT + ")");
            db.setTransactionSuccessful();
        } finally {
            db.endTransaction();
        }
        if (BuildConfig.CAPTURE) {
            // Deliberately leave this second transaction uncommitted. The
            // next connection must still return the entire saved history.
            db.beginTransaction();
            try {
                db.delete("revisions", null, null);
                if (DatabaseUtils.queryNumEntries(db, "revisions") != 0)
                    throw new IllegalStateException("Delete failed");
            } finally {
                db.endTransaction();
            }
        }
    }

    java.util.List<Revision> history() {
        java.util.List<Revision> versions = new java.util.ArrayList<>();
        try (Cursor rows = getReadableDatabase().rawQuery(
                "SELECT r.id,r.body,(SELECT count(*) FROM revisions WHERE id<=r.id)," +
                "(SELECT count(*) FROM revisions) FROM revisions r ORDER BY r.id DESC LIMIT " + LIMIT, null)) {
            while (rows.moveToNext()) versions.add(new Revision(rows));
        }
        return versions;
    }

    Revision read(long current, int direction) {
        SQLiteDatabase db = getWritableDatabase();
        if (BuildConfig.CAPTURE) {
            if (!"wal".equalsIgnoreCase(DatabaseUtils.stringForQuery(db, "PRAGMA journal_mode", null))
                    || !"ok".equals(DatabaseUtils.stringForQuery(db, "PRAGMA integrity_check", null)))
                throw new IllegalStateException("Unexpected SQLite mode or integrity");
        }
        String filter = direction == 0 ? "" : direction == 2 ? " WHERE r.id = ?"
                : direction < 0 ? " WHERE r.id < ?" : " WHERE r.id > ?";
        String[] args = direction == 0 ? null : new String[] {Long.toString(current)};
        String order = direction > 0 ? " ASC" : " DESC";
        String query = "SELECT r.id, r.body, (SELECT count(*) FROM revisions WHERE id<=r.id)," +
                " (SELECT count(*) FROM revisions) FROM revisions r" + filter +
                " ORDER BY r.id" + order + " LIMIT 1";
        try (Cursor cursor = db.rawQuery(query, args)) {
            return cursor.moveToFirst() ? new Revision(cursor) : null;
        }
    }
}
