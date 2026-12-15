package org.bndroid.preview;

import android.content.Intent;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.ColorFilter;
import android.graphics.Paint;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.Typeface;
import android.graphics.drawable.Drawable;
import android.provider.Settings;
import android.text.Editable;
import android.text.InputType;
import android.text.TextWatcher;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.View;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import java.util.ArrayList;
import java.util.List;

/** Search and personalization are real views, accessible by keyboard and TalkBack. */
final class HomeSheet extends FrameLayout {
    final int kind;
    private final HomeActivity home;
    private final LinearLayout sheet, content;
    private final ScrollView scroll;
    private EditText query;
    private TextView clear;
    private LaunchTarget first;

    HomeSheet(HomeActivity owner, int kind) {
        super(owner);
        this.home = owner;
        this.kind = kind;
        setWillNotDraw(false);
        setOnClickListener(v -> home.dismiss(true));
        sheet = new LinearLayout(home) {
            @Override protected void onDraw(Canvas c) {
                super.onDraw(c);
                if (kind != LaunchTarget.STYLE) return;
                c.save();
                c.translate(-getLeft(),-getTop());
                home.wall.frost(c);
                c.drawColor(0xa313203c);
                c.restore();
            }
        };
        sheet.setWillNotDraw(false);
        sheet.setOrientation(LinearLayout.VERTICAL);
        sheet.setClipToOutline(true);
        sheet.setPadding(px(12), px(15), px(12), px(15));
        sheet.setBackground(home.surface(kind == LaunchTarget.STYLE ? 0xd51b2338
                : kind == LaunchTarget.LIBRARY ? 0x30152238 : 0x9a121c39, 36));
        sheet.setClickable(true);
        boolean library = kind == LaunchTarget.LIBRARY;
        boolean tools = kind == LaunchTarget.TOOLS;
        addView(sheet, new LayoutParams(-1, library || tools ? -1 : -2, Gravity.BOTTOM));
        LinearLayout header = new LinearLayout(home);
        header.setGravity(Gravity.CENTER_VERTICAL);
        String title = library ? home.t("App Library", "应用库", "アプリ一覧", "앱 보관함")
                : tools ? home.t("Tools", "工具", "ツール", "도구")
                : kind == LaunchTarget.STYLE ? home.t("Customize", "自定", "カスタマイズ", "사용자화")
                : kind == LaunchTarget.WALL ? home.t("Wallpaper", "壁纸", "壁紙", "배경화면")
                : kind == LaunchTarget.PREVIEW ? home.t("Preview", "预览", "プレビュー", "미리보기")
                : home.t("Home language", "桌面语言", "ホームの言語", "홈 언어");
        setAccessibilityPaneTitle(title);
        TextView label = home.text(title, 23);
        label.setPadding(px(6), 0, 0, 0);
        label.setGravity(Gravity.START | Gravity.CENTER_VERTICAL);
        label.setTypeface(Typeface.DEFAULT_BOLD);
        header.addView(label, new LinearLayout.LayoutParams(0, px(48), 1));
        TextView close = home.text("×", 24);
        close.setContentDescription(home.t("Close", "关闭", "閉じる", "닫기"));
        close.setBackground(home.surface(0x22d4ddff, 22));
        close.setOnClickListener(v -> home.dismiss(true));
        header.addView(close, new LinearLayout.LayoutParams(px(42), px(42)));
        sheet.addView(header, -1, -2);
        if (library) {
            // Keep shelves visible until the person actively enters search.
            sheet.setFocusable(true);
            sheet.setFocusableInTouchMode(true);
            sheet.requestFocus();
            query = new EditText(home);
            query.setTextSize(16);
            query.setHint(home.t("Search apps", "搜索应用", "アプリを検索", "앱 검색"));
            query.setTextColor(Color.WHITE);
            query.setHintTextColor(0xffbdc9e2);
            query.setBackground(home.surface(0x39e0ebff, 24));
            query.setPadding(px(14), 0, px(43), 0);
            query.setFilters(new android.text.InputFilter[]{new android.text.InputFilter.LengthFilter(255)});
            query.setImportantForAutofill(IMPORTANT_FOR_AUTOFILL_NO);
            query.setImportantForContentCapture(IMPORTANT_FOR_CONTENT_CAPTURE_NO);
            query.setCompoundDrawablesWithIntrinsicBounds(new Lens(px(18)), null, null, null);
            query.setCompoundDrawablePadding(px(10));
            query.setSingleLine();
            query.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
            query.setImeOptions(EditorInfo.IME_ACTION_SEARCH);
            query.setOnEditorActionListener((v, action, event) -> {
                if (action == EditorInfo.IME_ACTION_SEARCH || (event != null && event.getKeyCode() == KeyEvent.KEYCODE_ENTER
                        && event.getAction() == KeyEvent.ACTION_DOWN)) {
                    if (first != null) home.open(first, v);
                    return true;
                }
                return false;
            });
            query.setOnFocusChangeListener((v, focused) -> {
                if (query.length() == 0) filter();
            });
            query.addTextChangedListener(new TextWatcher() {
                @Override public void beforeTextChanged(CharSequence s, int start, int count, int after) {}
                @Override public void onTextChanged(CharSequence s, int start, int before, int count) { filter(); }
                @Override public void afterTextChanged(Editable s) {}
            });
            LinearLayout.LayoutParams input = new LinearLayout.LayoutParams(-1, px(45));
            input.setMargins(px(2), px(12), px(2), px(14));
            FrameLayout field = new FrameLayout(home);
            field.addView(query, -1, -1);
            clear = home.text("×", 21);
            clear.setVisibility(GONE);
            clear.setContentDescription(home.t("Clear search", "清除搜索", "検索をクリア", "검색어 지우기"));
            clear.setOnClickListener(v -> {
                query.getText().clear();
                query.requestFocus();
                home.getSystemService(InputMethodManager.class).showSoftInput(query, InputMethodManager.SHOW_IMPLICIT);
            });
            field.addView(clear, new LayoutParams(px(44), -1, Gravity.END));
            sheet.addView(field, input);
        }
        scroll = new ScrollView(home);
        scroll.setVerticalScrollBarEnabled(false);
        scroll.setOverScrollMode(OVER_SCROLL_IF_CONTENT_SCROLLS);
        content = column();
        scroll.addView(content, -1, -2);
        if (tools) {
            sheet.addView(new ToolPanel(home),new LinearLayout.LayoutParams(-1,0,1));
            return;
        }
        sheet.addView(scroll, new LinearLayout.LayoutParams(-1, library ? 0 : -2, library ? 1 : 0));
        if (library) filter();
        else if (kind == LaunchTarget.WALL) wallpapers();
        else if (kind == LaunchTarget.STYLE) new Customize(home, content);
        else if (kind == LaunchTarget.PREVIEW) preview();
        else languages();
    }

    private int px(float dp) { return home.px(dp); }

    private LinearLayout column() {
        LinearLayout result = new LinearLayout(home);
        result.setOrientation(LinearLayout.VERTICAL);
        return result;
    }

    @Override protected void onDraw(Canvas c) {
        if (kind != LaunchTarget.STYLE) home.wall.frost(c);
        c.drawColor(kind == LaunchTarget.STYLE ? 0x15000921 : 0x5d08142a);
    }

    void dragBack(float progress, int direction) {
        if (home.motion.reduced()) return;
        sheet.animate().cancel();
        float position = 1-(1-progress)*(1-progress);
        sheet.setTranslationX(position * px(26) * direction);
        sheet.setScaleX(1-.11f*position);
        sheet.setScaleY(1-.11f*position);
        sheet.setTranslationY(position * px(28));
        setAlpha(1-.62f*position);
    }

    void cancelBack() {
        animate().alpha(1).setDuration(home.motion.duration(180)).start();
        sheet.animate().scaleX(1).scaleY(1).translationX(0).translationY(0)
                .setInterpolator(Motion.SPRING).setDuration(home.motion.duration(380)).start();
    }

    void depart(Runnable remove) {
        sheet.animate().cancel();
        boolean library = kind == LaunchTarget.LIBRARY;
        sheet.animate().translationY(home.px(library ? 27 : 149)).scaleX(.91f).scaleY(.91f)
                .setInterpolator(Motion.EASE).setDuration(250).start();
        animate().alpha(0).setDuration(221).withEndAction(remove).start();
    }

    void appear(boolean keyboard) {
        if (!home.motion.reduced()) {
            setAlpha(0);
            animate().alpha(1).setDuration(205).start();
            float scale = kind == LaunchTarget.LIBRARY ? 1.08f : .91f;
            sheet.setTranslationY(px(kind == LaunchTarget.LIBRARY ? -14 : 158));
            sheet.setScaleX(scale);
            sheet.setScaleY(scale);
            sheet.animate().scaleX(1).scaleY(1).translationY(0).setInterpolator(Motion.SPRING).setDuration(460).start();
        }
        if (keyboard && query != null) query.postDelayed(() -> {
            if (isAttachedToWindow() && home.panel == this && query.requestFocus())
                home.getSystemService(InputMethodManager.class).showSoftInput(query, InputMethodManager.SHOW_IMPLICIT);
        }, 135);
    }

    void insets(int top, int bottom) {
        setPadding(px(10), top + px(16), px(10), bottom + px(10));
    }

    void filter() {
        if (query == null || content == null) return;
        if (clear != null) clear.setVisibility(query.length() == 0 ? GONE : VISIBLE);
        List<LaunchTarget> results = new ArrayList<>();
        String match = AppSearch.key(query.getText().toString());
        List<LaunchTarget> partial = new ArrayList<>(), other = new ArrayList<>();
        List<LaunchTarget> candidates = new ArrayList<>(home.applications);
        if (!match.isEmpty()) {
            candidates.addAll(home.desktop.apps.locals);
            for (LaunchTarget tool : home.desktop.apps.tools)
                if (tool.component == null) candidates.add(tool);
        }
        for (LaunchTarget item : candidates) {
            int score = item.search.score(match);
            if (score == 0) results.add(item);
            else if (score == 1) partial.add(item);
            else if (score == 2) other.add(item);
        }
        // Retain locale collation within each group. An exact label is
        // always ahead of package, transliteration and substring matches.
        results.addAll(partial);
        results.addAll(other);
        content.removeAllViews();
        first = results.isEmpty() ? null : results.get(0);
        if (query.length() == 0 && !results.isEmpty() && !query.isFocused()) {
            new AppGroups(home, content, results);
        } else if (results.isEmpty()) {
            content.addView(home.text(home.t("No apps found", "未找到应用", "アプリが見つかりません",
                    "앱을 찾을 수 없습니다"), 16), -1, px(100));
        } else {
            LinearLayout row = null;
            int index = 0;
            for (LaunchTarget result : results) {
                if (index++ % 4 == 0) {
                    row = new LinearLayout(home);
                    row.setWeightSum(4);
                    content.addView(row, -1, px(95));
                }
                row.addView(new LaunchTarget.Tile(home, result, false), new LinearLayout.LayoutParams(0, -1, 1));
            }
        }
        scroll.scrollTo(0, 0);
    }

    private void wallpapers() {
        LinearLayout options = new LinearLayout(home);
        int selected = home.prefs.getInt("wall", Wallpaper.PRISM);
        int[] ids = {Wallpaper.PRISM, 0, 1, PhotoWall.PHOTO};
        int count = home.customWall == null ? 3 : 4;
        for (int i = 0; i < count; i++) {
            final int id = ids[i];
            String name = id == Wallpaper.PRISM ? home.t("Prism", "棱镜", "プリズム", "프리즘") :
                    id == 0 ? home.t("Alpine", "雪山", "雪山", "설산") :
                    id == 1 ? home.t("Cove", "海湾", "入り江", "해변")
                            : home.t("Photo", "照片", "写真", "사진");
            LinearLayout option = column();
            option.setContentDescription(name);
            option.setSelected(selected == id);
            option.setOnClickListener(v -> home.setWall(id));
            option.setPadding(px(4), px(4), px(4), px(4));
            option.setBackground(home.surface(selected == id ? 0xba496fea : 0x22415475, 20));
            ImageView preview = new ImageView(home);
            preview.setBackground(home.surface(Color.BLACK, 17));
            preview.setClipToOutline(true);
            preview.setScaleType(ImageView.ScaleType.CENTER_CROP);
            preview.setImageBitmap(id == PhotoWall.PHOTO ? home.customWall : Wallpaper.image(home, Wallpaper.asset(id)));
            option.addView(preview, -1, px(count == 3 ? 177 : 145));
            TextView caption = home.text(name, count == 4 ? 12 : 14);
            caption.setSingleLine();
            option.addView(caption, -1, px(39));
            LinearLayout.LayoutParams box = new LinearLayout.LayoutParams(0, -2, 1);
            box.setMargins(px(5), px(15), px(5), px(5));
            options.addView(option, box);
        }
        content.addView(options, -1, -2);
        photoAction(home.t("Choose a photo", "选择照片", "写真を選択", "사진 선택"), home::choosePhoto);
        if (CameraOutput.available(home))
            photoAction(home.t("Take a photo","拍摄照片","写真を撮る","사진 촬영"),home::takePhoto);
    }

    private void preview() {
        FrameLayout frame = new FrameLayout(home);
        frame.setBackground(home.surface(0xff0b1533, 21));
        frame.setClipToOutline(true);
        ImageView photo = new ImageView(home);
        photo.setScaleType(ImageView.ScaleType.CENTER_CROP);
        photo.setImageBitmap(home.candidate());
        photo.setColorFilter(0x46081222);
        frame.addView(photo);
        TextView time = home.text(new java.text.SimpleDateFormat("HH:mm", home.language.locale)
                .format(new java.util.Date()), 30);
        time.setTypeface(Typeface.create("sans-serif-light", Typeface.NORMAL));
        time.setShadowLayer(px(3), 0, px(1), 0x65051432);
        frame.addView(time, new LayoutParams(-1, px(101), Gravity.TOP));
        LinearLayout.LayoutParams sample = new LinearLayout.LayoutParams(px(162), px(360));
        sample.gravity = Gravity.CENTER;
        sample.setMargins(0, px(12), 0, px(10));
        content.addView(frame, sample);
        photoAction(home.t("Set wallpaper", "设为壁纸", "壁紙に設定", "배경화면으로 설정"), home::usePreview);
    }

    private void photoAction(String label, Runnable action) {
        TextView pick = home.text(label, 17);
        pick.setBackground(home.surface(0xe33468ce, 17));
        pick.setOnClickListener(v -> action.run());
        LinearLayout.LayoutParams box = new LinearLayout.LayoutParams(-1, px(52));
        box.setMargins(px(4), px(10), px(4), px(3));
        content.addView(pick, box);
    }

    private void languages() {
        for (int i = 0; i < PreviewLanguage.NAMES.length; i++) {
            final int id = i;
            boolean active = i == home.language.index();
            TextView option = home.text(PreviewLanguage.NAMES[i] + (active ? "    ✓" : ""), 18);
            option.setSelected(active);
            option.setGravity(Gravity.CENTER_VERTICAL | Gravity.START);
            option.setPadding(px(18), 0, px(18), 0);
            option.setBackground(home.surface(active ? 0xbf3863db : 0x18bacdef, 16));
            option.setOnClickListener(v -> home.setLanguage(id));
            LinearLayout.LayoutParams box = new LinearLayout.LayoutParams(-1, px(56));
            box.setMargins(0, px(9), 0, 0);
            content.addView(option, box);
        }
        TextView system = home.text(home.t("Android language settings", "Android 系统语言",
                "Android の言語設定", "Android 언어 설정") + "   ›", 15);
        system.setTextColor(0xffa3d9ff);
        system.setOnClickListener(v -> {
            Intent intent = new Intent(Settings.ACTION_LOCALE_SETTINGS);
            try { home.startActivity(intent); }
            catch (android.content.ActivityNotFoundException error) {
                home.startActivity(new Intent(Settings.ACTION_SETTINGS));
            }
        });
        content.addView(system, -1, px(56));
    }

    static final class Lens extends Drawable {
        private final Paint p = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final int side;
        Lens(int pixels) {
            side = pixels;
            p.setColor(Color.WHITE);
            p.setStrokeWidth(.094f);
            p.setStyle(Paint.Style.STROKE);
            p.setStrokeCap(Paint.Cap.ROUND);
        }
        @Override public int getIntrinsicHeight() { return side; }
        @Override public int getIntrinsicWidth() { return side; }
        @Override public void draw(Canvas c) {
            Rect area = getBounds();
            c.save();
            c.translate(area.left, area.top);
            c.scale(area.width(), area.height());
            c.drawCircle(.414f, .414f, .323f, p);
            c.drawLine(.65f, .65f, .913f, .913f, p);
            c.restore();
        }
        @Override public int getOpacity() { return PixelFormat.TRANSLUCENT; }
        @Override public void setAlpha(int a) { p.setAlpha(a); }
        @Override public void setColorFilter(ColorFilter f) { p.setColorFilter(f); }
    }
}
