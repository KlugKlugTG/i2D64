package org.i2d64;

import android.app.Activity;
import android.content.Intent;
import android.graphics.Typeface;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.view.Gravity;
import android.view.View;
import android.view.Window;
import android.view.WindowManager;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;

/**
 * Main host activity for the i2D64 Android frontend.
 * Provides a dark, responsive shell with 4 tabs:
 * Library, Settings, Logs, and About.
 */
public final class MainActivity extends Activity {
    private static final int REQ_PICK_IPA = 1001;
    private static final int REQ_PICK_FOLDER = 1002;

    private FrameLayout contentFrame;
    private final TextView[] tabLabels = new TextView[4];
    private final View[] tabIndicators = new View[4];
    private int activeTab = 0;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        requestWindowFeature(Window.FEATURE_NO_TITLE);
        configureStatusBar();
        SettingsScreen.loadPersisted(this);

        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(Ui.BG_PRIMARY);

        root.addView(buildTopBar());

        contentFrame = new FrameLayout(this);
        LinearLayout.LayoutParams clp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f);
        root.addView(contentFrame, clp);

        root.addView(buildBottomNav());

        setContentView(root);
        selectTab(0);
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (activeTab == 0) {
            LibraryScreen.refresh(this);
        }
    }

    private void configureStatusBar() {
        if (Build.VERSION.SDK_INT >= 21) {
            Window w = getWindow();
            w.addFlags(WindowManager.LayoutParams.FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS);
            w.setStatusBarColor(Ui.BG_PRIMARY);
            w.setNavigationBarColor(Ui.BG_SURFACE);
        }
    }

    private View buildTopBar() {
        LinearLayout bar = new LinearLayout(this);
        bar.setOrientation(LinearLayout.HORIZONTAL);
        bar.setGravity(Gravity.CENTER_VERTICAL);
        bar.setBackgroundColor(Ui.BG_PRIMARY);
        int hPad = Ui.dp(this, 16);
        int vPad = Ui.dp(this, 12);
        bar.setPadding(hPad, vPad, hPad, vPad);

        TextView dot = new TextView(this);
        dot.setText("◆");
        dot.setTextColor(Ui.ACCENT);
        dot.setTextSize(18f);
        dot.setPadding(0, 0, Ui.dp(this, 10), 0);
        bar.addView(dot);

        LinearLayout titleBox = new LinearLayout(this);
        titleBox.setOrientation(LinearLayout.VERTICAL);
        LinearLayout.LayoutParams tlp = new LinearLayout.LayoutParams(
                0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f);
        titleBox.setLayoutParams(tlp);

        TextView name = new TextView(this);
        name.setText("i2D64");
        name.setTextColor(Ui.TEXT_PRIMARY);
        name.setTextSize(19f);
        name.setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD));
        titleBox.addView(name);

        TextView tag = new TextView(this);
        tag.setText("64-bit iOS Emulator • iPhone 15 Pro (iOS 17.0)");
        tag.setTextColor(Ui.TEXT_SECONDARY);
        tag.setTextSize(11.5f);
        titleBox.addView(tag);

        bar.addView(titleBox);

        TextView vkPill = Ui.badge(this, "METAL/VK", 0xFF143529, Ui.SUCCESS);
        LinearLayout.LayoutParams vklp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT,
                LinearLayout.LayoutParams.WRAP_CONTENT);
        vklp.rightMargin = Ui.dp(this, 6);
        bar.addView(vkPill, vklp);

        TextView pill = Ui.badge(this, "ARM64 NCE", 0xFF2E1E0F, Ui.ACCENT);
        bar.addView(pill);

        return bar;
    }

    private View buildBottomNav() {
        LinearLayout navWrap = new LinearLayout(this);
        navWrap.setOrientation(LinearLayout.VERTICAL);
        navWrap.setBackgroundColor(Ui.BG_SURFACE);

        View topBorder = new View(this);
        topBorder.setBackgroundColor(Ui.BORDER);
        navWrap.addView(topBorder, new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, Ui.dp(this, 1)));

        LinearLayout nav = new LinearLayout(this);
        nav.setOrientation(LinearLayout.HORIZONTAL);
        nav.setGravity(Gravity.CENTER);
        nav.setPadding(Ui.dp(this, 6), Ui.dp(this, 6), Ui.dp(this, 6), Ui.dp(this, 8));

        String[] names = new String[]{"Library", "Settings", "Logs", "About"};
        for (int i = 0; i < names.length; i++) {
            final int idx = i;
            LinearLayout cell = new LinearLayout(this);
            cell.setOrientation(LinearLayout.VERTICAL);
            cell.setGravity(Gravity.CENTER);
            int padV = Ui.dp(this, 6);
            cell.setPadding(0, padV, 0, padV);

            View indicator = new View(this);
            LinearLayout.LayoutParams ilp = new LinearLayout.LayoutParams(
                    Ui.dp(this, 24), Ui.dp(this, 3));
            ilp.bottomMargin = Ui.dp(this, 5);
            indicator.setLayoutParams(ilp);
            indicator.setBackground(Ui.roundRect(this, Ui.ACCENT, 0, 2, 0));
            tabIndicators[i] = indicator;
            cell.addView(indicator);

            TextView label = new TextView(this);
            label.setText(names[i]);
            label.setTextSize(13f);
            label.setGravity(Gravity.CENTER);
            tabLabels[i] = label;
            cell.addView(label);

            cell.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    selectTab(idx);
                }
            });

            LinearLayout.LayoutParams clp = new LinearLayout.LayoutParams(
                    0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f);
            nav.addView(cell, clp);
        }

        navWrap.addView(nav);
        return navWrap;
    }

    public void openLogsTab() {
        selectTab(2);
    }

    public void selectTab(int index) {
        activeTab = index;
        for (int i = 0; i < tabLabels.length; i++) {
            boolean sel = (i == index);
            tabLabels[i].setTextColor(sel ? Ui.ACCENT : Ui.TEXT_SECONDARY);
            tabLabels[i].setTypeface(Typeface.create(Typeface.DEFAULT,
                    sel ? Typeface.BOLD : Typeface.NORMAL));
            tabIndicators[i].setVisibility(sel ? View.VISIBLE : View.INVISIBLE);
        }

        contentFrame.removeAllViews();
        View page;
        switch (index) {
            case 0:
                page = LibraryScreen.create(this);
                break;
            case 1:
                page = SettingsScreen.create(this);
                break;
            case 2:
                page = LogsScreen.create(this);
                break;
            default:
                page = AboutScreen.create(this);
                break;
        }
        contentFrame.addView(page, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT));
    }

    public void pickIpaFile() {
        try {
            Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
            intent.addCategory(Intent.CATEGORY_OPENABLE);
            intent.setType("*/*");
            startActivityForResult(intent, REQ_PICK_IPA);
        } catch (Throwable ignored) {
        }
    }

    public void pickIpaFolder() {
        if (Build.VERSION.SDK_INT >= 21) {
            try {
                Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
                startActivityForResult(intent, REQ_PICK_FOLDER);
            } catch (Throwable ignored) {
            }
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (resultCode != Activity.RESULT_OK || data == null) return;
        Uri uri = data.getData();
        if (uri == null) return;

        if (requestCode == REQ_PICK_IPA) {
            LibraryScreen.copyPickedFile(this, uri);
        } else if (requestCode == REQ_PICK_FOLDER) {
            LibraryScreen.copyPickedFolder(this, uri);
        }
    }
}
