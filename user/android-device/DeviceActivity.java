package org.bndroid.device;

import android.content.Intent;
import android.content.res.ColorStateList;
import android.graphics.drawable.RippleDrawable;
import android.os.Bundle;
import android.view.View;
import android.view.Gravity;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;

/** No implicit hardware access. Each tool has a separate foreground owner. */
public final class DeviceActivity extends Page {
    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        page(R.string.title,false);
        LinearLayout group=panel();
        item(group,R.id.camera,R.drawable.camera,R.string.camera,R.string.camera_sub,CameraActivity.class);
        item(group,R.id.phone,R.drawable.phone,R.string.phone,R.string.phone_sub,DialActivity.class);
        item(group,R.id.voice,R.drawable.voice,R.string.voice,R.string.voice_sub,VoiceActivity.class);
        item(group,R.id.position,R.drawable.position,R.string.position,R.string.position_sub,PositionActivity.class);
        body.addView(group,ROW,FIT);
        body.addView(note(R.string.notice),ROW,FIT);
        group.setAlpha(0);
        group.setTranslationY(dp(16));
        group.animate().alpha(1).translationY(0).setDuration(350).setInterpolator(Hardware::ease).start();
    }

    private void item(LinearLayout group,int id,int icon,int name,int detail,Class<?> activity) {
        if (group.getChildCount()>0) divider(group,80);
        LinearLayout line=row();
        line.setId(id);
        line.setPadding(dp(15),dp(17),dp(18),dp(17));
        ImageView badge=new ImageView(this);
        badge.setImageResource(icon);
        line.addView(badge,dp(50),dp(50));
        LinearLayout text=column();
        text.setPadding(dp(15),0,dp(6),0);
        text.addView(label(s(name),18,ink,600),ROW,FIT);
        space(text,3);
        text.addView(label(s(detail),14,muted,400),ROW,FIT);
        line.addView(text,new LinearLayout.LayoutParams(0,FIT,1));
        TextView arrow=label("›",26,dark?0xff77777e:0xffb0b1bb,500);
        arrow.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        arrow.setGravity(Gravity.CENTER);
        line.addView(arrow,dp(15),dp(26));
        line.setBackground(new RippleDrawable(ColorStateList.valueOf(0x260674ff),null,shape(WHITE,0)));
        line.setOnClickListener(v->startActivity(new Intent(this,activity)));
        group.addView(line,ROW,FIT);
    }
}
