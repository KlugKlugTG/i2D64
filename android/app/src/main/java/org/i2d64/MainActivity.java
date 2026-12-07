package org.i2d64;

import android.app.Activity;
import android.content.Intent;
import android.graphics.Typeface;
import android.graphics.drawable.ColorDrawable;
import android.os.Bundle;
import android.view.Gravity;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;

/**
 * i2D64 shell activity: header, tab content area and bottom
 * navigation (Library / Settings / Logs / About). The real work
 * lives in the Rust core behind {@link NativeBridge}; this class
 * only owns the window chrome and screen switching.
 */
public class MainActivity extends Activity {

    private static final int TAB_LIBRARY = 0;
    private static final int TAB_SETTINGS = 1;
    private static final int TAB_LOGS = 2;
    private static final int TAB_ABOUT = 3;

    private FrameLayout content;
    private final TextView[] navButtons = new TextView[4];

    private LibraryScreen libraryScreen;
    private SettingsScreen settingsScreen;
    private LogsScreen logsScreen;
    private AboutScreen aboutScreen;
    private View detailsScreen;
    private int currentTab = TAB_LIBRARY;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        getWindow().setBackgroundDrawable(new ColorDrawable(Ui.BG));

        // Push persisted settings into the native core first, so
        // every screen (and the first native call) sees them.
        SettingsScreen.applyFromPrefs(this);

        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(Ui.BG);
        setContentView(root);

        root.addView(buildHeader(), Ui.matchWidth(this));

        content = new FrameLayout(this);
        root.addView(content, new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f));

        root.addView(buildBottomNav(), Ui.matchWidth(this));

        libraryScreen = new LibraryScreen(this, this);
        settingsScreen = new SettingsScreen(this);
        logsScreen = new LogsScreen(this);
        aboutScreen = new AboutScreen(this);

        showTab(TAB_LIBRARY);
        // First run: populate the library so the tab is alive
        // immediately instead of showing an empty list.
        libraryScreen.scan();
    }

    private View buildHeader() {
        LinearLayout header = new LinearLayout(this);
        header.setOrientation(LinearLayout.HORIZONTAL);
        header.setGravity(Gravity.CENTER_VERTICAL);
        int padH = Ui.dp(this, 16);
        header.setPadding(padH, Ui.dp(this, 12), padH, Ui.dp(this, 12));
        header.setBackgroundColor(0xFF1A1A1A);

        ImageView logo = new ImageView(this);
        logo.setImageResource(R.mipmap.ic_launcher);
        int logoSize = Ui.dp(this, 36);
        header.addView(logo, new LinearLayout.LayoutParams(logoSize, logoSize));

        LinearLayout texts = new LinearLayout(this);
        texts.setOrientation(LinearLayout.VERTICAL);
        LinearLayout.LayoutParams textLp = new LinearLayout.LayoutParams(
                0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f);
        textLp.leftMargin = Ui.dp(this, 10);
        texts.setLayoutParams(textLp);

        TextView title = Ui.text(this, "i2D64", 20, Ui.TEXT);
        title.setTypeface(Typeface.DEFAULT_BOLD);
        texts.addView(title);

        TextView subtitle = Ui.text(this, "iOS apps on Android", 12, Ui.TEXT_DIM);
        texts.addView(subtitle);
        header.addView(texts);
        return header;
    }

    private View buildBottomNav() {
        LinearLayout nav = new LinearLayout(this);
        nav.setOrientation(LinearLayout.HORIZONTAL);
        nav.setBackgroundColor(0xFF1A1A1A);
        int pad = Ui.dp(this, 8);
        nav.setPadding(pad, pad, pad, pad);

        String[] labels = {"Library", "Settings", "Logs", "About"};
        for (int i = 0; i < labels.length; i++) {
            TextView tab = Ui.text(this, labels[i], 14, Ui.TEXT_DIM);
            tab.setGravity(Gravity.CENTER);
            tab.setTypeface(Typeface.DEFAULT_BOLD);
            tab.setPadding(0, Ui.dp(this, 10), 0, Ui.dp(this, 10));
            final int index = i;
            tab.setOnClickListener(v -> showTab(index));
            LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                    0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f);
            if (i > 0) {
                lp.leftMargin = Ui.dp(this, 6);
            }
            nav.addView(tab, lp);
            navButtons[i] = tab;
        }
        return nav;
    }

    private void updateNavSelection() {
        for (int i = 0; i < navButtons.length; i++) {
            boolean selected = i == currentTab;
            navButtons[i].setTextColor(selected ? 0xFFFFFFFF : Ui.TEXT_DIM);
            navButtons[i].setBackground(selected
                    ? Ui.rounded(this, Ui.ACCENT, 0, 10)
                    : Ui.rounded(this, 0x00000000, 0, 10));
        }
    }

    void showTab(int tab) {
        currentTab = tab;
        detailsScreen = null;
        content.removeAllViews();
        View screen;
        switch (tab) {
            case TAB_SETTINGS:
                screen = settingsScreen;
                break;
            case TAB_LOGS:
                screen = logsScreen;
                break;
            case TAB_ABOUT:
                screen = aboutScreen;
                break;
            case TAB_LIBRARY:
            default:
                screen = libraryScreen;
                break;
        }
        content.addView(screen);
        updateNavSelection();
        if (screen == logsScreen) {
            logsScreen.onShow();
        }
    }

    void openDetails(AppEntry entry) {
        detailsScreen = new AppDetailsScreen(this, this, entry);
        currentTab = TAB_LIBRARY;
        content.removeAllViews();
        content.addView(detailsScreen);
        updateNavSelection();
    }

    void showLibrary() {
        showTab(TAB_LIBRARY);
    }

    @Override
    public void onBackPressed() {
        if (detailsScreen != null) {
            showLibrary();
        } else {
            super.onBackPressed();
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (libraryScreen != null) {
            libraryScreen.onActivityResult(requestCode, resultCode, data);
        }
    }

    @Override
    public void onRequestPermissionsResult(int requestCode, String[] permissions,
                                            int[] grantResults) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults);
        if (requestCode == LibraryScreen.REQ_PERM_STORAGE) {
            libraryScreen.scan();
        }
    }
}
