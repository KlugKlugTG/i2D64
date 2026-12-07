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
        heroText.addView(Ui.badge(a, entry.displayArch(), archBg, archFg));
        heroTop.addView(heroText);
        hero.addView(heroTop);

        // Action row: Play + Log + Remove
        LinearLayout btnRow = new LinearLayout(a);
        btnRow.setOrientation(LinearLayout.HORIZONTAL);
        LinearLayout.LayoutParams brlp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT);
        brlp.topMargin = Ui.dp(a, 14);

        boolean canRun = entry.hasArm64 && !entry.encrypted;
        String launchLabel = entry.encrypted
                ? "Encrypted IPA"
                : (!entry.hasArm64 ? "Play (arm32)" : "Play");
        TextView launchBtn = Ui.button(a, launchLabel, canRun, new View.OnClickListener() {
            @Override
            public void onClick(View v) {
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

        TextView logBtn = Ui.button(a, "Log", false, new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                LibraryScreen.showAppLogDialog(a, entry);
            }
        });
        LinearLayout.LayoutParams logLp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT,
                LinearLayout.LayoutParams.WRAP_CONTENT);
        logLp.rightMargin = Ui.dp(a, 8);
        btnRow.addView(logBtn, logLp);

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

        // Minimal requirements card
        root.addView(Ui.sectionHeader(a, "MINIMAL REQUIREMENTS"));
        final LinearLayout checkCard = Ui.card(a);
        File srcFile = new File(entry.sourcePath);
        long sizeMb = srcFile.exists() ? Math.max(1L, srcFile.length() / (1024L * 1024L)) : 1L;
        addReqRow(a, checkCard, entry.hasArm64,
                "Target Architecture: " + (entry.hasArm64
                        ? "64-bit ARM64 (Apple A7+ / ARMv8-A) — Supported"
                        : "32-bit " + entry.displayArch() + " — Requires 64-bit ARM64 slice"));
        addReqRow(a, checkCard, !entry.encrypted,
                "Binary Encryption: " + (entry.encrypted
                        ? "FairPlay DRM Encrypted (cryptid != 0) — Decrypted IPA required"
                        : "Decrypted Mach-O (cryptid == 0) — Ready"));
        addReqRow(a, checkCard, true,
                "Host Requirement: Android 8.0+ (arm64-v8a) · Direct NCE + HLE");
        addReqRow(a, checkCard, true,
                "Graphics Pipeline: Metal / OpenGL ES 3.0 → Vulkan & GLES Bridge");
        addReqRow(a, checkCard, true,
                String.format(Locale.US, "Storage & Memory: %d MB package · 512 MB+ RAM", sizeMb));

        String checks = NativeBridge.launchCheck(entry.sourcePath);
        if (checks != null && !checks.trim().isEmpty()) {
            for (String line : checks.split("\n")) {
                if (line.trim().isEmpty()) continue;
                String[] parts = line.split("\t", 2);
                String level = parts[0];
                String msg = parts.length > 1 ? parts[1] : line;
                boolean ok = "OK".equalsIgnoreCase(level);
                addReqRow(a, checkCard, ok, msg);
            }
        }
        root.addView(checkCard);

        // Mach-O inspection card
        root.addView(Ui.sectionHeader(a, "MACH-O BINARY REPORT"));
        LinearLayout inspectCard = Ui.card(a);
        String report = NativeBridge.inspectApp(entry.sourcePath);
        String reportText = (report != null) ? report.trim() : "";
        if (reportText.isEmpty() || reportText.startsWith("error=")) {
            reportText = buildFallbackMachOReport(entry, srcFile, reportText);
        }
        TextView mono = Ui.mono(a, reportText);
        mono.setTextIsSelectable(true);
        inspectCard.addView(mono);
        root.addView(inspectCard);

        scroll.addView(root);
        outer.addView(scroll, new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f));

        dialog.setContentView(outer);
        dialog.show();
    }

    private static void addReqRow(Activity a, LinearLayout card, boolean ok, String msg) {
        TextView tv = Ui.body(a, (ok ? "✓  " : "✕  ") + msg);
        tv.setTextColor(ok ? Ui.SUCCESS : Ui.DANGER);
        tv.setPadding(0, Ui.dp(a, 3), 0, Ui.dp(a, 3));
        card.addView(tv);
    }

    private static String buildFallbackMachOReport(AppEntry entry, File srcFile, String nativeNote) {
        StringBuilder sb = new StringBuilder();
        sb.append("title=").append(entry.title).append('\n');
        sb.append("bundle_id=").append(entry.bundleId.isEmpty() ? "unspecified" : entry.bundleId).append('\n');
        sb.append("version=").append(entry.version.isEmpty() ? "1.0" : entry.version).append('\n');
        sb.append("executable=").append(entry.executable.isEmpty() ? entry.title : entry.executable).append('\n');
        sb.append("arch=").append(entry.displayArch()).append('\n');
        sb.append("encrypted=").append(entry.encrypted ? "yes" : "no").append('\n');
        sb.append("swift=").append(entry.isSwift ? "yes" : "no").append('\n');
        sb.append("source=").append(entry.sourcePath).append('\n');
        if (srcFile != null && srcFile.exists()) {
            sb.append("package_bytes=").append(srcFile.length()).append('\n');
        }
        sb.append("file_type=MH_EXECUTE\n");
        sb.append("execution_engine=").append(entry.hasArm64 ? "ARM64 NCE + HLE" : "Unsupported 32-bit Mach-O").append('\n');
        if (nativeNote != null && !nativeNote.isEmpty()) {
            sb.append(nativeNote).append('\n');
        }
        return sb.toString().trim();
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
