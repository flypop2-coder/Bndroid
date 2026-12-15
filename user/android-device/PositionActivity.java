package org.bndroid.device;

import android.Manifest;
import android.content.Intent;
import android.location.Location;
import android.location.LocationManager;
import android.location.LocationRequest;
import android.os.Bundle;
import android.os.CancellationSignal;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.provider.Settings;
import android.view.Gravity;
import android.view.View;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;
import java.util.ArrayList;
import java.util.Locale;

/** No background receiver, persistent coordinates, maps service, or network permission. */
public final class PositionActivity extends Page {
    private final Handler timer=new Handler(Looper.getMainLooper());
    private final ArrayList<CancellationSignal> active=new ArrayList<>();
    private final Runnable timeout=()->failed(R.string.no_fix);
    private TextView status,latitude,longitude,accuracy,action;
    private LinearLayout result;
    private LocationManager manager;
    private int generation;
    private boolean awaiting, settings;

    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        page(R.string.position,true);
        getWindow().addFlags(android.view.WindowManager.LayoutParams.FLAG_SECURE);
        manager=getSystemService(LocationManager.class);
        LinearLayout box=panel();
        box.setGravity(Gravity.CENTER_HORIZONTAL);
        space(box,35);
        ImageView icon=new ImageView(this);
        icon.setImageResource(R.drawable.position);
        box.addView(icon,dp(82),dp(82));
        space(box,18);
        status=label(s(R.string.position_sub),16,muted,500);
        status.setId(R.id.position_status);
        status.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        status.setGravity(Gravity.CENTER);
        status.setPadding(dp(16),0,dp(16),dp(24));
        box.addView(status,ROW,FIT);
        result=column();
        result.setId(R.id.position_result);
        latitude=line(R.string.latitude,R.id.position_lat);
        longitude=line(R.string.longitude,R.id.position_lon);
        accuracy=line(R.string.accuracy,R.id.position_accuracy);
        box.addView(result,ROW,FIT);
        result.setVisibility(View.GONE);
        body.addView(box,ROW,FIT);
        space(body,19);
        action=button(R.id.position_locate,R.string.locate,WHITE,BLUE,v->request());
        body.addView(action,ROW,FIT);
        body.addView(note(R.string.position_tip),ROW,FIT);
    }

    private TextView line(int id,int valueId) {
        divider(result,19);
        LinearLayout line=row();
        line.setPadding(dp(19),dp(16),dp(19),dp(16));
        line.addView(label(s(id),16,muted,400),new LinearLayout.LayoutParams(0,FIT,1));
        TextView value=label("",18,ink,600);
        value.setFontFeatureSettings("tnum");
        value.setId(valueId);
        line.addView(value,FIT,FIT);
        result.addView(line,ROW,FIT);
        return value;
    }

    private void request() {
        if (!live) return;
        if (!active.isEmpty()) { reset();return; }
        if (settings) {
            try {startActivity(new Intent(Settings.ACTION_LOCATION_SOURCE_SETTINGS));}
            catch (RuntimeException missing) {toast(R.string.unavailable);}
            return;
        }
        if (!has(Manifest.permission.ACCESS_COARSE_LOCATION)) {
            requestPermissions(new String[]{Manifest.permission.ACCESS_COARSE_LOCATION,
                    Manifest.permission.ACCESS_FINE_LOCATION},1);
        } else locate();
    }

    @Override public void onRequestPermissionsResult(int id,String[] keys,int[] grants) {
        super.onRequestPermissionsResult(id,keys,grants);
        if (id!=1) return;
        if (has(Manifest.permission.ACCESS_COARSE_LOCATION)) {
            if (live) locate(); else awaiting=true;
        } else permissionNeeded(R.string.position_tip);
    }
    @Override protected void onResume() {
        super.onResume();
        if (awaiting) {awaiting=false;locate();}
    }
    @Override protected void onPause() { reset();super.onPause(); }

    private void stop() {
        generation++;
        timer.removeCallbacks(timeout);
        for (CancellationSignal token:active) try {token.cancel();}
        catch (RuntimeException unavailable) { /* Provider has disconnected. */ }
        active.clear();
        action.setText(R.string.locate);
    }
    private void reset() {
        stop();
        settings=false;
        result.setVisibility(View.GONE);
        latitude.setText("");longitude.setText("");accuracy.setText("");
        status.setText(R.string.position_sub);
    }
    private void failed(int message) {
        stop();
        status.setText(message);
        settings=message==R.string.location_off;
        action.setText(settings?R.string.settings:R.string.retry);
    }

    private void locate() {
        reset();
        if (manager==null) {failed(R.string.unavailable);return;}
        try {
            if (!manager.isLocationEnabled()) {failed(R.string.location_off);return;}
        } catch (RuntimeException unavailable) {failed(R.string.unavailable);return;}
        status.setText(R.string.locating);action.setText(R.string.cancel);
        int token=generation;
        boolean precise=has(Manifest.permission.ACCESS_FINE_LOCATION);
        LocationRequest req=new LocationRequest.Builder(1000).setQuality(precise
                ? LocationRequest.QUALITY_HIGH_ACCURACY:LocationRequest.QUALITY_BALANCED_POWER_ACCURACY)
                .setDurationMillis(29_000).setMaxUpdates(1).build();
        for (String provider:new String[]{LocationManager.GPS_PROVIDER, LocationManager.FUSED_PROVIDER,
                LocationManager.NETWORK_PROVIDER}) {
            if (!precise && provider.equals(LocationManager.GPS_PROVIDER)) continue;
            CancellationSignal signal=new CancellationSignal();
            try {
                if (!manager.hasProvider(provider)|| !manager.isProviderEnabled(provider)) continue;
                active.add(signal);
                manager.getCurrentLocation(provider,req,signal,getMainExecutor(),loc->{
                    if (live && token==generation && active.remove(signal)) {
                        if (use(loc)) stop();
                        else if (active.isEmpty()) failed(R.string.no_fix);
                    }
                });
            } catch (RuntimeException denied) {active.remove(signal);signal.cancel();}
        }
        if (active.isEmpty()) failed(R.string.no_fix);
        else timer.postDelayed(timeout,30_000);
    }

    private boolean use(Location loc) {
        if (loc==null || !loc.hasAccuracy() || !has(Manifest.permission.ACCESS_COARSE_LOCATION)) return false;
        long age=(SystemClock.elapsedRealtimeNanos()-loc.getElapsedRealtimeNanos())/1_000_000L;
        if (!Hardware.fix(loc.getLatitude(),loc.getLongitude(),loc.getAccuracy(),age)) return false;
        boolean fine=has(Manifest.permission.ACCESS_FINE_LOCATION);
        String format=fine?"%.6f°":"%.2f°";
        latitude.setText(String.format(Locale.ROOT,format,loc.getLatitude()));
        longitude.setText(String.format(Locale.ROOT,format,loc.getLongitude()));
        accuracy.setText(String.format(Locale.ROOT,"± %.0f m",Math.ceil(loc.getAccuracy())));
        status.setText(fine?R.string.precise:R.string.approximate);
        result.setVisibility(View.VISIBLE);
        return true;
    }
}
