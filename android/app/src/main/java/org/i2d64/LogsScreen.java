package org.i2d64;

import android.app.Activity;
import android.os.Handler;
import android.os.Looper;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

/**
 * Logs tab: the native core's buffered log lines plus the traced
 * guest→host calls, fetched live from {@code i2d64-log} through
 * {@code NativeBridge.nativeGetLogs}.
 */
final class LogsScreen extends LinearLayout {

    private final Activity activity;
    private final Handler main = new Handler(Looper.getMainLooper());

    private TextView logText;
    private ScrollView scrollView;

    LogsScreen(Activity activity) {
        super(activity);
        this.activity = activity;
        setOrientation(VERTICAL);
        setBackgroundColor(Ui.BG);
        int pad = Ui.dp(activity, 16);
        setPadding(pad, pad, pad, pad);

        LinearLayout header = new LinearLayout(activity);
        header.setOrientation(HORIZONTAL);
        header.addView(Ui.title(activity, "Logs"),
                new LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f));

        Button refresh = Ui.ghostButton(activity, "Refresh");
        refresh.setOnClickListener(v -> refresh());
        header.addView(refresh);

        Button clear = Ui.ghostButton(activity, "Clear");
        LayoutParams clearLp = new LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT);
        clearLp.leftMargin = Ui.dp(activity, 8);
        clear.setLayoutParams(clearLp);
        clear.setOnClickListener(v -> {
            new Thread(() -> {
                try {
                    NativeBridge.nativeClearLogs();
                } catch (Throwable ignored) {
                }
                main.post(this::refresh);
            }).start();
        });
        header.addView(clear);
        addView(header, Ui.matchWidth(activity));

        scrollView = new ScrollView(activity);
        scrollView.setBackground(Ui.roundCard(activity));
        logText = Ui.mono(activity, "Loading…", 11);
        logText.setLineSpacing(Ui.dp(activity, 2), 1f);
        int innerPad = Ui.dp(activity, 12);
        logText.setPadding(innerPad, innerPad, innerPad, innerPad);
        scrollView.addView(logText, new LayoutParams(
                LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT));
        LayoutParams scrollLp = new LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f);
        scrollLp.topMargin = Ui.dp(activity, 12);
        addView(scrollView, scrollLp);
    }

    /** Called by the host every time this tab becomes visible. */
    void onShow() {
        refresh();
    }

    void refresh() {
        new Thread(() -> {
            String text;
            try {
                text = NativeBridge.nativeGetLogs();
            } catch (Throwable t) {
                text = null;
            }
            String result = text == null ? "(native core unavailable)" : text;
            main.post(() -> {
                logText.setText(result);
                scrollView.post(() -> scrollView.fullScroll(ScrollView.FOCUS_DOWN));
            });
        }).start();
    }
}
