package org.bndroid.transfer;

import android.app.Activity;
import android.app.SearchManager;
import android.content.ComponentName;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.widget.Toast;
import org.json.JSONObject;

/** Dispatch a host-selected intent once. No arguments or flags are inherited from the caller. */
public final class Incoming extends Activity {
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
