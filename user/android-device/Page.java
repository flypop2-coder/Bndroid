package org.bndroid.device;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Intent;
import android.content.res.Configuration;
import android.content.pm.PackageManager;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.content.res.ColorStateList;
import android.net.Uri;
import android.os.Bundle;
import android.provider.Settings;
import android.view.Gravity;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

/** Shared presentation and foreground permission handling for the APK. */
abstract class Page extends Activity {
    static final int BLUE=0xff0075ff, WHITE=0xffffffff, RED=0xffff3b43, GREEN=0xff16be57;
    static final int ROW=-1, FIT=-2;
    LinearLayout body;
    int ink, muted, paper, card, tint;
    boolean live, dark;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        dark = (getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK)
                == Configuration.UI_MODE_NIGHT_YES;
        ink = dark ? 0xfff6f7fb : 0xff111217;
        muted = dark ? 0xffa3a5ae : 0xff676a75;
        paper = dark ? 0xff09090c : 0xfff3f3f8;
        card = dark ? 0xff1c1c20 : WHITE;
        tint = dark ? 0xff57aaff : 0xff0068df;
        getWindow().setDecorFitsSystemWindows(false);
        getWindow().setNavigationBarContrastEnforced(false);
        getWindow().setStatusBarContrastEnforced(false);
        getWindow().getDecorView().post(()->bars(!(this instanceof CameraActivity) && !dark));
    }

    void bars(boolean light) {
        WindowInsetsController control=getWindow().getDecorView().getWindowInsetsController();
        int mask=WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS|
                WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
        if (control!=null) control.setSystemBarsAppearance(light?mask:0,mask);
    }

    @Override protected void onResume() {super.onResume();live=true;}
    @Override protected void onPause() {live=false;super.onPause();}

    int dp(float n) { return Math.round(n*getResources().getDisplayMetrics().density); }
    String s(int id) {return getString(id);}
    void toast(int id) { Toast.makeText(this,id,Toast.LENGTH_SHORT).show(); }

    void lightScreen(boolean enabled) {
        if (enabled) getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        else getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
    }

    void page(int title,boolean back) {
        ScrollView scroll=new ScrollView(this);
        scroll.setFillViewport(true);
        scroll.setBackgroundColor(paper);
        scroll.setVerticalScrollBarEnabled(false);
        body=column();
        body.setGravity(Gravity.CENTER_HORIZONTAL);
        scroll.addView(body,ROW,FIT);
        scroll.setOnApplyWindowInsetsListener((v,w)->{
            android.graphics.Insets i=w.getInsets(WindowInsets.Type.systemBars()|WindowInsets.Type.displayCutout());
            int pad=Math.max(dp(19),(v.getWidth()-i.left-i.right-dp(530))/2);
            body.setPadding(i.left+pad,i.top+dp(back?4:28),i.right+pad,i.bottom+dp(28));
            return w;
        });
        setContentView(scroll);
        if (back) {
            TextView leave=label("‹  "+s(R.string.back),18,tint,500);
            leave.setId(R.id.back);
            leave.setGravity(Gravity.CENTER);
            leave.setMinHeight(dp(48));
            leave.setMinWidth(dp(62));
            leave.setOnClickListener(v->finish());
            LinearLayout.LayoutParams p=new LinearLayout.LayoutParams(FIT,FIT);
            p.gravity=Gravity.START;
            body.addView(leave,p);
        }
        TextView heading=label(s(title),34,ink,750);
        heading.setAccessibilityHeading(true);
        heading.setLetterSpacing(-.035f);
        heading.setPadding(dp(2),0,0,dp(18));
        body.addView(heading,ROW,FIT);
    }

    TextView label(CharSequence text,float sp,int color,int weight) {
        TextView view=new TextView(this);
        view.setText(text);
        view.setTextColor(color);
        view.setTextSize(sp);
        view.setIncludeFontPadding(false);
        view.setTypeface(Typeface.create(Typeface.DEFAULT,weight,false));
        return view;
    }
    TextView note(int id) {
        TextView v=label(s(id),14,muted,400);
        v.setPadding(dp(10),dp(13),dp(10),dp(16));
        v.setLineSpacing(dp(3),1);
        return v;
    }
    LinearLayout row() {
        LinearLayout view=new LinearLayout(this);
        view.setGravity(Gravity.CENTER_VERTICAL);
        return view;
    }
    LinearLayout column() {
        LinearLayout view=row();view.setOrientation(LinearLayout.VERTICAL);return view;
    }
    GradientDrawable shape(int color,float radius) {
        GradientDrawable d=new GradientDrawable();
        d.setColor(color);
        d.setCornerRadius(dp(radius));
        return d;
    }
    LinearLayout panel() {
        LinearLayout group=column();
        group.setBackground(shape(card,24));
        group.setClipToOutline(true);
        return group;
    }
    void divider(LinearLayout parent, int inset) {
        View line=new View(this);
        line.setBackgroundColor(dark?0x42ffffff:0x223c3c43);
        LinearLayout.LayoutParams p=new LinearLayout.LayoutParams(ROW,Math.max(1,dp(.5f)));
        p.setMarginStart(dp(inset));
        parent.addView(line,p);
    }
    void space(LinearLayout parent,int height) {parent.addView(new View(this),1,dp(height));}

    TextView button(int id,int text,int color,int background,View.OnClickListener listener) {
        TextView view=label(s(text),17,color,600);
        view.setId(id);
        view.setMinHeight(dp(51));
        view.setMinWidth(dp(51));
        view.setGravity(Gravity.CENTER);
        view.setPadding(dp(12),dp(8),dp(12),dp(8));
        view.setBackground(new RippleDrawable(ColorStateList.valueOf(0x25808ca5),
                shape(background,40),shape(WHITE,40)));
        view.setOnClickListener(listener);
        view.setAccessibilityDelegate(new View.AccessibilityDelegate(){
            @Override public void onInitializeAccessibilityNodeInfo(View v,android.view.accessibility.AccessibilityNodeInfo info) {
                super.onInitializeAccessibilityNodeInfo(v,info);
                info.setClassName(android.widget.Button.class.getName());
            }
        });
        return view;
    }
    boolean has(String permission) {return checkSelfPermission(permission)==PackageManager.PERMISSION_GRANTED;}
    void permissionNeeded(int explanation) {
        if (isFinishing() || isDestroyed()) return;
        new AlertDialog.Builder(this).setTitle(R.string.permission).setMessage(explanation)
            .setNegativeButton(R.string.cancel,null).setPositiveButton(R.string.settings,(d,w)->{
                try {startActivity(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                        Uri.fromParts("package",getPackageName(),null)));}
                catch (RuntimeException lost) {toast(R.string.unavailable);}
            }).show();
    }
}
