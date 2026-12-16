package org.bndroid.preview;

import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.os.IBinder;
import android.os.Parcel;
import android.os.RemoteException;
import android.os.SystemClock;
import android.text.Layout;
import android.text.StaticLayout;
import android.text.TextPaint;
import android.text.TextUtils;
import android.util.Log;

/** Text-only overlay on the fixed 320 dpi display. No View or input target. */
final class ToastOverlay {
    static final String GRANT = "org.bndroid.preview.IGrant";
    private final TextPaint ink = new TextPaint(Paint.ANTI_ALIAS_FLAG);
    private final Paint background = new Paint(Paint.ANTI_ALIAS_FLAG);
    private int desired, shown;
    private long nextCheck;
    private String text;
    private StaticLayout lines;

    ToastOverlay() {
        ink.setColor(Color.WHITE);
        ink.setTextSize(30);
        background.setColor(0xf01b3734);
    }

    boolean poll(IBinder grant) throws RemoteException {
        long now = SystemClock.uptimeMillis();
        if (now < nextCheck) return desired != shown;
        nextCheck = now + 80;
        Parcel data = Parcel.obtain(grant), reply = Parcel.obtain();
        try {
            data.writeInterfaceToken(GRANT);
            data.writeInt(desired);
            if (!grant.transact(2, data, reply, 0)) throw new RemoteException("Toast query");
            reply.readException();
            int next = reply.readInt();
            if (next < 0) throw new RemoteException("Invalid toast ID");
            if (next != desired) {
                text = next == 0 ? null : TextUtils.CHAR_SEQUENCE_CREATOR.createFromParcel(reply).toString();
                lines = null;
                desired = next;
            }
            if (reply.dataAvail() != 0) throw new RemoteException("Invalid toast reply");
            return desired != shown;
        } finally {
            reply.recycle();
            data.recycle();
        }
    }

    boolean visible() { return desired != 0; }

    void draw(Canvas canvas, int width, int height) {
        if (text == null) return;
        if (lines == null) {
            int content = Math.max(1, Math.min(width - 160, (int)Math.ceil(Layout.getDesiredWidth(text, ink))));
            lines = StaticLayout.Builder.obtain(text, 0, text.length(), ink, content)
                    .setAlignment(Layout.Alignment.ALIGN_CENTER).setIncludePad(false)
                    .setEllipsize(TextUtils.TruncateAt.END).setMaxLines(2).build();
        }
        float x = (width - lines.getWidth()) / 2f;
        float y = height - 380 - lines.getHeight();
        canvas.drawRoundRect(x - 36, y - 24, width - x + 36, y + lines.getHeight() + 24, 44, 44, background);
        int save = canvas.save();
        canvas.translate(x, y);
        lines.draw(canvas);
        canvas.restoreToCount(save);
    }

    // Only acknowledge a change after the display broker accepted its frame.
    void presented(IBinder grant, int sequence) throws RemoteException {
        if (shown == desired) return;
        Log.i("bndroid-preview", "PREVIEW_TOAST_FRAME seq=" + sequence + " visible=" + (desired == 0 ? 0 : 1));
        Parcel data = Parcel.obtain(grant), reply = Parcel.obtain();
        try {
            data.writeInterfaceToken(GRANT);
            data.writeInt(desired);
            if (!grant.transact(3, data, reply, 0)) throw new RemoteException("Toast presentation");
            reply.readException();
            if (reply.dataAvail() != 0) throw new RemoteException("Invalid toast acknowledgement");
            shown = desired;
        } finally {
            reply.recycle();
            data.recycle();
        }
    }

    void clear() {
        text = null;
        lines = null;
        desired = shown = 0;
    }
}
