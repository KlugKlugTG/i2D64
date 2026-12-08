package org.i2d64;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.view.Gravity;
import android.view.View;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

/**
 * Real-time ring-buffer log and HLE call trace viewer with filter pills,
 * Refresh, Copy, and Clear actions.
 */
public final class LogsScreen {
    private static String lastSessionLogs;

    static void setLastSessionLogs(String logs) {
        lastSessionLogs = logs;
    }

    private static int filterMode = 0; // 0 = All, 1 = Runtime Log, 2 = HLE Calls

    private LogsScreen() {}

    public static View create(final Activity a) {
        LinearLayout root = new LinearLayout(a);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(Ui.BG_PRIMARY);
        int pad = Ui.dp(a, 16);
        root.setPadding(pad, Ui.dp(a, 12), pad, Ui.dp(a, 20));

        // Top action buttons: Refresh, Copy, Clear
        LinearLayout actions = new LinearLayout(a);
        actions.setOrientation(LinearLayout.HORIZONTAL);
        actions.setGravity(Gravity.CENTER_VERTICAL);

        final TextView logView = Ui.mono(a, "");
        logView.setTextIsSelectable(true);

        final Runnable reload = new Runnable() {
            @Override
            public void run() {
                String full = lastSessionLogs == null ? NativeBridge.getLogs() : lastSessionLogs;
                if (full == null) full = "";
                if (filterMode == 1) {
                    int split = full.indexOf("\n== TRACED HLE CALLS ==");
                    logView.setText(split >= 0 ? full.substring(0, split).trim() : full);
                } else if (filterMode == 2) {
                    int split = full.indexOf("== TRACED HLE CALLS ==");
                    logView.setText(split >= 0 ? full.substring(split).trim() : full);
                } else {
                    logView.setText(full);
                }
            }
        };

        TextView refreshBtn = Ui.button(a, "Refresh", true, new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                reload.run();
            }
        });
        LinearLayout.LayoutParams lp1 = new LinearLayout.LayoutParams(
                0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f);
        lp1.rightMargin = Ui.dp(a, 8);
        actions.addView(refreshBtn, lp1);

        TextView copyBtn = Ui.button(a, "Copy", false, new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                ClipboardManager cm = (ClipboardManager) a.getSystemService(Context.CLIPBOARD_SERVICE);
                if (cm != null) {
                    cm.setPrimaryClip(ClipData.newPlainText("i2d64-logs", logView.getText()));
                    Toast.makeText(a, "Logs copied to clipboard", Toast.LENGTH_SHORT).show();
                }
            }
        });
        LinearLayout.LayoutParams lp2 = new LinearLayout.LayoutParams(
                0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f);
        lp2.rightMargin = Ui.dp(a, 8);
        actions.addView(copyBtn, lp2);

        TextView clearBtn = Ui.button(a, "Clear", false, new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                lastSessionLogs = null;
                NativeBridge.clearLogs();
                reload.run();
            }
        });
        LinearLayout.LayoutParams lp3 = new LinearLayout.LayoutParams(
                0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f);
        actions.addView(clearBtn, lp3);
        root.addView(actions);

        // Filter row: All / Runtime Log / Traced HLE Calls
        LinearLayout filterRow = new LinearLayout(a);
        filterRow.setOrientation(LinearLayout.HORIZONTAL);
        LinearLayout.LayoutParams frlp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT);
        frlp.topMargin = Ui.dp(a, 8);
        frlp.bottomMargin = Ui.dp(a, 10);

        final String[] filterNames = new String[]{"All", "Runtime Log", "HLE Calls"};
        final TextView[] filterBtns = new TextView[3];
        final Runnable updateFilterStyle = new Runnable() {
            @Override
            public void run() {
                for (int i = 0; i < filterBtns.length; i++) {
                    boolean active = (i == filterMode);
                    filterBtns[i].setBackground(Ui.roundRect(a,
                            active ? Ui.ACCENT : Ui.BG_ELEVATED,
                            active ? Ui.ACCENT : Ui.BORDER,
                            8, 1));
                    filterBtns[i].setTextColor(active ? 0xFFFFFFFF : Ui.TEXT_SECONDARY);
                }
            }
        };

        for (int i = 0; i < filterNames.length; i++) {
            final int idx = i;
            TextView b = Ui.button(a, filterNames[i], i == filterMode, new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    filterMode = idx;
                    updateFilterStyle.run();
                    reload.run();
                }
            });
            filterBtns[i] = b;
            LinearLayout.LayoutParams blp = new LinearLayout.LayoutParams(
                    0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f);
            if (i < filterNames.length - 1) blp.rightMargin = Ui.dp(a, 6);
            filterRow.addView(b, blp);
        }
        updateFilterStyle.run();
        root.addView(filterRow, frlp);

        ScrollView scroll = new ScrollView(a);
        scroll.setFillViewport(true);
        scroll.setBackground(Ui.roundRect(a, Ui.BG_SURFACE, Ui.BORDER, 12, 1));
        int sp = Ui.dp(a, 12);
        scroll.setPadding(sp, sp, sp, sp);
        scroll.addView(logView);

        LinearLayout.LayoutParams slp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f);
        root.addView(scroll, slp);

        reload.run();
        return root;
    }
}
