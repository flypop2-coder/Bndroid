package org.bndroid.preview;

import android.app.Activity;
import android.content.ClipData;
import android.content.Intent;
import android.graphics.Canvas;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.Shader;
import android.graphics.Typeface;
import android.net.Uri;
import android.provider.MediaStore;
import android.text.TextPaint;
import android.text.TextUtils;
import android.util.Log;
import android.view.MotionEvent;
import java.util.LinkedHashSet;
import java.util.function.Consumer;

/** In-session selection UI. One owner and a single Activity result for each request. */
final class DocumentPicker {
    private static final int INK = 0xff152138, BLUE = 0xff0964e5, GRAY = 0xff58677f;
    private static final int ROW = 124, CANCEL = -2, OPEN = -3, NONE = -1;
    private final PreviewLanguage language;
    final PickedFiles files;
    private final TextPaint paint = new TextPaint(Paint.ANTI_ALIAS_FLAG | Paint.DITHER_FLAG);
    private final Path path = new Path();
    private Activity owner;
    private Consumer<Intent> completion;
    private PickerRequest request;
    private int top, startX, startY, pressed = NONE, offset, focus;
    private boolean tracking, keyboard;
    private String phase;

    DocumentPicker(PreviewLanguage language, PickedFiles files) {
        this.language = language;
        this.files = files;
    }

    boolean local(Uri uri) { return files != null && files.index(uri) >= 0; }
    boolean visible() { return owner != null; }
    boolean changed() { return phase != null; }

    PickerRequest resolve(Intent intent) {
        if (intent == null || intent.getPackage() != null || intent.getComponent() != null
                || intent.getSelector() != null || intent.getClipData() != null) return null;
        String action = intent.getAction();
        String type = intent.getType();
        if (PickerRequest.CREATE.equals(action)) {
            if (files == null || !files.createEnabled || files.editCopy || intent.getData() != null) return null;
            if (intent.getCategories() != null) for (String category : intent.getCategories())
                if (!Intent.CATEGORY_DEFAULT.equals(category) && !Intent.CATEGORY_OPENABLE.equals(category)) return null;
            CharSequence title = intent.getCharSequenceExtra(Intent.EXTRA_TITLE);
            return PickerRequest.create(title == null ? null : title.toString(), type);
        }
        if (PickerRequest.PICK.equals(action)) {
            Uri target = intent.getData();
            if (target != null) {
                String collection;
                if (target.equals(MediaStore.Images.Media.EXTERNAL_CONTENT_URI)) collection = "image/";
                else if (target.equals(MediaStore.Video.Media.EXTERNAL_CONTENT_URI)) collection = "video/";
                else return null;
                if (type == null || "*/*".equals(type)) type = collection + "*";
                if (!type.startsWith(collection)) return null;
            } else if (type == null || !(type.startsWith("image/") || type.startsWith("video/"))) return null;
        } else if (intent.getData() != null || !(PickerRequest.OPEN.equals(action)
                || PickerRequest.GET.equals(action) || PickerRequest.PHOTO.equals(action))) return null;
        if (intent.getCategories() != null) for (String category : intent.getCategories())
            if (!Intent.CATEGORY_DEFAULT.equals(category) && !Intent.CATEGORY_OPENABLE.equals(category)) return null;
        int max = intent.getIntExtra(MediaStore.EXTRA_PICK_IMAGES_MAX, 1);
        String[] types = new String[files == null ? 0 : files.count()];
        for (int i = 0; i < types.length; i++) types[i] = files.type(i);
        return PickerRequest.filter(action, type, intent.getStringArrayExtra(Intent.EXTRA_MIME_TYPES),
                intent.getBooleanExtra(Intent.EXTRA_ALLOW_MULTIPLE, false), max, types);
    }

    void show(Activity activity, PickerRequest options, Consumer<Intent> callback) {
        owner = activity;
        request = options;
        completion = callback;
        top = 1320 - Math.max(3, options.slots.length) * ROW - 218;
        focus = 0;
        pressed = NONE;
        offset = 0;
        tracking = keyboard = false;
        phase = "open";
        Log.i("bndroid-preview", "PREVIEW_PICKER_REQUEST kind=" + request.kind + " matches="
                + request.slots.length + " limit=" + request.limit);
    }

    void presented(int seq) {
        if (phase == null) return;
        Log.i("bndroid-preview", "PREVIEW_PICKER_FRAME state=" + phase + " seq=" + seq);
        phase = null;
    }

    void pause(Activity activity) {
        if (owner == activity) finish(false);
        tracking = false;
    }

    private Intent result() {
        Intent result = new Intent().addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        boolean retain = "open".equals(request.kind) || request.creating();
        if (retain) result.addFlags(Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION);
        if (request.creating()) {
            Uri uri = files.create(request.title, request.mime);
            if (uri == null) return null;
            return result.addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION).setDataAndType(uri, request.mime);
        }
        if (files.editCopy && retain && (request.selected.size() != 1
                || !files.copyForEdit(request.selected.iterator().next()))) return null;
        boolean writable = !request.selected.isEmpty() && retain;
        for (int i : request.selected) writable &= files.writable(i);
        if (writable) result.addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
        if (request.selected.size() == 1) {
            int i = request.selected.iterator().next();
            return result.setDataAndType(files.allow(i, retain), files.type(i));
        }
        LinkedHashSet<String> types = new LinkedHashSet<>();
        for (int i : request.selected) types.add(files.type(i));
        ClipData clip = null;
        for (int i : request.selected) {
            ClipData.Item item = new ClipData.Item(files.allow(i, retain));
            if (clip == null) clip = new ClipData(null, types.toArray(new String[0]), item);
            else clip.addItem(item);
        }
        result.setClipData(clip);
        return result;
    }

    private void finish(boolean accepted) {
        if (!visible() || (accepted && !canOpen())) return;
        Consumer<Intent> callback = completion;
        Intent intent = accepted ? result() : null;
        accepted = intent != null;
        int count = accepted ? request.creating() ? 1 : request.selected.size() : 0;
        owner = null;
        completion = null;
        request = null;
        phase = accepted ? "confirmed" : "cancelled";
        Log.i("bndroid-preview", "PREVIEW_PICKER_RESULT count=" + count);
        callback.accept(intent);
    }

    private boolean canOpen() {
        return request.creating() ? files.space() : !request.selected.isEmpty();
    }

    private void activate(int index) {
        if (index == CANCEL) finish(false);
        else if (index == OPEN) finish(true);
        else if (index >= 0 && index < request.slots.length) {
            request.toggle(index);
            focus = index;
            phase = "selected_" + request.selected.size();
        }
    }

    void key(int scan, boolean repeat) {
        if (scan == 1 && !repeat) finish(false);
        else if ((scan == 28 || scan == 96) && !repeat) {
            if (!canOpen()) activate(focus);
            else finish(true);
        } else if (scan == 57 && !repeat) activate(focus);
        else if (scan == 103 || scan == 108 || scan == 15) {
            keyboard = true;
            focus = Math.max(0, Math.min(request.slots.length - 1, focus + (scan == 103 ? -1 : 1)));
        }
    }

    private int hit(int x, int y) {
        if (y < top || (y <= top + 134 && x < 192)) return CANCEL;
        if (x >= 42 && x <= 678 && y >= 1400 && y <= 1516 && canOpen()) return OPEN;
        int pos = y - top - 214;
        if (x >= 38 && x < 682 && pos >= 0 && pos < ROW * request.slots.length) return pos / ROW;
        return NONE;
    }

    boolean touch(int action, int x, int y) {
        if (action == MotionEvent.ACTION_DOWN) {
            tracking = visible();
            keyboard = false;
            if (tracking) {
                startX = x;
                startY = y;
                pressed = hit(x, y);
            }
        }
        if (!tracking) return visible();
        if (action == MotionEvent.ACTION_UP) tracking = false;
        if (!visible()) return true;
        int dx = x - startX, dy = y - startY;
        if (Math.abs(dx) > 22 || Math.abs(dy) > 22) pressed = NONE;
        if (action == MotionEvent.ACTION_MOVE) offset = Math.max(0, dy);
        if (action == MotionEvent.ACTION_UP) {
            offset = 0;
            if ((dy > 146 && dy > Math.abs(dx)) || (startX < 34 && dx > 148 && dx > Math.abs(dy))) finish(false);
            else if (pressed != NONE && pressed == hit(x, y)) activate(pressed);
            pressed = NONE;
        }
        return true;
    }

    private void box(Canvas c, int color, int l, int t, int r, int b, int radius) {
        paint.setStyle(Paint.Style.FILL);
        paint.setColor(color);
        c.drawRoundRect(l, t, r, b, radius, radius, paint);
    }

    private void label(Canvas c, String value, int x, int y, int size, int color, int width, boolean bold) {
        paint.setStyle(Paint.Style.FILL);
        paint.setTextAlign(x == 360 ? Paint.Align.CENTER : Paint.Align.LEFT);
        paint.setTextSize(size);
        paint.setTypeface(bold ? Typeface.DEFAULT_BOLD : Typeface.DEFAULT);
        paint.setColor(color);
        c.drawText(TextUtils.ellipsize(value, paint, width, TextUtils.TruncateAt.END).toString(), x, y, paint);
    }

    private void fileIcon(Canvas c, int y, String mime) {
        boolean photo = mime.startsWith("image/"), movie = mime.startsWith("video/");
        boolean audio = mime.startsWith("audio/"), pdf = "application/pdf".equals(mime);
        int a = photo ? 0xff07b49c : movie ? 0xff965bf3 : pdf ? 0xffe63e4d : audio ? 0xffef7741 : 0xff1976ed;
        int b = photo ? 0xff077583 : movie ? 0xff5646d7 : pdf ? 0xffaf2533 : audio ? 0xffe43957 : 0xff2751c9;
        c.save();
        c.translate(70, y - 40);
        box(c, (a & 0xffffff) | 0x17000000, 0, 0, 80, 80, 21);
        paint.setShader(new LinearGradient(14, 10, 65, 70, a, b, Shader.TileMode.CLAMP));
        if (photo || movie) {
            box(c, 0xffffffff, 10, 16, 70, 64, 10);
            paint.setShader(null);
            path.rewind();
            if (photo) {
                path.moveTo(14, 52); path.lineTo(29, 37); path.lineTo(38, 46);
                path.lineTo(52, 29); path.lineTo(66, 48); path.lineTo(66, 56);
                path.quadTo(66, 60, 60, 60); path.lineTo(20, 60); path.quadTo(14, 60, 14, 52);
                c.drawCircle(28, 28, 5, paint);
            } else {
                path.moveTo(33, 27); path.lineTo(54, 40); path.lineTo(33, 53);
            }
            path.close();
            c.drawPath(path, paint);
        } else if (audio) {
            int[] bars = {18, 36, 54, 26, 42, 16};
            for (int i = 0; i < bars.length; i++)
                box(c, 0xffffffff, 12 + 10 * i, 40 - bars[i]/2, 18 + 10 * i, 40 + bars[i]/2, 3);
            paint.setShader(null);
        } else {
            path.rewind();
            path.moveTo(25, 10); path.lineTo(48, 10); path.lineTo(63, 25); path.lineTo(63, 63);
            path.quadTo(63, 70, 56, 70); path.lineTo(25, 70); path.quadTo(18, 70, 18, 63);
            path.lineTo(18, 17); path.quadTo(18, 10, 25, 10); path.close();
            paint.setColor(0xffffffff);
            c.drawPath(path, paint);
            paint.setShader(null);
            path.rewind(); path.moveTo(48, 10); path.lineTo(48, 25); path.lineTo(63, 25); path.close();
            paint.setColor(0x99ffffff); c.drawPath(path, paint);
            if (pdf) label(c, "PDF", 22, 55, 17, 0xffffffff, 39, true);
            else for (int row = 0; row < 3; row++)
                box(c, 0xeeffffff, 27, 35+9*row, row == 2 ? 45 : 54, 39+9*row, 2);
        }
        c.restore();
    }

    private void row(Canvas c, int index) {
        int i = request.slots[index], start = top + 214 + ROW * index, cy = start + ROW / 2;
        boolean on = request.selected.contains(i);
        if (pressed == index || keyboard && focus == index || on)
            box(c, pressed == index ? 0xffd5e4ff : 0xffe9f2ff, 46, start+4, 674, start+ROW-4, 24);
        if (index > 0) box(c, 0x14082143, 172, start-1, 650, start+1, 1);
        fileIcon(c, cy, files.type(i));
        label(c, files.name(i), 172, cy-3, 30, INK, 399, true);
        String size = android.text.format.Formatter.formatShortFileSize(owner, files.size(i));
        label(c, files.type(i) + "   ·   " + size, 172, cy+36, 24, GRAY, 410, false);
        paint.setStrokeWidth(3);
        paint.setStyle(on ? Paint.Style.FILL : Paint.Style.STROKE);
        paint.setColor(on ? BLUE : 0xffb5c0d1);
        c.drawCircle(616, cy, 24, paint);
        if (on) {
            path.rewind(); path.moveTo(605, cy); path.lineTo(613, cy+8); path.lineTo(628, cy-9);
            paint.setStyle(Paint.Style.STROKE);
            paint.setStrokeWidth(5);
            paint.setStrokeJoin(Paint.Join.ROUND);
            paint.setStrokeCap(Paint.Cap.ROUND);
            paint.setColor(0xffffffff);
            c.drawPath(path, paint);
        }
    }

    private void createPanel(Canvas c) {
        String title = language.text("New document", "新建文档", "新規書類", "새 문서");
        label(c, title, 56, top+177, 27, GRAY, 600, false);
        box(c, 0xffffffff, 38, top+214, 682, top+386, 35);
        fileIcon(c, top+300, request.mime);
        label(c, request.title, 175, top+290, 35, INK, 466, true);
        label(c, request.mime, 175, top+336, 26, GRAY, 466, false);
        String destination = files.export ? language.text("Export on exit", "退出时导出", "終了時に書き出す", "종료할 때 내보내기")
                : language.text("Temporary storage", "临时存储", "一時ストレージ", "임시 저장소");
        String note = files.export ? language.text("A new file in the chosen Mac folder · up to 6 MiB",
                "将在所选 Mac 文件夹中新建文件，最多 6 MiB", "Mac の選択済みフォルダに新規保存 · 最大 6 MiB",
                "선택한 Mac 폴더에 새 파일로 저장 · 최대 6 MiB")
                : language.text("Available in this app until you exit", "仅本次会话可用，退出后清除",
                "このアプリの終了時に削除されます", "이 앱을 종료하면 삭제됩니다");
        if (!files.space()) {
            destination = language.text("Storage full", "已达到文档数量上限", "保存上限に達しました", "저장 한도에 도달했습니다");
            note = language.text("Cancel to return to your document", "轻点取消返回编辑", "キャンセルで編集に戻ります", "취소하여 편집으로 돌아가기");
        }
        label(c, destination, 360, top+492, 35, INK, 624, true);
        label(c, note, 360, top+551, 25, GRAY, 624, false);
        box(c, !canOpen() ? 0xffdfe6f1 : pressed == OPEN ? 0xff1945a4 : BLUE, 42, 1400, 678, 1516, 39);
        label(c, language.text("Save", "保存", "保存", "저장"), 360, 1471, 34,
                canOpen() ? 0xffffffff : 0xff7888a1, 540, true);
        box(c, INK, 245, 1570, 475, 1579, 5);
    }

    void draw(Canvas c) {
        if (!visible()) return;
        c.drawColor(0x640b1930);
        c.save();
        c.translate(0, offset);
        box(c, 0xfff3f6fc, 10, top, 710, 1680, 57);
        box(c, 0xffc1cbdb, 313, top+17, 407, top+26, 5);
        label(c, language.text("Cancel", "取消", "キャンセル", "취소"), 49, top+97, 29, BLUE, 160, false);
        label(c, language.text("Files", "文件", "ファイル", "파일"), 360, top+99, 40, INK, 298, true);
        if (request.creating()) {
            createPanel(c);
            c.restore();
            return;
        }
        String tip = request.limit == 1 ? language.text("Choose one file", "选择一个文件", "ファイルを1つ選択", "파일 하나 선택")
                : language.text("Select files to open", "选择要打开的文件", "開くファイルを選択", "열 파일 선택");
        label(c, tip, 56, top+177, 27, GRAY, 600, false);
        if (request.slots.length == 0) {
            label(c, language.text("No matching files", "没有匹配的文件", "該当するファイルなし", "일치하는 파일 없음"),
                    360, top+386, 36, INK, 600, true);
            label(c, language.text("Add files with --picker-file", "启动时可用 --picker-file 添加文件",
                    "--picker-file でファイルを追加", "--picker-file 옵션으로 파일 추가"),
                    360, top+442, 25, GRAY, 612, false);
        } else {
            box(c, 0xffffffff, 38, top+214, 682, top+214+ROW*request.slots.length, 35);
            for (int i = 0; i < request.slots.length; ++i) row(c, i);
        }
        if (files != null && files.editCopy && "open".equals(request.kind)) {
            String scope = files.export ? language.text("Edit copy · Export changes on exit", "编辑副本 · 退出时导出更改",
                    "コピーを編集 · 終了時に書き出す", "사본 편집 · 종료 시 변경 사항 내보내기")
                    : language.text("Edit copy · This session", "编辑副本 · 仅本次会话可用",
                    "コピーを編集 · 今回のみ", "사본 편집 · 이번 세션에서만 사용");
            label(c, scope, 360, 1366, 25, GRAY, 624, false);
        } else if (files != null && files.createEnabled && !files.editCopy)
            label(c, language.text("Local documents · This session","本地文档 · 仅限本次会话",
                    "ローカル書類 · 今回のみ","로컬 문서 · 이번 세션만"), 360, 1366, 25, GRAY, 624, false);
        else label(c, language.text("Read only · This session", "只读副本 · 仅本次会话可用",
                "読み取り専用 · 今回のみ", "읽기 전용 · 이번 세션에서만 사용"), 360, 1366, 25, GRAY, 624, false);
        int count = request.selected.size();
        box(c, count == 0 ? 0xffdfe6f1 : pressed == OPEN ? 0xff1945a4 : BLUE, 42, 1400, 678, 1516, 39);
        String open = language.text("Open", "打开", "開く", "열기") + (count == 0 ? "" : "  (" + count + ")");
        label(c, open, 360, 1471, 34, count == 0 ? 0xff7888a1 : 0xffffffff, 540, true);
        box(c, INK, 245, 1570, 475, 1579, 5);
        c.restore();
    }
}
