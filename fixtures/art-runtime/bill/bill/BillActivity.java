package org.bndroid.bill;

import android.app.Activity;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.StateListDrawable;
import android.os.Bundle;
import android.util.Log;
import android.view.Gravity;
import android.view.View;
import android.widget.LinearLayout;
import android.widget.TextView;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;

import static android.view.ViewGroup.LayoutParams.MATCH_PARENT;

/** All amounts are integer cents. No accounts, network or persistent data. */
public final class BillActivity extends Activity {
    private static final int INK = 0xff143d35;
    private static final int TEAL = 0xff10624e;
    private static final int MINT = 0xffccf38d;
    private static final int WHITE = 0xffffffff;
    private static final int MUTED = 0xff58736b;
    private static final int[] DIGITS = {R.id.digit0, R.id.digit1, R.id.digit2, R.id.digit3,
            R.id.digit4, R.id.digit5, R.id.digit6, R.id.digit7, R.id.digit8, R.id.digit9};
    private final Amount model = new Amount();
    private TextView amount, result, shares, heading, count, less, more;

    private int dp(float value) {
        return Math.round(value * getResources().getDisplayMetrics().density);
    }

    private GradientDrawable box(int color, int radius) {
        GradientDrawable drawable = new GradientDrawable();
        drawable.setColor(color);
        drawable.setCornerRadius(dp(radius));
        return drawable;
    }

    private LinearLayout line(LinearLayout parent, int height, boolean vertical) {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(vertical ? LinearLayout.VERTICAL : LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);
        parent.addView(row, new LinearLayout.LayoutParams(MATCH_PARENT, dp(height), height == 0 ? 1 : 0));
        return row;
    }

    private TextView text(LinearLayout row, String label, int size, int color, int width, int height) {
        TextView t = new TextView(this);
        t.setText(label);
        t.setTextColor(color);
        t.setTextSize(size);
        t.setSingleLine();
        t.setIncludeFontPadding(false);
        t.setGravity(Gravity.CENTER_VERTICAL | Gravity.START);
        row.addView(t, new LinearLayout.LayoutParams(width == MATCH_PARENT ? width : dp(width),
                dp(height), width == 0 ? 1 : 0));
        return t;
    }

    private TextView key(LinearLayout row, int id, String title, int size, int width, Runnable action) {
        boolean digit = width == 0;
        boolean tint = id == R.id.more || id == R.id.delete;
        TextView button = text(row, title, size, tint ? WHITE : INK, width, digit ? 62 : 44);
        button.setId(id);
        button.setGravity(Gravity.CENTER);
        button.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        int bg = tint ? TEAL : digit ? WHITE : 0xffe0ece5;
        StateListDrawable states = new StateListDrawable();
        states.addState(new int[]{android.R.attr.state_pressed}, box(tint ? INK : 0xffc7e4d9, 18));
        states.addState(new int[0], box(bg, 18));
        button.setBackground(states);
        button.setOnClickListener(view -> {
            action.run();
            render();
        });
        return button;
    }

    private void gap(LinearLayout row, int width) {
        row.addView(new View(this), new LinearLayout.LayoutParams(dp(width), 1));
    }

    private void render() {
        amount.setText("¥" + model.input());
        amount.setTextSize(model.input().length() > 7 ? 27 : 34);
        count.setText(model.people() + " 人");
        less.setEnabled(model.people() > 2);
        more.setEnabled(model.people() < 99);
        less.setAlpha(less.isEnabled() ? 1 : 0.42f);
        more.setAlpha(more.isEnabled() ? 1 : 0.42f);
        heading.setText(model.even() ? "每人应付" : "每人至少付");
        result.setText(model.share());
        result.setTextSize(model.share().length() > 8 ? 38 : 46);
        shares.setText(model.breakdown());
        shares.setTextSize(model.breakdown().length() > 24 ? 12 : 14);
    }

    private String title() throws IOException {
        try (BufferedReader lines = new BufferedReader(new InputStreamReader(
                getAssets().open("bill-title.txt"), StandardCharsets.UTF_8))) {
            return lines.readLine();
        }
    }

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        String title;
        try {
            title = title();
        } catch (IOException e) {
            throw new IllegalStateException("Missing feature configuration", e);
        }
        ClassLoader base = BillApplication.class.getClassLoader();
        ClassLoader calculation = Amount.class.getClassLoader();
        ClassLoader screen = getClass().getClassLoader();
        if (!"一起算".equals(title) || screen != getClassLoader()
                || screen.getParent() != calculation || calculation.getParent() != base)
            throw new IllegalStateException("Unexpected feature class loader or asset");
        Log.i("bndroid-bill", "BILL_MODULES_OK loaders=3 isolated=1 asset=1");

        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(0xfff1f5ef);
        root.setPadding(dp(22), dp(14), dp(22), dp(20));

        LinearLayout top = line(root, 66, false);
        View mark = new View(this) {
            final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
            @Override protected void onDraw(Canvas canvas) {
                paint.setColor(TEAL);
                canvas.drawCircle(dp(16), dp(16), dp(16), paint);
                paint.setColor(MINT);
                canvas.drawCircle(dp(12), dp(10), dp(2.2f), paint);
                canvas.drawCircle(dp(20), dp(22), dp(2.2f), paint);
                paint.setStrokeWidth(dp(2));
                paint.setStrokeCap(Paint.Cap.ROUND);
                canvas.drawLine(dp(9), dp(21), dp(23), dp(11), paint);
            }
        };
        top.addView(mark, dp(32), dp(32));
        gap(top, 10);
        text(top, title, 22, INK, 0, 44).setTypeface(Typeface.DEFAULT_BOLD);
        key(top, R.id.clear, "清空", 15, 64, model::clear).setContentDescription("清空金额");

        LinearLayout card = line(root, 168, true);
        card.setBackground(box(INK, 26));
        card.setPadding(dp(20), dp(15), dp(20), dp(15));
        heading = text(card, "", 15, 0xffc1ded1, MATCH_PARENT, 26);
        result = text(card, "", 46, MINT, MATCH_PARENT, 76);
        result.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        result.setId(R.id.result);
        shares = text(card, "", 14, WHITE, MATCH_PARENT, 34);
        shares.setId(R.id.shares);

        LinearLayout total = line(root, 78, false);
        text(total, "总金额", 16, MUTED, 68, 48);
        amount = text(total, "", 34, INK, 0, 52);
        amount.setId(R.id.amount);
        amount.setGravity(Gravity.CENTER_VERTICAL | Gravity.END);
        View divider = new View(this);
        divider.setBackgroundColor(0xffcfdfd6);
        root.addView(divider, MATCH_PARENT, dp(1));
        LinearLayout people = line(root, 78, false);
        text(people, "分账人数", 16, MUTED, 0, 44);
        less = key(people, R.id.less, "−", 24, 48, () -> model.change(-1));
        less.setContentDescription("减少一人");
        count = text(people, "", 19, INK, 74, 44);
        count.setId(R.id.count);
        count.setGravity(Gravity.CENTER);
        more = key(people, R.id.more, "+", 24, 48, () -> model.change(1));
        more.setContentDescription("增加一人");

        LinearLayout pad = line(root, 0, true);
        for (int r = 0; r < 4; r++) {
            LinearLayout row = line(pad, 0, false);
            for (int c = 0; c < 3; c++) {
                if (c != 0) gap(row, 10);
                if (r == 3 && c == 0) {
                    key(row, R.id.dot, ".", 30, 0, () -> model.append('.')).setContentDescription("小数点");
                } else if (r == 3 && c == 2) {
                    key(row, R.id.delete, "退格", 17, 0, model::erase);
                } else {
                    int d = r == 3 ? 0 : r * 3 + c + 1;
                    key(row, DIGITS[d], Integer.toString(d), 26, 0, () -> model.append((char) ('0' + d)));
                }
            }
        }
        render();
        setContentView(root);
    }
}
