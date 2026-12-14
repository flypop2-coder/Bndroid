package org.bndroid.preview;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.os.SystemClock;
import android.service.notification.StatusBarNotification;
import android.text.TextPaint;
import android.text.TextUtils;
import android.util.Log;

import java.text.SimpleDateFormat;
import java.util.ArrayList;
import java.util.Date;

/** Renders only plain text from this task's authenticated notification service. */
final class NotificationShade {
    private static final String TAG = "bndroid-preview";
    private final NotificationManager service;
    private final PreviewLanguage language;
    private final TextPaint paint = new TextPaint(Paint.ANTI_ALIAS_FLAG);
    private final ArrayList<StatusBarNotification> entries = new ArrayList<>();
    private final String owner;
    private long nextRead;
    private int page;
    private String last = "";

    NotificationShade(Context context, PreviewLanguage language) {
        owner = context.getPackageName();
        this.language = language;
        service = context.getSystemService(NotificationManager.class);
        if (context.checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS)
                != android.content.pm.PackageManager.PERMISSION_GRANTED || !service.areNotificationsEnabled())
            throw new IllegalStateException("Local notification grant missing");
        Log.i(TAG, "PREVIEW_NOTIFICATIONS_READY");
    }

    private static String clean(CharSequence text) {
        if (text == null) return "";
        String value = text.subSequence(0, Math.min(text.length(), 256)).toString();
        return value.replaceAll("[\\p{Cntrl}\\p{Cf}]+", " ").trim();
    }

    private static String field(StatusBarNotification entry, String key) {
        return clean(entry.getNotification().extras.getCharSequence(key));
    }

    boolean refresh(boolean force) {
        long now = SystemClock.elapsedRealtime();
        if (!force && now < nextRead) return false;
        nextRead = now + 1000;
        ArrayList<StatusBarNotification> fresh = new ArrayList<>();
        StringBuilder fingerprint = new StringBuilder();
        try {
            for (StatusBarNotification item : service.getActiveNotifications()) {
                if (item == null || !owner.equals(item.getPackageName())) continue;
                Notification n = item.getNotification();
                String id = n.getChannelId();
                if (id == null) continue;
                NotificationChannel channel = service.getNotificationChannel(id);
                if (channel == null || channel.getImportance() == NotificationManager.IMPORTANCE_NONE) continue;
                if (n.getTimeoutAfter() > 0 && System.currentTimeMillis() - item.getPostTime() >= n.getTimeoutAfter()) {
                    service.cancel(item.getTag(), item.getId());
                    continue;
                }
                fingerprint.append(item.getKey()).append('|').append(item.getPostTime()).append('|')
                        .append(field(item, Notification.EXTRA_TITLE)).append('|')
                        .append(field(item, Notification.EXTRA_TEXT)).append('\n');
                fresh.add(item);
                if (fresh.size() >= 8) break;
            }
        } catch (RuntimeException invalid) {
            // App-defined extras are optional. Never show an older notification
            // in their place or take down the Activity for malformed content.
            fresh.clear();
            fingerprint.setLength(0);
            Log.w(TAG, "PREVIEW_NOTIFICATIONS_UNREADABLE");
        }
        entries.clear();
        entries.addAll(fresh);
        page = Math.min(page, Math.max(0, entries.size()-2));
        boolean changed = !last.contentEquals(fingerprint);
        if (changed || force) Log.i(TAG, "PREVIEW_NOTIFICATIONS_ACTIVE count=" + entries.size());
        last = fingerprint.toString();
        return changed;
    }

    private void send(PendingIntent action) {
        if (action == null) return;
        try {
            if (action.isImmutable() && action.isBroadcast() && owner.equals(action.getCreatorPackage())) {
                action.send();
                Log.i(TAG, "PREVIEW_NOTIFICATION_ACTION");
            }
        } catch (PendingIntent.CanceledException | RuntimeException invalid) {
            Log.i(TAG, "PREVIEW_NOTIFICATION_EXPIRED");
        }
    }

    private void dismiss(StatusBarNotification entry, boolean gesture) {
        if (!entry.isClearable()) return;
        service.cancel(entry.getTag(), entry.getId());
        if (gesture) send(entry.getNotification().deleteIntent);
    }

    boolean tap(int x, int y, int dx, int dy) {
        if (y < 917 || y > 1440 || x < 45 || x >= 675 || entries.isEmpty()) return false;
        if (Math.abs(dy) > 72 && Math.abs(dy) > Math.abs(dx)) {
            page = Math.max(0, Math.min(Math.max(0, entries.size() - 2), page + (dy < 0 ? 1 : -1)));
        } else if (y < 1022) {
            if (x > 503 && Math.abs(dx) < 30 && Math.abs(dy) < 30)
                for (StatusBarNotification item : entries) dismiss(item, true);
        } else {
            if ((y - 1022) % 204 >= 186) return false;
            int index = page + (y - 1022) / 204;
            if (index >= entries.size() || index >= page + 2) return false;
            StatusBarNotification item = entries.get(index);
            if (Math.abs(dx) > 122) dismiss(item, true);
            else if (Math.abs(dx) < 22 && Math.abs(dy) < 22) {
                Notification n = item.getNotification();
                if ((n.flags & Notification.FLAG_AUTO_CANCEL) != 0) dismiss(item, false);
                send(n.contentIntent);
                refresh(true);
                return true;
            }
        }
        refresh(true);
        return false;
    }

    private void text(Canvas c, String value, int left, int y, int size, int width, int color, boolean bold) {
        paint.setColor(color);
        paint.setTextSize(size);
        paint.setTypeface(bold ? android.graphics.Typeface.DEFAULT_BOLD : android.graphics.Typeface.DEFAULT);
        c.drawText(TextUtils.ellipsize(value, paint, width, TextUtils.TruncateAt.END).toString(), left, y, paint);
    }

    void draw(Canvas c, int ink, int tile, boolean light, TaskHome home, int dragY, int dx) {
        int secondary = light ? 0xff485f7d : 0xffd9e5ff;
        text(c, language.text("Notifications", "通知", "通知", "알림") + "  " + entries.size(),
                65, 983, 38, 447, ink, true);
        if (entries.isEmpty()) {
            text(c, language.text("No notifications", "暂无通知", "通知はありません", "알림이 없습니다"),
                    65, 1096, 32, 570, secondary, false);
            return;
        }
        boolean clearable = false;
        for (StatusBarNotification item : entries) clearable |= item.isClearable();
        if (clearable) text(c, language.text("Clear", "清除", "消去", "지우기"), 541, 981, 29, 125, secondary, true);
        for (int i = 0; i < 2 && page+i < entries.size(); i++) {
            int top = 1022 + i * 204;
            StatusBarNotification item = entries.get(page+i);
            c.save();
            if (dragY >= top && dragY < top + 186 && Math.abs(dx) > 12 && item.isClearable()) {
                paint.setColor(light ? 0xffd53346 : 0xffbc263c);
                c.drawRoundRect(48, top, 672, top+186, 40, 40, paint);
                // The close glyph stays visible as the card follows the pointer.
                int cross = dx < 0 ? 614 : 106;
                paint.setColor(Color.WHITE);
                paint.setStrokeWidth(6);
                paint.setStrokeCap(Paint.Cap.ROUND);
                c.drawLine(cross-13, top+80, cross+13, top+106, paint);
                c.drawLine(cross-13, top+106, cross+13, top+80, paint);
                c.translate(Math.max(-656, Math.min(656, dx)), 0);
            }
            paint.setColor(tile);
            c.drawRoundRect(48, top, 672, top+186, 40, 40, paint);
            String title = field(item, Notification.EXTRA_TITLE);
            String body = field(item, Notification.EXTRA_TEXT);
            if (body.isEmpty()) body = field(item, Notification.EXTRA_BIG_TEXT);
            home.appIcon(c, false, 77, top + 46, 92);
            String app = home.taskLabel(false);
            String heading = title.isEmpty() || title.equals(app) ? app : title;
            String subheading = heading.equals(app) ? "" : app;
            text(c, heading, 193, top + (subheading.isEmpty() ? 80 : 95), 34, 336, ink, true);
            if (!subheading.isEmpty()) text(c, subheading, 193, top+47, 24, 328, secondary, true);
            text(c, new SimpleDateFormat("HH:mm", language.locale).format(new Date(item.getPostTime())),
                    545, top+51, 24, 100, secondary, false);
            text(c, body, 193, top + (subheading.isEmpty() ? 137 : 144), 29, 445, ink, false);
            c.restore();
        }
        if (entries.size() > 2) {
            paint.setColor(Color.WHITE);
            int size = 390 / entries.size();
            c.drawRoundRect(681, 1022+page*size, 687, 1022+(page+2)*size, 3, 3, paint);
        }
    }
}
