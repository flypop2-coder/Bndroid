package org.bndroid.preview;

import android.app.ActivityOptions;
import android.app.Notification;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.net.Uri;
import android.os.Bundle;
import android.service.notification.StatusBarNotification;
import android.view.View;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/** An ephemeral presentation model. The notebook reports version and
 * time directly. External apps require Android's optional listener grant. */
final class PhoneNotice {
    static final Uri STATUS=Uri.parse("content://org.bndroid.notes.status");
    final long when;
    final String key, title, body;
    final LaunchTarget app;
    final boolean clearable;
    final int version;

    private PhoneNotice(LaunchTarget app,String key,long when,String title,String body,boolean clearable,int version) {
        this.app=app;
        this.key=key;
        this.when=when;
        this.title=title;
        this.body=body;
        this.clearable=clearable;
        this.version=version;
    }

    static boolean allowed(Context owner) {
        try {
            return owner.getSystemService(NotificationManager.class)
                    .isNotificationListenerAccessGranted(NoticeListener.component(owner));
        } catch (RuntimeException ignored) { return false; }
    }

    static Bundle notebook(Context app,String dismiss) {
        try {
            return app.getContentResolver().call(STATUS,dismiss==null ? "latest" : "dismiss",dismiss,null);
        } catch (RuntimeException unavailable) { return null; }
    }

    private static String line(CharSequence text) {
        if (text==null) return "";
        String value=text.subSequence(0,Math.min(256,text.length())).toString();
        if (!value.isEmpty() && Character.isHighSurrogate(value.charAt(value.length()-1)))
            value=value.substring(0,value.length()-1);
        return value.replace('\n',' ').replace('\r',' ').trim();
    }

    static List<PhoneNotice> collect(HomeActivity home,Bundle note,boolean enabled) {
        List<PhoneNotice> list=new ArrayList<>();
        LaunchTarget notes=LaunchTarget.find(home.applications,LaunchTarget.NOTES);
        int version=note==null ? 0 : note.getInt("version");
        long time=note==null ? 0 : note.getLong("when");
        if (notes!=null && version>0 && time>0) {
            String body=String.format(home.language.locale,home.t("Version %d saved","第 %d 版已保存",
                    "バージョン %d を保存しました","버전 %d 저장됨"),version);
            list.add(new PhoneNotice(notes,time+"/"+version,time,notes.label,body,true,version));
        }
        if (enabled) for (StatusBarNotification item : NoticeListener.active()) {
            try {
                if (item==null || !android.os.Process.myUserHandle().equals(item.getUser())) continue;
                String owner=item.getPackageName();
                if (owner.equals(LaunchTarget.NOTES) || owner.equals(home.getPackageName())) continue;
                LaunchTarget app=LaunchTarget.find(home.applications,owner);
                Notification n=item.getNotification();
                if (app==null || n==null || n.visibility==Notification.VISIBILITY_SECRET ||
                        (n.flags&Notification.FLAG_GROUP_SUMMARY)!=0) continue;
                // Do not render private text, custom RemoteViews, intents
                // embedded in spans, or other users' alerts.
                String heading=app.label;
                String body=home.t("New notification","新通知","新着通知","새 알림");
                Notification visible=n.visibility==Notification.VISIBILITY_PUBLIC ? n : n.publicVersion;
                if (visible!=null && visible.visibility==Notification.VISIBILITY_PUBLIC && visible.extras!=null) {
                    String detail=line(visible.extras.getCharSequence(Notification.EXTRA_TITLE));
                    String summary=line(visible.extras.getCharSequence(Notification.EXTRA_TEXT));
                    if (!detail.isEmpty() && !detail.equals(heading)) heading+="  ·  "+detail;
                    if (!summary.isEmpty()) body=summary;
                }
                list.add(new PhoneNotice(app,item.getKey(),item.getPostTime(),heading,body,item.isClearable(),0));
            } catch (RuntimeException malformed) { /* skip an unsupported payload */ }
        }
        Collections.sort(list,(a,b)->Long.compare(b.when,a.when));
        return list.size()>24 ? new ArrayList<>(list.subList(0,24)) : list;
    }

    void open(HomeActivity home,View card) {
        if (version!=0) {
            dismiss(home);
            home.open(app,card);
            return;
        }
        if (!allowed(home)) return;
        StatusBarNotification current=NoticeListener.current(this);
        if (current==null) return;
        Notification notice=current.getNotification();
        PendingIntent intent=notice.contentIntent;
        if (intent==null || !intent.isActivity() || !current.getPackageName().equals(intent.getCreatorPackage())) {
            home.open(app,card);
            return;
        }
        try {
            ActivityOptions options=ActivityOptions.makeBasic();
            if (android.os.Build.VERSION.SDK_INT>=34) options.setPendingIntentBackgroundActivityStartMode(android.os.Build.VERSION.SDK_INT>=36
                    ? ActivityOptions.MODE_BACKGROUND_ACTIVITY_START_ALLOW_IF_VISIBLE
                    : ActivityOptions.MODE_BACKGROUND_ACTIVITY_START_ALLOWED);
            intent.send(home,0,null,null,null,null,options.toBundle());
            home.remember(app);
            if ((notice.flags&Notification.FLAG_AUTO_CANCEL)!=0) NoticeListener.dismiss(this);
            home.closeControls(false);
        } catch (PendingIntent.CanceledException | RuntimeException ignored) { home.open(app,card); }
    }

    void dismiss(HomeActivity home) {
        if (!clearable) return;
        if (version!=0) {
            Context context=home.getApplicationContext();
            String id=key;
            home.worker.execute(() -> notebook(context,id));
        } else if (allowed(home)) NoticeListener.dismiss(this);
    }
}
