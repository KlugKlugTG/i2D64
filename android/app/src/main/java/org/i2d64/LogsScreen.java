package org.i2d64;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

/**
 * Live runtime log and traced HLE call ring buffer viewer.
 */
final class LogsScreen extends LinearLayout {

    private final Activity activity;
    private final TextView logText;

    LogsScreen(Activity activity) {
        super(activity);
        this.activity = activity;
        setOrientation(VERTICAL);
        setBackgroundColor(Ui.BG);
        int pad = Ui.dp(activity, 14);
        setPadding(pad, Ui.dp(activity, 10), pad, pad);

        LinearLayout toolbar = new LinearLayout(activity);
        toolbar.setOrientation(HORIZONTAL);
        LayoutParams tbLp = new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT);
        tbLp.bottomMargin = Ui.dp(activity, 10);
        toolbar.setLayoutParams(tbLp);

        TextView refreshBtn = Ui.primaryButton(activity, "REFRESH");
        refreshBtn.setOnClickListener(v -> refresh());
        LayoutParams b1 = new LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f);
        b1.rightMargin = Ui.dp(activity, 6);
        toolbar.addView(refreshBtn, b1);

        TextView copyBtn = Ui.secondaryButton(activity, "COPY");
        copyBtn.setOnClickListener(v -> copyToClipboard());
        LayoutParams b2 = new LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f);
        b2.rightMargin = Ui.dp(activity, 6);
        toolbar.addView(copyBtn, b2);

        TextView clearBtn = Ui.secondaryButton(activity, "CLEAR");
        clearBtn.setOnClickListener(v -> {
            if (NativeBridge.isLoaded()) NativeBridge.nativeClearLogs();
            refresh();
        });
        LayoutParams b3 = new LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f);
        toolbar.addView(clearBtn, b3);
        addView(toolbar);

        ScrollView scroll = new ScrollView(activity);
        scroll.setFillViewport(true);
        LinearLayout card = Ui.card(activity);
        logText = Ui.mono(activity, "", 11);
        card.addView(logText);
        scroll.addView(card, new LayoutParams(
                LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT));
        addView(scroll, new LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f));
    }

    void refresh() {
        String raw = NativeBridge.isLoaded() ? NativeBridge.nativeGetLogs() : ("Native library error: " + NativeBridge.getLoadError());
        logText.setText(raw != null ? raw : "");
    }

    private void copyToClipboard() {
        ClipboardManager cm = (ClipboardManager) activity.getSystemService(Context.CLIPBOARD_SERVICE);
        if (cm != null) {
            cm.setPrimaryClip(ClipData.newPlainText("i2D64 Logs", logText.getText()));
            Toast.makeText(activity, "Logs copied to clipboard", Toast.LENGTH_SHORT).show();
        }
    }
}
