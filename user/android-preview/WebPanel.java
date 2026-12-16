package org.bndroid.preview;

import android.app.Activity;
import android.app.Dialog;
import android.content.Intent;
import android.graphics.Canvas;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.drawable.GradientDrawable;
import android.net.Uri;
import android.os.IBinder;
import android.os.Looper;
import android.os.Parcel;
import android.os.RemoteException;
import android.text.TextUtils;
import android.util.Log;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.view.Window;
import android.view.WindowManager;
import android.webkit.CookieManager;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebChromeClient;
import android.webkit.WebViewClient;
import android.widget.LinearLayout;
import android.widget.TextView;

/** Android window adapter for an implicit foreground VIEW request. */
final class WebPanel {
    private static final String TAG = "bndroid-preview";
    private final IBinder grant;
    private final PanelHost panels;
    private final boolean network;
    private final PreviewLanguage language;
    private Dialog panel;
    private WebView page;
    private Activity owner;

    WebPanel(IBinder grant, PreviewLanguage language, PanelHost panels, boolean network) {
        this.panels = panels;
        this.network = network;
        this.grant = grant;
        this.language = language;
    }

    private boolean allowed(IBinder token, String url) {
        if (url == null || url.length() > 1024) return false;
        Parcel data = Parcel.obtain(grant), reply = Parcel.obtain();
        try {
            data.writeInterfaceToken(ToastOverlay.GRANT);
            data.writeStrongBinder(token);
            data.writeString(url);
            if (!grant.transact(20, data, reply, 0)) return false;
            reply.readException();
            return reply.readBoolean() && reply.dataAvail() == 0;
        } catch (RemoteException | RuntimeException failure) {
            return false;
        } finally {
            reply.recycle();
            data.recycle();
        }
    }

    boolean open(Activity activity, IBinder token, Intent intent) {
        if (Looper.myLooper() != Looper.getMainLooper() || panel != null
                || !Intent.ACTION_VIEW.equals(intent.getAction()) || intent.getComponent() != null
                || intent.getPackage() != null || intent.getSelector() != null
                || intent.getType() != null || intent.getClipData() != null
                || intent.getFlags() != 0 || activity.isFinishing() || activity.isDestroyed()) return false;
        String url = intent.getDataString();
        if (!allowed(token, url)) return false;
        try {
            create(activity, token, url);
            Log.i(TAG, "PREVIEW_WEB_OPEN");
            return true;
        } catch (RuntimeException | LinkageError unavailable) {
            close();
            Log.w(TAG, "PREVIEW_WEB_UNAVAILABLE " + unavailable.getClass().getSimpleName());
            return false;
        }
    }

    void pause(Activity activity) {
        if (owner != activity) return;
        if (activity.isFinishing() || activity.isChangingConfigurations()) close();
        else if (page != null) page.onPause();
    }

    void resume(Activity activity) {
        if (owner == activity && page != null) page.onResume();
    }

    void destroy(Activity activity) {
        if (owner == activity) close();
    }

    private void close() {
        Dialog old = panel;
        WebView view = page;
        panel = null;
        page = null;
        owner = null;
        if (old != null) {
            old.setOnDismissListener(null);
            if (old.isShowing()) old.dismiss();
        }
        if (view != null) {
            if (view.getParent() instanceof ViewGroup)
                ((ViewGroup)view.getParent()).removeView(view);
            view.stopLoading();
            view.destroy();
        }
        Log.i(TAG, "PREVIEW_WEB_CLOSED");
    }

    private TextView text(String label, int size, int color) {
        TextView view = new TextView(owner);
        view.setGravity(Gravity.CENTER);
        view.setSingleLine(true);
        view.setTextSize(TypedValue.COMPLEX_UNIT_PX, size);
        view.setTextColor(color);
        view.setText(label);
        return view;
    }

    private static GradientDrawable fill(int color, int radius) {
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(color);
        shape.setCornerRadius(radius);
        return shape;
    }

    private View unavailable(WebView web) {
        LinearLayout content = new LinearLayout(owner);
        content.setGravity(Gravity.CENTER);
        content.setOrientation(LinearLayout.VERTICAL);
        content.setBackgroundColor(0xfff8f9fc);
        content.setClickable(true);
        content.setPadding(56, 0, 56, 104);
        View symbol = new View(owner) {
            final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
            @Override protected void onDraw(Canvas c) {
                paint.setColor(0xffe3edfc);
                paint.setStyle(Paint.Style.FILL);
                c.drawCircle(80, 80, 77, paint);
                paint.setColor(0xff316bd3);
                paint.setStyle(Paint.Style.STROKE);
                paint.setStrokeWidth(6);
                paint.setStrokeCap(Paint.Cap.ROUND);
                c.drawCircle(80, 80, 44, paint);
                c.drawOval(61, 36, 99, 124, paint);
                c.drawLine(36, 80, 124, 80, paint);
                paint.setColor(0xffe3edfc);
                paint.setStrokeWidth(18);
                c.drawLine(37, 37, 123, 123, paint);
                paint.setColor(0xff316bd3);
                paint.setStrokeWidth(7);
                c.drawLine(37, 37, 123, 123, paint);
            }
        };
        content.addView(symbol, 160, 160);
        TextView title = text(language.text("Page unavailable", "无法打开网页", "ページを開けません",
                "페이지를 열 수 없습니다"), 37, 0xff18223a);
        title.setTypeface(android.graphics.Typeface.DEFAULT_BOLD);
        content.addView(title, -1, 112);
        TextView detail = text(network
                ? language.text("Check the connection or the allowed sites for this session.",
                        "请检查网络连接或本次会话允许访问的网站。", "接続とこのセッションで許可したサイトを確認してください。",
                        "연결 상태와 이 세션에서 허용된 사이트를 확인하세요.")
                : language.text("This session is offline.", "本次会话未启用网络。", "このセッションはオフラインです。",
                        "현재 세션은 오프라인입니다."), 28, 0xff5b6475);
        detail.setSingleLine(false);
        detail.setMaxLines(3);
        detail.setPadding(0, 0, 0, 56);
        content.addView(detail, -1, -2);
        TextView retry = text(language.text("Try Again", "重新加载", "再読み込み", "다시 시도"), 30, Color.WHITE);
        retry.setBackground(fill(0xff0867dc, 43));
        retry.setOnClickListener(v -> { if (page == web) web.reload(); });
        content.addView(retry, 278, 86);
        content.setVisibility(View.GONE);
        return content;
    }

    private void create(Activity activity, IBinder token, String url) {
        owner = activity;
        Dialog window = new Dialog(activity, android.R.style.Theme_Material_Light_NoActionBar);
        panel = window;
        window.setOwnerActivity(activity);
        window.setOnDismissListener(ignored -> { if (panel == window) close(); });
        window.setOnKeyListener((dialog, key, event) -> {
            if (key != KeyEvent.KEYCODE_BACK || page == null) return false;
            if (event.getAction() == KeyEvent.ACTION_UP) {
                if (page.canGoBack()) page.goBack();
                else close();
            }
            return true;
        });
        LinearLayout body = new LinearLayout(activity);
        body.setOrientation(LinearLayout.VERTICAL);
        body.setBackgroundColor(Color.WHITE);
        LinearLayout bar = new LinearLayout(activity);
        bar.setGravity(Gravity.CENTER_VERTICAL);
        bar.setPadding(18, 8, 18, 8);
        bar.setBackgroundColor(0xfff8f9fc);
        TextView done = text(language.text("Done", "完成", "完了", "완료"), 30, 0xff0066d7);
        done.setOnClickListener(v -> close());
        bar.addView(done, 104, 88);
        TextView address = text(Uri.parse(url).getHost(), 27, 0xff19253a);
        address.setEllipsize(TextUtils.TruncateAt.MIDDLE);
        address.setTextDirection(View.TEXT_DIRECTION_LTR);
        address.setPadding(20,0,20,0);
        address.setBackground(fill(0xffe9edf4, 38));
        bar.addView(address, new LinearLayout.LayoutParams(0, 72, 1));
        View reload = new View(activity) {
            final Paint p = new Paint(Paint.ANTI_ALIAS_FLAG);
            @Override protected void onDraw(Canvas c) {
                p.setColor(0xff0066d7);
                p.setStrokeWidth(4);
                p.setStyle(Paint.Style.STROKE);
                p.setStrokeCap(Paint.Cap.ROUND);
                c.drawArc(36, 28, 68, 60, 0, 310, false, p);
                c.drawLine(64, 20, 64, 32, p);
                c.drawLine(64, 32, 52, 32, p);
            }
        };
        reload.setContentDescription(language.text("Reload", "刷新", "再読み込み", "새로고침"));
        reload.setOnClickListener(v -> { if (page != null) page.reload(); });
        bar.addView(reload,104,88);
        body.addView(bar, -1, 104);
        WebView web = new WebView(activity);
        page = web;
        WebSettings settings = web.getSettings();
        settings.setAllowFileAccess(false);
        settings.setAllowContentAccess(false);
        // This renderer has no native interface or local file access. Only
        // session-pinned HTTPS origins may use JavaScript for client rendering.
        boolean scripts = network && url.startsWith("https://");
        settings.setJavaScriptEnabled(scripts);
        settings.setDomStorageEnabled(scripts);
        settings.setJavaScriptCanOpenWindowsAutomatically(false);
        settings.setSupportMultipleWindows(false);
        settings.setMixedContentMode(WebSettings.MIXED_CONTENT_NEVER_ALLOW);
        settings.setGeolocationEnabled(false);
        CookieManager.getInstance().setAcceptThirdPartyCookies(web, false);
        FrameLayout viewport = new FrameLayout(activity);
        viewport.setBackgroundColor(Color.WHITE);
        View failure = unavailable(web);
        View loading = new View(activity);
        loading.setBackgroundColor(0xff087cff);
        loading.setPivotX(0);
        loading.setScaleX(.06f);
        viewport.addView(web, -1, -1);
        viewport.addView(failure, -1, -1);
        viewport.addView(loading, -1, 4);
        web.setWebChromeClient(new WebChromeClient() {
            @Override public void onProgressChanged(WebView view, int value) {
                if (page != view) return;
                loading.setVisibility(value < 100 ? View.VISIBLE : View.GONE);
                loading.setScaleX(Math.max(.06f, value * .01f));
            }
        });
        web.setWebViewClient(new WebViewClient() {
            @Override public void onPageStarted(WebView view, String value, Bitmap icon) {
                if (page != view) return;
                failure.setVisibility(View.GONE);
                if (allowed(token, value)) address.setText(Uri.parse(value).getHost());
            }
            @Override public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
                String target = request.getUrl().toString();
                return page != view || !request.isForMainFrame()
                        || (scripts && !target.startsWith("https://")) || !allowed(token, target);
            }
            @Override public void onPageFinished(WebView view, String value) {
                if (page != view) return;
                if (allowed(token, value)) address.setText(Uri.parse(value).getHost());
                Log.i(TAG, "PREVIEW_WEB_FINISHED");
                view.invalidate();
            }
            @Override public void onReceivedError(WebView view, WebResourceRequest request,
                    WebResourceError error) {
                if (page == view && request.isForMainFrame()) {
                    failure.setVisibility(View.VISIBLE);
                    Log.i(TAG, "PREVIEW_WEB_ERROR code=" + error.getErrorCode());
                }
            }
        });
        body.addView(viewport, new LinearLayout.LayoutParams(-1, 0, 1));
        window.setContentView(body);
        Window target = window.getWindow();
        target.setGravity(Gravity.CENTER);
        target.setLayout(-1,-1);
        target.addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        target.clearFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND);
        window.show();
        panels.webSheet(owner, target.getDecorView());
        web.loadUrl(url);
    }
}
