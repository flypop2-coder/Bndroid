package org.bndroid.device;

import android.Manifest;
import android.app.AlertDialog;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Bundle;
import android.telecom.TelecomManager;
import android.telephony.TelephonyManager;
import android.view.Gravity;
import android.view.View;
import android.widget.LinearLayout;
import android.widget.TextView;

/** Foreground keypad. Only explicit local key presses build a number. The
 * carrier, emergency handling and in-call UI stay with Android Telecom. */
public final class DialActivity extends Page {
    private final StringBuilder number=new StringBuilder();
    private TextView display,call,erase;
    private AlertDialog prompt;

    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        getWindow().addFlags(android.view.WindowManager.LayoutParams.FLAG_SECURE);
        page(R.string.phone,true);
        display=label("",37,ink,500);
        display.setId(R.id.dial_digits);
        display.setMinHeight(dp(71));
        display.setSingleLine();
        display.setTextDirection(View.TEXT_DIRECTION_LTR);
        display.setGravity(Gravity.CENTER);
        display.setAutoSizeTextTypeUniformWithConfiguration(14,37,1,android.util.TypedValue.COMPLEX_UNIT_SP);
        body.addView(display,ROW,FIT);
        space(body,15);
        int size=dp(Math.min(76,Math.max(50,(getResources().getConfiguration().screenWidthDp-92)/3)));
        String keys="123456789+0";
        for (int y=0;y<4;y++) {
            LinearLayout group=row();
            group.setGravity(Gravity.CENTER);
            group.setLayoutDirection(View.LAYOUT_DIRECTION_LTR);
            for (int x=0;x<3;x++) {
                int index=y*3+x;
                boolean remove=index==11;
                char digit=remove?'⌫':keys.charAt(index);
                TextView key=label(Character.toString(digit),remove?25:32,ink,450);
                key.setGravity(Gravity.CENTER);
                key.setBackground(new android.graphics.drawable.RippleDrawable(
                        android.content.res.ColorStateList.valueOf(0x2638638a),shape(card,60),shape(WHITE,60)));
                if (remove) {
                    erase=key;
                    key.setId(R.id.dial_erase);
                    key.setContentDescription(s(R.string.erase));
                    key.setOnClickListener(v->{ if(number.length()>0)number.setLength(number.length()-1);update(); });
                    key.setOnLongClickListener(v->{number.setLength(0);update();return true;});
                } else {
                    key.setOnClickListener(v->{if (Hardware.dial(number.length(),digit)) number.append(digit);update();});
                }
                LinearLayout.LayoutParams p=new LinearLayout.LayoutParams(size,size);
                p.setMargins(dp(7),dp(5),dp(7),dp(5));
                group.addView(key,p);
            }
            body.addView(group,ROW,FIT);
        }
        space(body,16);
        call=button(R.id.dial_call,R.string.call,WHITE,0xff129e45,v->prepare());
        body.addView(call,dp(186),FIT);
        body.addView(note(R.string.call_tip),ROW,FIT);
        body.addView(button(R.id.dial_system,R.string.system_phone,tint,card,v->system()),ROW,FIT);
        update();
    }

    private void update() {
        display.setText(number.toString());
        erase.setEnabled(number.length()>0);
        erase.setAlpha(erase.isEnabled()?1f:.45f);
        call.setEnabled(number.length()>0 && !number.toString().equals("+"));
        call.setAlpha(call.isEnabled()?1:.5f);
    }

    private void system() {
        if (!live) return;
        try {
            Intent i=new Intent(Intent.ACTION_DIAL);
            if (call.isEnabled()) i.setData(Uri.fromParts("tel",number.toString(),null));
            startActivity(i);
        } catch (RuntimeException missing) {toast(R.string.dial_error);}
    }

    private void prepare() {
        if (!live || !call.isEnabled()) return;
        if (!getPackageManager().hasSystemFeature(android.os.Build.VERSION.SDK_INT>=33
                ?PackageManager.FEATURE_TELEPHONY_CALLING:PackageManager.FEATURE_TELEPHONY)) {
            toast(R.string.unavailable);return;
        }
        TelephonyManager radio=getSystemService(TelephonyManager.class);
        try {
            if (radio==null || !radio.isVoiceCapable() || radio.isEmergencyNumber(number.toString())) { system();return; }
        } catch (RuntimeException unsupported) {system();return;}
        if (!has(Manifest.permission.CALL_PHONE)) {
            requestPermissions(new String[]{Manifest.permission.CALL_PHONE},1);return;
        }
        final String chosen=number.toString();
        prompt=new AlertDialog.Builder(this).setMessage(getString(R.string.confirm_call,chosen))
                .setNegativeButton(R.string.cancel,null)
                .setPositiveButton(R.string.call,(dialog,w)->{
                    if (!live || !chosen.contentEquals(number) || !has(Manifest.permission.CALL_PHONE)) return;
                    try {
                        getSystemService(TelecomManager.class).placeCall(Uri.fromParts("tel",chosen,null),new Bundle());
                        number.setLength(0);
                        update();
                    } catch (RuntimeException denied) {toast(R.string.dial_error);}
                }).show();
        prompt.getButton(AlertDialog.BUTTON_POSITIVE).setId(R.id.confirm);
    }

    @Override public void onRequestPermissionsResult(int id,String[] keys,int[] grants) {
        super.onRequestPermissionsResult(id,keys,grants);
        // Permission is never consent to start a call. A fresh tap and
        // separate confirmation are required even after a successful grant.
        if (id==1 && !has(Manifest.permission.CALL_PHONE)) permissionNeeded(R.string.call_tip);
    }
    @Override protected void onPause() {
        if (prompt!=null) {prompt.dismiss();prompt=null;}
        super.onPause();
    }
}
