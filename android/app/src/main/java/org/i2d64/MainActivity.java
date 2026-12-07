package org.i2d64;

import android.app.Activity;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Typeface;
import android.os.Bundle;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;

/**
 * Primary frontend shell for i2D64.
 */
public final class MainActivity extends Activity {

    private static final int TAB_LIBRARY = 0;
    private static final int TAB_SETTINGS = 1;
    private static final int TAB_LOGS = 2;
    private static final int TAB_SYSTEM = 3;

    private FrameLayout contentArea;
    private LibraryScreen libraryScreen;
    private SettingsScreen settingsScreen;
    private LogsScreen logsScreen;
    private AboutScreen aboutScreen;
    private View detailsView;

    private final TextView[] tabLabels = new TextView[4];
    private final View[] tabIndicators = new View[4];
    private int currentTab = TAB_LIBRARY;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        try {
            SettingsScreen.applyFromPrefs(this);

            LinearLayout root = new LinearLayout(this);
            root.setOrientation(LinearLayout.VERTICAL);
            root.setBackgroundColor(Ui.BG);

            root.addView(buildHeader(), new LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.MATCH_PARENT,
                    LinearLayout.LayoutParams.WRAP_CONTENT));

            View topSep = new View(this);
            topSep.setBackgroundColor(Ui.BORDER);
            root.addView(topSep, new LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.MATCH_PARENT, Math.max(1, Ui.dp(this, 1))));

            contentArea = new FrameLayout(this);
            root.addView(contentArea, new LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f));

            View botSep = new View(this);
            botSep.setBackgroundColor(Ui.BORDER);
            root.addView(botSep, new LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.MATCH_PARENT, Math.max(1, Ui.dp(this, 1))));

            root.addView(buildBottomNav(), new LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.MATCH_PARENT,
                    LinearLayout.LayoutParams.WRAP_CONTENT));

            libraryScreen = new LibraryScreen(this, this::showAppDetails);
            settingsScreen = new SettingsScreen(this);
            logsScreen = new LogsScreen(this);
            aboutScreen = new AboutScreen(this);

            setContentView(root);
            switchTab(TAB_LIBRARY);
            libraryScreen.scan();
        } catch (Throwable t) {
            TextView fallback = new TextView(this);
            fallback.setBackgroundColor(0xFF0A0D12);
            fallback.setTextColor(0xFFEF4444);
            fallback.setPadding(40, 80, 40, 40);
            java.io.StringWriter sw = new java.io.StringWriter();
            t.printStackTrace(new java.io.PrintWriter(sw));
            fallback.setText("Startup error:\n" + sw);
            setContentView(fallback);
        }
    }

    private View buildHeader() {
        LinearLayout header = new LinearLayout(this);
        header.setOrientation(LinearLayout.HORIZONTAL);
        header.setGravity(Gravity.CENTER_VERTICAL);
        header.setBackgroundColor(Ui.SURFACE);
        int hPad = Ui.dp(this, 14);
        int vPad = Ui.dp(this, 11);
        header.setPadding(hPad, vPad, hPad, vPad);

        ImageView logo = new ImageView(this);
        logo.setImageResource(R.mipmap.ic_launcher);
        int sz = Ui.dp(this, 32);
        LinearLayout.LayoutParams llp = new LinearLayout.LayoutParams(sz, sz);
        llp.rightMargin = Ui.dp(this, 10);
        header.addView(logo, llp);

        LinearLayout titles = new LinearLayout(this);
        titles.setOrientation(LinearLayout.VERTICAL);
        titles.setLayoutParams(new LinearLayout.LayoutParams(
                0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f));

        TextView name = Ui.title(this, "i2D64", 17);
        titles.addView(name);

        TextView sub = Ui.mono(this, "64-BIT IOS EMULATOR", 10);
        sub.setTextColor(Ui.TEXT_SUB);
        titles.addView(sub);
        header.addView(titles);

        TextView badge = Ui.chip(this, "METAL -> VULKAN", Ui.ACCENT);
        header.addView(badge);

        return header;
    }

    private View buildBottomNav() {
        LinearLayout bar = new LinearLayout(this);
        bar.setOrientation(LinearLayout.HORIZONTAL);
        bar.setBackgroundColor(Ui.SURFACE);

        String[] names = {"LIBRARY", "SETTINGS", "LOGS", "SYSTEM"};
        for (int i = 0; i < names.length; i++) {
            final int idx = i;
            LinearLayout tab = new LinearLayout(this);
            tab.setOrientation(LinearLayout.VERTICAL);
            tab.setGravity(Gravity.CENTER);
            tab.setPadding(0, Ui.dp(this, 10), 0, Ui.dp(this, 10));

            View indicator = new View(this);
            LinearLayout.LayoutParams ilp = new LinearLayout.LayoutParams(
                    Ui.dp(this, 28), Ui.dp(this, 3));
            ilp.bottomMargin = Ui.dp(this, 5);
            indicator.setLayoutParams(ilp);
            tab.addView(indicator);
            tabIndicators[i] = indicator;

            TextView label = new TextView(this);
            label.setText(names[i]);
            label.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11);
            label.setTypeface(Typeface.DEFAULT_BOLD);
            label.setLetterSpacing(0.06f);
            tab.addView(label);
            tabLabels[i] = label;

            tab.setOnClickListener(v -> switchTab(idx));
            bar.addView(tab, new LinearLayout.LayoutParams(
                    0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f));
        }
        return bar;
    }

    private void switchTab(int tab) {
        currentTab = tab;
        detailsView = null;
        contentArea.removeAllViews();

        for (int i = 0; i < 4; i++) {
            boolean active = (i == tab);
            tabLabels[i].setTextColor(active ? Ui.TEXT : Ui.TEXT_DIM);
            tabIndicators[i].setBackground(Ui.roundedBox(
                    this, active ? Ui.ACCENT : 0x00000000, 0, 2));
        }

        switch (tab) {
            case TAB_LIBRARY:
                contentArea.addView(libraryScreen);
                break;
            case TAB_SETTINGS:
                contentArea.addView(settingsScreen);
                break;
            case TAB_LOGS:
                logsScreen.refresh();
                contentArea.addView(logsScreen);
                break;
            case TAB_SYSTEM:
                aboutScreen.refresh();
                contentArea.addView(aboutScreen);
                break;
        }
    }

    void showAppDetails(AppEntry app, Bitmap preloadedIcon) {
        detailsView = new AppDetailsScreen(this, this, app, preloadedIcon);
        contentArea.removeAllViews();
        contentArea.addView(detailsView);
    }

    void showLibrary() {
        switchTab(TAB_LIBRARY);
    }

    @Override
    public void onBackPressed() {
        if (detailsView != null) {
            showLibrary();
            return;
        }
        if (currentTab != TAB_LIBRARY) {
            switchTab(TAB_LIBRARY);
            return;
        }
        super.onBackPressed();
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (libraryScreen != null) {
            libraryScreen.onPickerResult(requestCode, resultCode, data);
        }
    }
}
