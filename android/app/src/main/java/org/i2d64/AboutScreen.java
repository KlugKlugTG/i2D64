package org.i2d64;

import android.app.Activity;
import android.content.Intent;
import android.graphics.Typeface;
import android.net.Uri;
import android.os.Handler;
import android.os.Looper;
import android.view.Gravity;
import android.view.View;
import android.widget.Button;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import java.util.LinkedHashMap;
import java.util.Map;

/**
 * About tab: app identity, live native-core info (version, active
 * device model, HLE library count), project blurb and links.
 */
final class AboutScreen extends LinearLayout {

    private static final String REPO_URL = "https://github.com/RadekParek/i2D64";

    private final Activity activity;
    private final Handler main = new Handler(Looper.getMainLooper());
    private LinearLayout infoCard;

    AboutScreen(Activity activity) {
        super(activity);
        this.activity = activity;
        setOrientation(VERTICAL);
        setBackgroundColor(Ui.BG);

        ScrollView scroll = new ScrollView(activity);
        scroll.setFillViewport(true);
        addView(scroll, new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT));

        LinearLayout body = new LinearLayout(activity);
        body.setOrientation(VERTICAL);
        body.setGravity(Gravity.CENTER_HORIZONTAL);
        int pad = Ui.dp(activity, 16);
        body.setPadding(pad, pad, pad, pad);
        scroll.addView(body, new LayoutParams(
                LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT));

        ImageView icon = new ImageView(activity);
        icon.setImageResource(R.mipmap.ic_launcher);
        int iconSize = Ui.dp(activity, 104);
        body.addView(icon, new LayoutParams(iconSize, iconSize));

        TextView name = Ui.text(activity, "i2D64", 30, Ui.TEXT);
        name.setTypeface(Typeface.DEFAULT_BOLD);
        name.setGravity(Gravity.CENTER);
        body.addView(name, Ui.withTopMargin(activity, 10));

        TextView tagline = Ui.text(activity, "Run iOS apps on Android", 14, Ui.TEXT_DIM);
        tagline.setGravity(Gravity.CENTER);
        body.addView(tagline, Ui.withTopMargin(activity, 2));

        infoCard = Ui.card(activity);
        infoCard.addView(Ui.sectionTitle(activity, "NATIVE CORE"));
        TextView loading = Ui.text(activity, "Loading…", 13, Ui.TEXT_DIM);
        infoCard.addView(loading, Ui.withTopMargin(activity, 8));
        body.addView(infoCard, Ui.withTopMargin(activity, 18));

        LinearLayout aboutCard = Ui.card(activity);
        aboutCard.addView(Ui.sectionTitle(activity, "ABOUT"));
        TextView about = Ui.text(activity,
                "i2D64 is a high-level emulator in the spirit of HyperHLE: "
                        + "instead of emulating the CPU, it loads iOS Mach-O binaries "
                        + "natively on ARM64 Android and re-implements the system "
                        + "libraries they call — Mach-O loading, dyld fixups (classic "
                        + "and chained), and an HLE libc with 280+ functions.\n\n"
                        + "The Library tab scans .ipa files with the same parser the "
                        + "core uses to load them. Rendering (UIKit) is still in "
                        + "progress — see LIMITATIONS.md in the repository for an "
                        + "honest status list.",
                13, Ui.TEXT_DIM);
        about.setLineSpacing(Ui.dp(activity, 3), 1f);
        aboutCard.addView(about, Ui.withTopMargin(activity, 8));
        body.addView(aboutCard, Ui.withTopMargin(activity, 12));

        Button repo = Ui.ghostButton(activity, "GitHub repository");
        repo.setOnClickListener(v -> {
            try {
                activity.startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(REPO_URL)));
            } catch (Exception ignored) {
            }
        });
        body.addView(repo, Ui.withTopMargin(activity, 16));

        TextView license = Ui.text(activity,
                "i2D64 · Mozilla Public License 2.0 · core written in Rust",
                11, Ui.TEXT_FAINT);
        license.setGravity(Gravity.CENTER);
        body.addView(license, Ui.withTopMargin(activity, 12));

        loadCoreInfo();
    }

    private void loadCoreInfo() {
        new Thread(() -> {
            Map<String, String> info = new LinkedHashMap<>();
            int ping = -1;
            try {
                ping = NativeBridge.nativePing();
                String raw = NativeBridge.nativeCoreInfo();
                if (raw != null) {
                    for (String line : raw.split("\n")) {
                        int eq = line.indexOf('=');
                        if (eq > 0) {
                            info.put(line.substring(0, eq), line.substring(eq + 1));
                        }
                    }
                }
            } catch (Throwable ignored) {
            }
            int pingValue = ping;
            main.post(() -> renderInfo(info, pingValue));
        }).start();
    }

    private void renderInfo(Map<String, String> info, int ping) {
        infoCard.removeAllViews();
        infoCard.addView(Ui.sectionTitle(activity, "NATIVE CORE"));
        if (info.isEmpty()) {
            TextView t = Ui.text(activity,
                    "Native core unavailable in this build.", 13, Ui.FAIL);
            infoCard.addView(t, Ui.withTopMargin(activity, 8));
            return;
        }
        addRow("Version", info.getOrDefault("version", "-"));
        addRow("Emulated device", info.getOrDefault("device_name", "-"));
        addRow("Model identifier", info.getOrDefault("device_machine", "-"));
        addRow("Screen", info.getOrDefault("screen_points", "-")
                + "  ·  native " + info.getOrDefault("native_pixels", "-") + " px");
        addRow("HLE libraries", info.getOrDefault("hle_libraries", "-"));
        addRow("Auto-stub", "1".equals(info.get("auto_stub")) ? "on" : "off");
        addRow("Log level", info.getOrDefault("log_level", "-"));
        if (ping > 0) {
            TextView ok = Ui.text(activity,
                    "JNI OK — native core answered (device width " + ping + " px)",
                    12, Ui.OK);
            infoCard.addView(ok, Ui.withTopMargin(activity, 10));
        }
    }

    private void addRow(String key, String value) {
        LinearLayout row = Ui.keyValueRow(activity, key, value);
        LayoutParams lp = Ui.withTopMargin(activity, 8);
        infoCard.addView(row, lp);
    }
}
