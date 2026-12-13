package org.bndroid.preview;

import android.content.ContentUris;
import android.content.ContentValues;
import android.database.DatabaseUtils;
import android.provider.ContactsContract;
import android.util.Log;

import java.io.ByteArrayInputStream;
import java.io.DataInputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;

/** Import the selected scalar fields before publishing this session's provider. */
final class ContactImport {
    private static void require(boolean ok) throws IOException {
        if (!ok) throw new IOException("Invalid temporary contact data");
    }

    private static String field(DataInputStream in) throws IOException {
        int size = in.readUnsignedShort();
        require(size > 0 && size <= 1024);
        byte[] bytes = new byte[size];
        in.readFully(bytes);
        String value = StandardCharsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(bytes)).toString();
        for (int i = 0; i < value.length(); i++) require(!Character.isISOControl(value.charAt(i)));
        return value;
    }

    private static void data(ContactStore store, long owner, String mime, int type, String value) {
        ContentValues item = new ContentValues();
        item.put("raw_contact_id", owner);
        item.put("mimetype", mime);
        item.put("data1", value);
        if (type > 0) item.put("data2", type);
        store.insert(ContactsContract.Data.CONTENT_URI, item);
    }

    static int load(ContactStore store, String expected) {
        if (expected == null) return 0;
        File source = new File("/system/etc/bndroid-contacts.bin");
        try (DataInputStream file = new DataInputStream(new FileInputStream(source))) {
            long length = source.length();
            require(length > 7 && length <= 96 * 1024);
            byte[] bytes = new byte[(int)length];
            file.readFully(bytes);
            require(file.read() == -1);
            StringBuilder hex = new StringBuilder();
            for (byte b : MessageDigest.getInstance("SHA-256").digest(bytes))
                hex.append(Integer.toHexString(256 + (b & 255)).substring(1));
            require(hex.toString().equals(expected));
            DataInputStream in = new DataInputStream(new ByteArrayInputStream(bytes));
            require(in.readInt() == 0x424e5643 && in.readUnsignedByte() == 1);
            int count = in.readUnsignedShort(), rows = 0;
            require(count > 0 && count <= 256);
            store.db.beginTransaction();
            try {
                for (int i = 0; i < count; ++i) {
                    long owner = ContentUris.parseId(store.insert(ContactsContract.RawContacts.CONTENT_URI,
                            new ContentValues()));
                    data(store, owner, ContactStore.NAME, 0, field(in));
                    ++rows;
                    for (String mime : new String[]{ContactStore.PHONE, ContactStore.EMAIL}) {
                        int n = in.readUnsignedByte();
                        require(n <= 8);
                        for (int j = 0; j < n; ++j) {
                            int type = in.readUnsignedByte();
                            require(type >= 1 && (type <= 3 || type == (ContactStore.PHONE.equals(mime) ? 7 : 4)));
                            data(store, owner, mime, type, field(in));
                            ++rows;
                        }
                    }
                }
                require(in.read() == -1 && DatabaseUtils.queryNumEntries(store.db, "contacts") == count
                        && DatabaseUtils.queryNumEntries(store.db, "data") == rows);
                store.db.setTransactionSuccessful();
            } finally {
                store.db.endTransaction();
            }
            Log.i("bndroid-preview", "PREVIEW_IMPORTED count=" + count + " rows=" + rows + " sha256=" + hex);
            return count;
        } catch (IOException | NoSuchAlgorithmException error) {
            throw new IllegalStateException("Temporary contacts could not be loaded", error);
        }
    }
}
