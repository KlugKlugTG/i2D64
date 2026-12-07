package org.i2d64;

import android.content.Context;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.TextView;

/**
 * Shared theme helpers for the i2D64 shell UI: dark surface,
 * Rust-orange accent, rounded cards. Everything is built
 * programmatically so the shell stays dependency-free (framework
 * widgets only, no AndroidX).
 */
final class Ui {

    static final int BG = 0xFF121212;
    static final int CARD = 0xFF1E1E1E;
    static final int CARD_STROKE = 0xFF2E2E2E;
    static final int ACCENT = 0xFFF74C00;
    static final int TEXT = 0xFFFFFFFF;
    static final int TEXT_DIM = 0xFFB0B0B0;
    static final int TEXT_FAINT = 0xFF808080;
    static final int OK = 0xFF57C785;
    static final int WARN = 0xFFFFC24B;
    static final int FAIL = 0xFFFF6B6B;

    private Ui() {
    }

    static int dp(Context ctx, float value) {
        return (int) TypedValue.applyDimension(
                TypedValue.COMPLEX_UNIT_DIP, value,
                ctx.getResources().getDisplayMetrics());
    }

    static GradientDrawable rounded(Context ctx, int fill, int stroke, float radiusDp) {
        GradientDrawable d = new GradientDrawable();
        d.setShape(GradientDrawable.RECTANGLE);
        d.setColor(fill);
        d.setCornerRadius(dp(ctx, radiusDp));
        if (stroke != 0) {
            d.setStroke(dp(ctx, 1), stroke);
        }
        return d;
    }

    /** Vertical card container with padding and card background. */
    static LinearLayout card(Context ctx) {
        LinearLayout layout = new LinearLayout(ctx);
        layout.setOrientation(LinearLayout.VERTICAL);
        layout.setBackground(roundCard(ctx));
        int p = dp(ctx, 14);
        layout.setPadding(p, p, p, p);
        return layout;
    }

    static GradientDrawable roundCard(Context ctx) {
        return rounded(ctx, CARD, CARD_STROKE, 14);
    }

    static TextView text(Context ctx, String value, float sp, int color) {
        TextView t = new TextView(ctx);
        t.setText(value);
        t.setTextSize(sp);
        t.setTextColor(color);
        return t;
    }

    static TextView title(Context ctx, String value) {
        TextView t = text(ctx, value, 20, TEXT);
        t.setTypeface(Typeface.DEFAULT_BOLD);
        return t;
    }

    static TextView sectionTitle(Context ctx, String value) {
        TextView t = text(ctx, value, 13, ACCENT);
        t.setTypeface(Typeface.DEFAULT_BOLD);
        t.setLetterSpacing(0.08f);
        return t;
    }

    static TextView mono(Context ctx, String value, float sp) {
        TextView t = text(ctx, value, sp, TEXT);
        t.setTypeface(Typeface.MONOSPACE);
        t.setTextIsSelectable(true);
        return t;
    }

    /** Orange filled action button. */
    static Button primaryButton(Context ctx, String label) {
        Button b = new Button(ctx);
        b.setText(label);
        b.setTextSize(15);
        b.setTypeface(Typeface.DEFAULT_BOLD);
        b.setTextColor(0xFFFFFFFF);
        b.setAllCaps(false);
        b.setBackground(rounded(ctx, ACCENT, 0, 10));
        return b;
    }

    /** Outlined ghost button (dark fill, orange text). */
    static Button ghostButton(Context ctx, String label) {
        Button b = new Button(ctx);
        b.setText(label);
        b.setTextSize(14);
        b.setTextColor(ACCENT);
        b.setAllCaps(false);
        b.setBackground(rounded(ctx, 0x00000000, ACCENT, 10));
        return b;
    }

    /** Small pill chip used for arch badges etc. */
    static TextView chip(Context ctx, String label, int fg, int stroke) {
        TextView t = text(ctx, label, 11, fg);
        t.setTypeface(Typeface.DEFAULT_BOLD);
        t.setPadding(dp(ctx, 8), dp(ctx, 3), dp(ctx, 8), dp(ctx, 4));
        t.setBackground(rounded(ctx, 0x00000000, stroke, 999));
        return t;
    }

    static LinearLayout.LayoutParams matchWidth(Context ctx) {
        return new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT);
    }

    static LinearLayout.LayoutParams withTopMargin(Context ctx, float dpValue) {
        LinearLayout.LayoutParams lp = matchWidth(ctx);
        lp.topMargin = dp(ctx, dpValue);
        return lp;
    }

    static LinearLayout.LayoutParams withMargins(Context ctx, float l, float t, float r, float b) {
        LinearLayout.LayoutParams lp = matchWidth(ctx);
        lp.setMargins(dp(ctx, l), dp(ctx, t), dp(ctx, r), dp(ctx, b));
        return lp;
    }

    static View spacer(Context ctx, float heightDp) {
        View v = new View(ctx);
        v.setLayoutParams(new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, dp(ctx, heightDp)));
        return v;
    }

    /** Label/value row used in details and about cards. */
    static LinearLayout keyValueRow(Context ctx, String key, String value) {
        LinearLayout row = new LinearLayout(ctx);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.TOP);

        TextView k = text(ctx, key, 13, TEXT_FAINT);
        k.setTypeface(Typeface.DEFAULT_BOLD);
        LinearLayout.LayoutParams kp = new LinearLayout.LayoutParams(
                dp(ctx, 118), LinearLayout.LayoutParams.WRAP_CONTENT);
        row.addView(k, kp);

        TextView v = text(ctx, value, 13, TEXT);
        v.setLayoutParams(new LinearLayout.LayoutParams(
                0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f));
        row.addView(v);
        return row;
    }
}
