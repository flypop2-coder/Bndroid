package org.bndroid.notes;

import android.content.ClipData;
import android.content.ClipDescription;
import android.content.ClipboardManager;
import android.util.Log;
import android.widget.EditText;

/** Capture-only checks. Interactive sessions start with an untouched clipboard. */
final class ClipCheck implements ClipboardManager.OnPrimaryClipChangedListener {
    private final ClipboardManager clipboard;
    private final EditText body;
    private int changes;

    ClipCheck(EditText editor) {
        body = editor;
        clipboard = editor.getContext().getSystemService(ClipboardManager.class);
        requireEmpty();
        clipboard.setPrimaryClip(ClipData.newPlainText("样例", "第一行\n第二行"));
        try {
            clipboard.setPrimaryClip(ClipData.newHtmlText("html", "rich", "<b>rich</b>"));
            throw new IllegalStateException("Unsupported HTML was accepted");
        } catch (IllegalArgumentException expected) {
            requireText("第一行\n第二行");
        }
        clipboard.clearPrimaryClip();
        requireEmpty();
        clipboard.addPrimaryClipChangedListener(this);
        Log.i("bndroid-notes", "NOTE_CLIP_READY unicode=1 html_rejected=1 empty=1");
    }

    private void requireEmpty() {
        if (clipboard.hasPrimaryClip() || clipboard.getPrimaryClip() != null
                || clipboard.getPrimaryClipDescription() != null)
            throw new IllegalStateException("Expected an empty clipboard");
    }

    private void requireText(String expected) {
        ClipDescription desc = clipboard.getPrimaryClipDescription();
        ClipData clip = clipboard.getPrimaryClip();
        if (!clipboard.hasPrimaryClip() || desc == null || clip == null
                || desc.getMimeTypeCount() != 1 || !desc.hasMimeType("text/plain")
                || desc.getTimestamp() <= 0 || desc.getTimestamp() != clip.getDescription().getTimestamp()
                || clip.getItemCount() != 1 || !expected.contentEquals(clip.getItemAt(0).getText()))
            throw new IllegalStateException("Clipboard round trip failed");
    }

    @Override public void onPrimaryClipChanged() {
        switch (++changes) {
            case 1:
                requireText("Bndroid");
                if (!"Bndroid".contentEquals(body.getText()))
                    throw new IllegalStateException("Copy modified the editor");
                Log.i("bndroid-notes", "NOTE_CLIP_COPIED changes=1");
                break;
            case 2:
                requireText("Bndroid\n42你好");
                if (body.length() != 0) throw new IllegalStateException("Cut did not clear the editor");
                Log.i("bndroid-notes", "NOTE_CLIP_CUT changes=2");
                break;
            case 3:
                requireEmpty();
                clipboard.removePrimaryClipChangedListener(this);
                Log.i("bndroid-notes", "NOTE_CLIP_CLEARED changes=3");
                break;
            default:
                throw new IllegalStateException("Unexpected clipboard callback");
        }
    }

    void clear() {
        if (changes != 2) throw new IllegalStateException("Missing copy or cut");
        clipboard.clearPrimaryClip();
    }

    void close() {
        if (changes != 3) clipboard.removePrimaryClipChangedListener(this);
    }
}
