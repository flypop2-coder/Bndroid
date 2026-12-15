package org.bndroid.navigation;

import android.app.Activity;
import android.content.Intent;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Bundle;
import android.util.Log;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.TextView;

/** Three ordinary Activities. Only the existing instance knows its visit number. */
public class Library extends Activity {
    public static final class Album extends Library {}
    public static final class Photo extends Library {}

    private static final String RETURN = "org.bndroid.navigation.RETURN";
    private static final int RESET = Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TASK;
    private static int libraries, albums, photos;
    private int number;
    private LinearLayout column;
    private TextView status;

    private String title() {
        return getClass().getSimpleName() + " " + number;
    }

    private void action(int id, String title, Class<?> target, int flags) {
        Button button = new Button(this);
        button.setId(id);
        button.setAllCaps(false);
        button.setText(title);
        button.setTextColor(0xffffffff);
        button.setTextSize(17);
        GradientDrawable background = new GradientDrawable();
        background.setColor(0xff086bea);
        background.setCornerRadius(58);
        button.setBackground(background);
        button.setOnClickListener(v -> {
            if (target == null) { finish(); return; }
            boolean directed = id == R.id.action_library;
            Intent intent = directed ? new Intent(RETURN).setPackage(getPackageName()) : new Intent(this, target);
            String page = (flags & RESET) == RESET ? "Start" : id == R.id.repeat_album ? "West" : directed ? "East" :
                    id == R.id.open_library ? "South" : id == R.id.task_library ? "Home" : "North";
            startActivity(intent.addFlags(flags).putExtra("page",page));
        });
        LinearLayout.LayoutParams size = new LinearLayout.LayoutParams(-1, 105);
        size.topMargin = 18;
        column.addView(button, size);
    }

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        number = this instanceof Album ? ++albums : this instanceof Photo ? ++photos : ++libraries;
        column = new LinearLayout(this);
        column.setOrientation(LinearLayout.VERTICAL);
        column.setPadding(55, 126, 55, 52);
        column.setBackgroundColor(0xfff3f5fc);
        status = new TextView(this);
        status.setId(R.id.status);
        status.setTextSize(25);
        status.setTypeface(Typeface.DEFAULT_BOLD);
        status.setTextColor(0xff101622);
        String label = title();
        if ("Start".equals(getIntent().getStringExtra("page"))) {
            label += (getIntent().getFlags() & RESET) == RESET && isTaskRoot()
                    && getClass().getName().equals(getIntent().getComponent().getClassName())
                    ? " / new root" : " / invalid reset";
        }
        status.setText(label);
        status.setPadding(0, 0, 0, 56);
        column.addView(status);
        int clear = Intent.FLAG_ACTIVITY_CLEAR_TOP;
        int move = Intent.FLAG_ACTIVITY_REORDER_TO_FRONT;
        int single = Intent.FLAG_ACTIVITY_SINGLE_TOP;
        if (this instanceof Photo) {
            action(R.id.restore_library, "Return to library", Library.class, clear | single);
            action(R.id.bring_album, "Bring album forward", Album.class, move);
            action(R.id.return_album, "Return to album", Album.class, clear | single | move);
            action(R.id.close_photo, "Close photo", null, 0);
            action(R.id.refresh_album, "Refresh album", Album.class, clear);
        } else if (this instanceof Album) {
            action(R.id.open_photo, "Open photo", Photo.class, 0);
            action(R.id.bring_library, "Bring library forward", Library.class, move | Intent.FLAG_ACTIVITY_NO_ANIMATION);
            action(R.id.repeat_album, "Update album", Album.class, move | single);
            action(R.id.close_album, "Close album", null, 0);
        } else {
            action(R.id.open_album, "Open album", Album.class, 0);
            action(R.id.close_library, "Close library", null, 0);
        }
        action(R.id.refresh_library, "Refresh library", Library.class, clear);
        action(R.id.open_library, "Open library", Library.class, 0);
        if (this instanceof Photo) {
            action(R.id.task_library, "Find existing library", Library.class, Intent.FLAG_ACTIVITY_NEW_TASK);
        } else {
            action(R.id.action_library, "Library by action", Library.class, 0);
        }
        if (this instanceof Photo) {
            action(R.id.reset_album, "Start from album", Album.class, RESET);
        } else {
            action(R.id.reset_library, "Start from library", Library.class, RESET | single | clear);
            action(R.id.reset_photo, "Start from photo", Photo.class, RESET | Intent.FLAG_ACTIVITY_NO_ANIMATION);
        }
        setContentView(column);
        Log.i("bndroid-navigation", "CREATE " + label);
    }

    @Override protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        String page = intent.getStringExtra("page");
        String text = title() + " / " + page;
        // Check what reached the Activity. The SDK reference and the
        // guest must agree about the effective flags and resolved action.
        if ("Home".equals(page) || "South".equals(page) || "East".equals(page)) {
            if (!Library.class.getName().equals(intent.getComponent().getClassName())
                    || "East".equals(page) != RETURN.equals(intent.getAction())) text += " wrong destination";
            text += (intent.getFlags() & Intent.FLAG_ACTIVITY_NEW_TASK) != 0 ? " task" : " local";
        }
        status.setText(text);
        Log.i("bndroid-navigation", "REUSE " + text);
    }

    @Override protected void onDestroy() {
        super.onDestroy();
        Log.i("bndroid-navigation", "DESTROY " + title());
    }
}
