package org.bndroid.preview;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.net.Uri;
import android.os.Bundle;
import android.os.IBinder;
import android.os.Parcel;
import android.os.RemoteException;
import android.os.Handler;
import android.text.TextPaint;
import android.text.TextUtils;
import android.util.Log;
import android.view.MotionEvent;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.util.function.Consumer;

/** Modal receiver on the 720 x 1600 software display. One optional export per boot. */
final class ShareSheet {
    private static final int LIMIT = 6 * 1024 * 1024;
    private static final int INK = 0xff162239, MUTED = 0xff647189, BLUE = 0xff1265ed, GREEN = 0xff008464;
    private static final int CLOSE = 1, COPY = 2, SAVE = 3, SEND = 4;
    private final TextPaint paint = new TextPaint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private final PreviewLanguage language;
    private final Handler handler;
    private final boolean enabled;
    private final IBinder grant;
    private final String peerTitle;
    private boolean offerPeer, sent, sendFailed;
    private Activity owner;
    private Consumer<Boolean> completion;
    private String text, phase;
    private byte[] bytes;
    private Bitmap thumbnail;
    private boolean copied, queued, used, failed, dirty, tracking;
    private int startX, startY, drag, pressed;

    ShareSheet(PreviewLanguage language, Bundle options, Handler handler) {
        this.language = language;
        this.handler = handler;
        enabled = options.getBoolean("shareOut");
        grant = options.getBinder("surface");
        peerTitle = options.getString("peerTitle");
    }

    private boolean shareRequest(String body) {
        Parcel request = Parcel.obtain(grant), reply = Parcel.obtain();
        try {
            request.writeInterfaceToken(ToastOverlay.GRANT);
            if (body != null) {
                Bundle extras = new Bundle();
                extras.putString(android.content.Intent.EXTRA_TEXT, body);
                request.writeBundle(extras);
            }
            if (!grant.transact(body == null ? 9 : 10, request, reply, 0)) return false;
            reply.readException();
            return reply.readBoolean() && reply.dataAvail() == 0;
        } catch (RemoteException | RuntimeException failure) {
            return false;
        } finally {
            request.recycle();
            reply.recycle();
        }
    }

    void show(Activity source, String body, Uri stream, boolean plain, Consumer<Boolean> finish) {
        owner = source;
        completion = finish;
        text = body;
        copied = queued = failed = sent = sendFailed = false;
        offerPeer = plain && body != null && peerTitle != null && !enabled && shareRequest(null);
        if (offerPeer) Log.i("bndroid-preview", "PREVIEW_SHARE_TARGET_AVAILABLE");
        drag = pressed = 0;
        if (body != null) {
            bytes = body.getBytes(StandardCharsets.UTF_8);
            signal("ready");
            return;
        }
        signal("loading");
        new Thread(() -> {
            try {
                byte[] data = read(source, stream);
                Bitmap image = preview(data);
                handler.post(() -> {
                    if (completion != finish) {
                        if (image != null) image.recycle();
                        return;
                    }
                    bytes = data;
                    thumbnail = image;
                    signal("ready");
                });
            } catch (IOException | RuntimeException unavailable) {
                handler.post(() -> {
                    if (completion == finish) {
                        failed = true;
                        signal("unavailable");
                    }
                });
            }
        }, "ShareReader").start();
    }

    private static byte[] read(Activity source, Uri uri) throws IOException {
        try (InputStream in = source.getContentResolver().openInputStream(uri)) {
            if (in == null) throw new IOException();
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buffer = new byte[32768];
            for (int n; (n = in.read(buffer)) != -1;) {
                if (n <= 0 || n > LIMIT - out.size()) throw new IOException();
                out.write(buffer, 0, n);
            }
            if (out.size() == 0) throw new IOException();
            return out.toByteArray();
        }
    }

    private static Bitmap preview(byte[] data) {
        BitmapFactory.Options opts = new BitmapFactory.Options();
        opts.inJustDecodeBounds = true;
        BitmapFactory.decodeByteArray(data, 0, data.length, opts);
        if (opts.outWidth <= 0 || opts.outHeight <= 0 || opts.outWidth > 16384 || opts.outHeight > 16384)
            return null;
        opts.inJustDecodeBounds = false;
        opts.inSampleSize = 1;
        while (Math.max(opts.outWidth, opts.outHeight) / opts.inSampleSize > 320) opts.inSampleSize *= 2;
        return BitmapFactory.decodeByteArray(data, 0, data.length, opts);
    }

    boolean visible() { return owner != null; }
    boolean changed() { return dirty; }

    private void signal(String value) {
        dirty = true;
        phase = value;
    }

    void presented(int sequence) {
        dirty = false;
        if (phase != null) {
            Log.i("bndroid-preview", "PREVIEW_SHARE_FRAME state=" + phase + " seq=" + sequence);
            phase = null;
        }
    }

    void pause(Activity activity) {
        if (owner == activity) dismiss();
        tracking = false;
    }

    void dismiss() {
        if (!visible()) return;
        Consumer<Boolean> callback = completion;
        completion = null;
        owner = null;
        bytes = null;
        text = null;
        if (thumbnail != null) thumbnail.recycle();
        thumbnail = null;
        signal("closed");
        callback.accept(copied || queued || sent);
    }

    private void copy() {
        try {
            ClipboardManager manager = owner.getSystemService(ClipboardManager.class);
            manager.setPrimaryClip(ClipData.newPlainText("", text));
            ClipData clip = manager.getPrimaryClip();
            copied = clip != null && clip.getItemCount() == 1 && text.equals(clip.getItemAt(0).getText().toString());
        } catch (RuntimeException rejected) {
            copied = false;
        }
        failed = !copied;
        signal(copied ? "copied" : "failed");
    }

    private void queue() {
        // Host validates the final sealed volume and matches the digest again.
        // No output directory or filename supplied by either party crosses over.
        File file = new File(owner.getDataDir(), "bndroid-share-out.bin");
        try {
            if (!file.createNewFile()) throw new IOException();
            try (FileOutputStream out = new FileOutputStream(file)) {
                out.write(bytes);
            } catch (IOException failure) {
                file.delete();
                throw failure;
            }
            Log.i("bndroid-preview", "PREVIEW_SHARE_QUEUE kind=" + (text == null ? "stream" : "text")
                    + " bytes=" + bytes.length + " sha256=" + Flow.digest(bytes));
            used = queued = true;
            failed = false;
            signal("queued");
        } catch (IOException | RuntimeException unavailable) {
            failed = true;
            signal("failed");
        }
    }

    private int hit(int x, int y) {
        if (y < 910 || (y >= 949 && y <= 1040 && x >= 575)
                || (y >= 1436 && y <= 1534 && x >= 50 && x <= 670)) return CLOSE;
        if (bytes == null || x < 50 || x > 670) return 0;
        if (text != null && y >= 1170 && y <= 1274 && !copied) return COPY;
        int center = text == null ? 1274 : 1326;
        if (offerPeer && Math.abs(y - center) <= 52) return SEND;
        return enabled && !used && Math.abs(y - center) <= 52 ? SAVE : 0;
    }

    boolean touch(int action, int x, int y) {
        if (action == MotionEvent.ACTION_DOWN) {
            tracking = visible();
            if (tracking) {
                startX = x;
                startY = y;
                pressed = hit(x, y);
            }
        }
        if (!tracking) return visible();
        if (action == MotionEvent.ACTION_UP) tracking = false;
        if (!visible()) return true;
        if (action == MotionEvent.ACTION_MOVE) {
            drag = Math.max(0, y - startY);
            if (Math.abs(x - startX) > 24 || Math.abs(y - startY) > 24) pressed = 0;
        } else if (action == MotionEvent.ACTION_UP) {
            int choice = hit(x, y) == pressed && Math.abs(x - startX) <= 24 && Math.abs(y - startY) <= 24
                    ? pressed : 0;
            if (y - startY > 146 || (startX < 40 && x - startX > 154) || choice == CLOSE) dismiss();
            else if (choice == COPY) copy();
            else if (choice == SAVE) queue();
            else if (choice == SEND) {
                sent = shareRequest(text);
                if (sent) {
                    Log.i("bndroid-preview", "PREVIEW_SHARE_TO_TASK");
                    dismiss();
                } else {
                    sendFailed = true;
                    signal("unavailable");
                }
            }
            drag = pressed = 0;
        }
        dirty = true;
        return true;
    }

    private void box(Canvas c, int color, int x, int y, int w, int h, int radius) {
        paint.setStyle(Paint.Style.FILL);
        paint.setColor(color);
        c.drawRoundRect(x, y, x + w, y + h, radius, radius, paint);
    }

    private void label(Canvas c, String value, int color, int size, int x, int y, int width, boolean bold) {
        paint.setStyle(Paint.Style.FILL);
        paint.setColor(color);
        paint.setTextSize(size);
        paint.setTypeface(bold ? Typeface.DEFAULT_BOLD : Typeface.DEFAULT);
        paint.setTextAlign(x == 360 ? Paint.Align.CENTER : Paint.Align.LEFT);
        c.drawText(TextUtils.ellipsize(value, paint, width, TextUtils.TruncateAt.END).toString(), x, y, paint);
    }

    private void icon(Canvas c, int action, int x, int y, boolean done, int color) {
        c.save();
        c.translate(x, y);
        paint.setColor(color);
        paint.setStyle(Paint.Style.STROKE);
        paint.setStrokeWidth(4);
        paint.setStrokeCap(Paint.Cap.ROUND);
        paint.setStrokeJoin(Paint.Join.ROUND);
        Path p = new Path();
        if (done) {
            p.moveTo(-15, 0); p.lineTo(-5, 10); p.lineTo(16, -12);
        } else if (action == CLOSE) {
            p.moveTo(-10, -10); p.lineTo(10, 10);
            p.moveTo(10, -10); p.lineTo(-10, 10);
        } else if (action == SEND) {
            p.moveTo(-17, -2); p.lineTo(17, -16); p.lineTo(5, 17);
            p.lineTo(-2, 5); p.close();
            p.moveTo(-2, 5); p.lineTo(16, -15);
        } else if (action == COPY) {
            c.drawRoundRect(-15, -7, 8, 17, 5, 5, paint);
            p.moveTo(-7, -14); p.quadTo(-7, -17, -2, -17);
            p.lineTo(10, -17); p.quadTo(16, -17, 16, -11); p.lineTo(16, 6);
        } else {
            p.moveTo(-17, 7); p.lineTo(-17, 11); p.quadTo(-17, 16, -11, 16);
            p.lineTo(11, 16); p.quadTo(17, 16, 17, 11); p.lineTo(17, 7);
            p.moveTo(0, -17); p.lineTo(0, 5); p.moveTo(-9, -4); p.lineTo(0, 5); p.lineTo(9, -4);
        }
        c.drawPath(p, paint);
        c.restore();
    }

    private void row(Canvas c, int action, int y, String title, boolean done, boolean active) {
        int color = done ? GREEN : active ? BLUE : MUTED;
        if (pressed == action) box(c, 0xffedf3fe, 56, y - 49, 608, 98, 24);
        box(c, done ? 0xffdef7ee : active ? 0xffe6f0ff : 0xffeef1f6, 78, y - 32, 64, 64, 20);
        icon(c, action, 110, y, done, color);
        label(c, title, active && !done ? INK : color, 31, 166, y + 11, 466, false);
    }

    void draw(Canvas c) {
        if (!visible()) return;
        c.drawColor(0x600c172c);
        c.save();
        c.translate(0, drag);
        box(c, 0xfff3f5fa, 14, 910, 692, 748, 54);
        box(c, 0xffc6cedb, 319, 928, 82, 9, 5);
        box(c, pressed == CLOSE ? 0xffd3dce9 : 0xffe4e9f1, 590, 963, 66, 66, 33);
        icon(c, CLOSE, 623, 996, false, MUTED);
        label(c, language.text("Share", "分享", "共有", "공유"), INK, 42, 58, 1010, 510, true);
        box(c, 0xffdee9ff, 58, 1042, 98, 98, 22);
        if (thumbnail == null) {
            if (text == null) icon(c, SAVE, 107, 1091, false, BLUE);
            else label(c, "Aa", BLUE, 40, 81, 1105, 74, true);
        } else {
            float scale = 94f / Math.max(thumbnail.getWidth(), thumbnail.getHeight());
            float dx = thumbnail.getWidth() * scale * 0.5f, dy = thumbnail.getHeight() * scale * 0.5f;
            RectF target = new RectF(107 - dx, 1091 - dy, 107 + dx, 1091 + dy);
            Path path = new Path();
            path.addRoundRect(target, 8, 8, Path.Direction.CW);
            c.save();
            c.clipPath(path);
            c.drawBitmap(thumbnail, null, target, paint);
            c.restore();
        }
        String title = text != null ? text.replace('\n', ' ').replace('\r', ' ').replace('\t', ' ')
                : thumbnail == null ? language.text("File", "文件", "ファイル", "파일")
                : language.text("Image", "图片", "画像", "이미지");
        label(c, title, INK, 30, 180, 1081, 470, true);
        String detail = bytes == null ? language.text("Reading…", "正在读取…", "読み込み中…", "읽는 중…")
                : String.format(language.locale, "%,d B", bytes.length);
        if (failed) detail = bytes == null ? language.text("Unavailable or over 6 MiB", "文件不可用或超过 6 MiB",
                "開けないか 6 MiB を超えています", "열 수 없거나 6 MiB 초과")
                : language.text("Unable to complete", "操作失败", "処理できません", "실패했습니다");
        label(c, detail, failed ? 0xffb83248 : MUTED, 25, 180, 1121, 478, false);
        box(c, 0xffffffff, 50, text == null ? 1218 : 1170, 620, text == null ? 112 : 208, 30);
        if (text != null) {
            row(c, COPY, 1222, copied ? language.text("Copied in Android", "已复制到 Android", "コピーしました", "복사됨")
                    : language.text("Copy in Android", "复制到 Android 剪贴板", "Android 内でコピー", "Android에 복사"),
                    copied, true);
            box(c, 0xffe6eaf1, 166, 1273, 486, 2, 1);
        }
        if (offerPeer) {
            String prefix = language.text("Send to ", "发送给", "送信先　", "보내기　");
            row(c, SEND, 1326, prefix + peerTitle, false, true);
        } else row(c, SAVE, text == null ? 1274 : 1326,
                queued ? language.text("Queued for export", "已加入导出队列", "書き出しを予約済み", "내보내기 예약됨")
                : language.text("Save to Mac", "保存到 Mac", "Mac に保存", "Mac에 저장"),
                queued, enabled && !used && bytes != null);
        String hint = !enabled ? language.text("Launch with --share-out to save", "启动时加 --share-out 可保存到本机",
                "保存するには --share-out で起動", "저장하려면 --share-out 으로 시작")
                : used && !queued ? language.text("One export per session", "每个会话可导出一次",
                "書き出しは 1 回まで", "세션당 한 번만 내보낼 수 있습니다")
                : language.text("Export on normal exit with F12", "按 F12 正常退出时导出", "F12 で正常終了時に保存", "F12로 정상 종료 시 저장");
        if (offerPeer) hint = sendFailed
                ? language.text("App unavailable", "应用暂不可用", "アプリを利用できません", "앱을 사용할 수 없습니다")
                : language.text("Only the text will be sent", "只发送上方的纯文本", "テキストのみ送信します", "텍스트만 전송됩니다");
        label(c, hint, MUTED, 24, 360, 1412, 620, false);
        box(c, pressed == CLOSE ? 0xffe0e9ff : 0xffffffff, 50, 1436, 620, 98, 30);
        label(c, copied || queued ? language.text("Done", "完成", "完了", "완료")
                : language.text("Cancel", "取消", "キャンセル", "취소"), BLUE, 33, 360, 1497, 566, true);
        box(c, INK, 245, 1570, 230, 9, 5);
        c.restore();
    }
}
