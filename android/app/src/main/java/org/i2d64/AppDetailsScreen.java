package org.i2d64;

import android.app.Activity;
import android.app.Dialog;
import android.content.Intent;
import android.view.Gravity;
import android.view.View;
import android.view.Window;
import android.view.WindowManager;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

import java.io.File;
import java.util.Locale;

/**
 * Full-screen sheet displaying Mach-O architecture, linked dylibs,
 * launch pre-flight checks, Launch button, and Delete button.
 */
public final class AppDetailsScreen {
    private AppDetailsScreen() {}

    public static void show(final Activity a, final AppEntry entry) {
        final Dialog dialog = new Dialog(a, android.R.style.Theme_Black_NoTitleBar);
        dialog.requestWindowFeature(Window.FEATURE_NO_TITLE);
        if (dialog.getWindow() != null) {
            dialog.getWindow().setLayout(
                    WindowManager.LayoutParams.MATCH_PARENT,
                    WindowManager.LayoutParams.MATCH_PARENT);
        }

        LinearLayout outer = new LinearLayout(a);
        outer.setOrientation(LinearLayout.VERTICAL);
        outer.setBackgroundColor(Ui.BG_PRIMARY);

        // Top bar
        LinearLayout topBar = new LinearLayout(a);
        topBar.setOrientation(LinearLayout.HORIZONTAL);
        topBar.setGravity(Gravity.CENTER_VERTICAL);
        int pad = Ui.dp(a, 16);
        topBar.setPadding(pad, Ui.dp(a, 12), pad, Ui.dp(a, 12));

        TextView closeBtn = Ui.button(a, "← Back", false, new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                dialog.dismiss();
            }
        });
        topBar.addView(closeBtn);

        TextView barTitle = Ui.title(a, "App Inspector", 16f);
        barTitle.setPadding(Ui.dp(a, 14), 0, 0, 0);
        topBar.addView(barTitle);
        outer.addView(topBar);

        ScrollView scroll = new ScrollView(a);
        scroll.setFillViewport(true);

        final LinearLayout root = new LinearLayout(a);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setPadding(pad, Ui.dp(a, 4), pad, Ui.dp(a, 28));

        // Hero card
        LinearLayout hero = Ui.card(a);
        LinearLayout heroTop = new LinearLayout(a);
        heroTop.setOrientation(LinearLayout.HORIZONTAL);
        heroTop.setGravity(Gravity.CENTER_VERTICAL);

        ImageView icon = new ImageView(a);
        int iconPx = Ui.dp(a, 68);
        LinearLayout.LayoutParams ilp = new LinearLayout.LayoutParams(iconPx, iconPx);
        ilp.rightMargin = Ui.dp(a, 14);
        icon.setLayoutParams(ilp);
        icon.setImageBitmap(LibraryScreen.buildAppIcon(a, entry, iconPx));
        heroTop.addView(icon);

        LinearLayout heroText = new LinearLayout(a);
        heroText.setOrientation(LinearLayout.VERTICAL);
        heroText.addView(Ui.title(a, entry.title, 18f));
        TextView bid = Ui.subtitle(a, entry.bundleId.isEmpty() ? entry.executable : entry.bundleId);
        bid.setPadding(0, Ui.dp(a, 2), 0, Ui.dp(a, 6));
        heroText.addView(bid);

        int archBg = entry.hasArm64 ? 0xFF143529 : 0xFF3B1D1D;
        int archFg = entry.hasArm64 ? Ui.SUCCESS : Ui.DANGER;
        heroText.addView(Ui.badge(a,
                entry.archBadge.toUpperCase(Locale.US), archBg, archFg));
        heroTop.addView(heroText);
        hero.addView(heroTop);

        // Action row: Launch + Delete
        LinearLayout btnRow = new LinearLayout(a);
        btnRow.setOrientation(LinearLayout.HORIZONTAL);
        LinearLayout.LayoutParams brlp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT);
        brlp.topMargin = Ui.dp(a, 14);

        boolean canRun = entry.hasArm64 && !entry.encrypted;
        String launchLabel = entry.encrypted
                ? "Encrypted IPA (Decryption Required)"
                : (!entry.hasArm64 ? "32-bit Only (Requires 64-bit ARM64)" : "Launch Game");
        TextView launchBtn = Ui.button(a, launchLabel, canRun, new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                if (entry.encrypted) {
                    Toast.makeText(a,
                            "This IPA is FairPlay encrypted (cryptid != 0). Use a decrypted IPA.",
                            Toast.LENGTH_LONG).show();
                    return;
                }
                if (!entry.hasArm64) {
                    Toast.makeText(a,
                            "This IPA is 32-bit only (" + entry.archBadge + "). i2D64 requires 64-bit ARM64.",
                            Toast.LENGTH_LONG).show();
                    return;
                }
                dialog.dismiss();
                Intent intent = new Intent(a, EmulatorActivity.class);
                intent.putExtra(EmulatorActivity.EXTRA_SOURCE_PATH, entry.sourcePath);
                intent.putExtra(EmulatorActivity.EXTRA_TITLE, entry.title);
                intent.putExtra(EmulatorActivity.EXTRA_BUNDLE_ID, entry.bundleId);
                a.startActivity(intent);
            }
        });
        LinearLayout.LayoutParams lbp = new LinearLayout.LayoutParams(
                0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f);
        lbp.rightMargin = Ui.dp(a, 8);
        btnRow.addView(launchBtn, lbp);

        TextView delBtn = Ui.button(a, "Remove", false, new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                deleteRecursive(new File(entry.sourcePath));
                dialog.dismiss();
                LibraryScreen.refresh(a);
                Toast.makeText(a, "Removed " + entry.title, Toast.LENGTH_SHORT).show();
            }
        });
        btnRow.addView(delBtn);
        hero.addView(btnRow, brlp);
        root.addView(hero);

        // Pre-flight check card
        root.addView(Ui.sectionHeader(a, "PRE-FLIGHT COMPATIBILITY"));
        final LinearLayout checkCard = Ui.card(a);
        String checks = NativeBridge.launchCheck(entry.sourcePath);
        if (checks != null && !checks.trim().isEmpty()) {
            for (String line : checks.split("\n")) {
                if (line.trim().isEmpty()) continue;
                String[] parts = line.split("\t", 2);
                String level = parts[0];
                String msg = parts.length > 1 ? parts[1] : line;
                boolean ok = "OK".equalsIgnoreCase(level);
                TextView tv = Ui.body(a, (ok ? "✓  " : "✕  ") + msg);
                tv.setTextColor(ok ? Ui.SUCCESS : Ui.DANGER);
                tv.setPadding(0, Ui.dp(a, 3), 0, Ui.dp(a, 3));
                checkCard.addView(tv);
            }
        }
        root.addView(checkCard);

        // Mach-O inspection card
        root.addView(Ui.sectionHeader(a, "MACH-O BINARY REPORT"));
        LinearLayout inspectCard = Ui.card(a);
        String report = NativeBridge.inspectApp(entry.sourcePath);
        TextView mono = Ui.mono(a, report != null ? report.trim() : "(no report)");
        mono.setTextIsSelectable(true);
        inspectCard.addView(mono);
        root.addView(inspectCard);

        scroll.addView(root);
        outer.addView(scroll, new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f));

        dialog.setContentView(outer);
        dialog.show();
    }

    private static void deleteRecursive(File f) {
        if (f == null || !f.exists()) return;
        if (f.isDirectory()) {
            File[] children = f.listFiles();
            if (children != null) {
                for (File c : children) {
                    deleteRecursive(c);
                }
            }
        }
        //noinspection ResultOfMethodCallIgnored
        f.delete();
    }
}
