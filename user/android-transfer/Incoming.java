package org.bndroid.transfer;

import android.app.Activity;
import android.app.SearchManager;
import android.content.ClipData;
import android.content.ComponentName;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.widget.Toast;
import org.json.JSONObject;
import org.json.JSONArray;
import org.json.JSONException;
import java.io.IOException;
import java.util.ArrayList;
import java.util.HashSet;

/** Dispatch a host-selected intent once. No arguments or flags are inherited from the caller. */
public final class Incoming extends Activity {
    private Intent attachments(JSONObject source) throws IOException, JSONException {
        JSONArray slots = source.getJSONArray("slots");
        if (slots.length() < 1 || slots.length() > 8) throw new IOException("Invalid count");
        ArrayList<Uri> streams = new ArrayList<>(slots.length());
        HashSet<String> identifiers = new HashSet<>();
        HashSet<String> types = new HashSet<>();
        for (int i = 0; i < slots.length(); ++i) {
            String slot = slots.getString(i);
            if (!identifiers.add(slot)) throw new IOException("Duplicate attachment");
            JSONObject member = LocalFile.config(this, slot);
            if (!"file".equals(member.getString("kind"))
                    || !member.getString("package").equals(source.getString("package"))
                    || !member.optString("activity").equals(source.optString("activity")))
                throw new IOException("Mismatched request");
            Uri address = LocalFile.address(member, slot);
            String mime = member.getString("mime");
            if (!mime.equals(getContentResolver().getType(address))) throw new IOException("Invalid content");
            types.add(mime);
            streams.add(address);
        }
        boolean multiple = streams.size() > 1;
        ClipData clip = new ClipData(null, types.toArray(new String[0]), new ClipData.Item(streams.get(0)));
        for (int i = 1; i < streams.size(); ++i) clip.addItem(new ClipData.Item(streams.get(i)));
        Intent intent = new Intent(multiple ? Intent.ACTION_SEND_MULTIPLE : Intent.ACTION_SEND)
                .setType(source.getString("mime")).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        intent.setClipData(clip);
        if (multiple) intent.putParcelableArrayListExtra(Intent.EXTRA_STREAM, streams);
        else intent.putExtra(Intent.EXTRA_STREAM, streams.get(0));
        return intent;
    }

    @Override public void onCreate(Bundle saved) {
        super.onCreate(saved);
        String slot = getIntent().getStringExtra("slot");
        boolean opened = false;
        try {
            JSONObject source = LocalFile.config(this, slot);
            Intent open;
            switch (source.getString("kind")) {
                case "file":
                    open = new Intent(Intent.ACTION_VIEW).setDataAndType(LocalFile.address(source, slot),
                            source.getString("mime")).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
                    break;
                case "attachments":
                    open = attachments(source);
                    break;
                case "view":
                    open = new Intent(Intent.ACTION_VIEW).setDataAndType(Uri.parse(source.getString("value")),
                            source.optString("mime", null));
                    break;
                case "send":
                    open = new Intent(Intent.ACTION_SEND).setType("text/plain")
                            .putExtra(Intent.EXTRA_TEXT, source.getString("value"));
                    break;
                case "search":
                    open = new Intent(Intent.ACTION_SEARCH)
                            .putExtra(SearchManager.QUERY, source.getString("value"));
                    break;
                default: throw new IllegalArgumentException("No request");
            }
            String name = source.getString("package");
            open.setPackage(name);
            if (source.has("activity")) open.setComponent(new ComponentName(name, source.getString("activity")));
            open.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            startActivity(open);
            opened = true;
        } catch (Exception unavailable) {
            Toast.makeText(this, R.string.unsupported, Toast.LENGTH_LONG).show();
        } finally {
            Outbox.dispatched(this, slot, opened);
            finish();
        }
    }
}
