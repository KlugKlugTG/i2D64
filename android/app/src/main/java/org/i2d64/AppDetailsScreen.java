package org.i2d64;

import android.app.Activity;
import android.graphics.Bitmap;
import android.graphics.Typeface;
import android.os.Handler;
import android.os.Looper;
import android.text.SpannableStringBuilder;
import android.text.Spanned;
import android.text.style.ForegroundColorSpan;
import android.text.style.StyleSpan;
import android.view.Gravity;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

/**
 * Game detail and binary analysis sheet: hero card with iOS squircle icon,
 * direct LAUNCH GAME button, pre-flight compatibility checklist, and Mach-O
 * segment/dylib inspector.
 */
final class AppDetailsScreen extends LinearLayout {

    private final Activity activity;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final AppEntry entry;

    private final TextView output;

    AppDetailsScreen(Activity activity, MainActivity host, AppEntry entry, Bitmap preloadedIcon) {
        super(activity);
        this.activity = activity;
        this.entry = entry;
        setOrientation(VERTICAL);
        setBackgroundColor(Ui.BG);

        ScrollView scroll = new ScrollView(activity);
        scroll.setFillViewport(true);
        addView(scroll, new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT));

        LinearLayout body = new LinearLayout(activity);
        body.setOrientation(VERTICAL);
        int pad = Ui.dp(activity, 14);
        body.setPadding(pad, Ui.dp(activity, 10), pad, pad);
        scroll.addView(body, new LayoutParams(
                LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT));

        TextView backBtn = Ui.secondaryButton(activity, "BACK TO LIBRARY");
        backBtn.setOnClickListener(v -> host.showLibrary());
        LayoutParams backLp = new LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT);
        backLp.bottomMargin = Ui.dp(activity, 10);
        body.addView(backBtn, backLp);

        // Hero identity card
        LinearLayout heroCard = Ui.card(activity);
        LinearLayout topRow = new LinearLayout(activity);
        topRow.setOrientation(HORIZONTAL);
        topRow.setGravity(Gravity.CENTER_VERTICAL);

        int iconSize = Ui.dp(activity, 72);
        ImageView iconView = new ImageView(activity);
        iconView.setScaleType(ImageView.ScaleType.FIT_XY);
        Bitmap sq = preloadedIcon != null
                ? preloadedIcon
                : LibraryScreen.getOrLoadSquircleIcon(entry, iconSize);
        iconView.setImageBitmap(sq);
        LayoutParams ilp = new LayoutParams(iconSize, iconSize);
        ilp.rightMargin = Ui.dp(activity, 14);
        topRow.addView(iconView, ilp);

        LinearLayout titleCol = new LinearLayout(activity);
        titleCol.setOrientation(VERTICAL);
        titleCol.setLayoutParams(new LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f));
        titleCol.addView(Ui.title(activity, entry.title, 18));

        String sub = entry.bundleId.isEmpty() ? entry.executable : entry.bundleId;
        if (!entry.version.isEmpty()) {
            sub += "  (v" + entry.version + ")";
        }
        TextView subTv = Ui.mono(activity, sub, 12);
        subTv.setTextColor(Ui.TEXT_SUB);
        titleCol.addView(subTv);

        LinearLayout chips = new LinearLayout(activity);
        chips.setOrientation(HORIZONTAL);
        chips.setPadding(0, Ui.dp(activity, 6), 0, 0);
        addChip(chips, entry.archBadge.toUpperCase(), entry.isRunnableArch() ? Ui.OK : Ui.FAIL);
        addChip(chips, entry.encrypted ? "ENCRYPTED" : "DECRYPTED", entry.encrypted ? Ui.FAIL : Ui.OK);
        addChip(chips, "METAL -> VULKAN", Ui.ACCENT);
        titleCol.addView(chips);
        topRow.addView(titleCol);
        heroCard.addView(topRow);

        // Primary LAUNCH GAME button inside hero card
        TextView launchBtn = Ui.primaryButton(activity, "LAUNCH GAME");
        launchBtn.setPadding(0, Ui.dp(activity, 12), 0, Ui.dp(activity, 12));
        launchBtn.setOnClickListener(v -> LibraryScreen.launchGame(activity, entry));
        LayoutParams llp = new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT);
        llp.topMargin = Ui.dp(activity, 14);
        heroCard.addView(launchBtn, llp);

        heroCard.addView(Ui.divider(activity));
        heroCard.addView(Ui.keyValueRow(activity, "Executable", entry.executable));
        heroCard.addView(Ui.keyValueRow(activity, "Bundle ID",
                entry.bundleId.isEmpty() ? "(none)" : entry.bundleId));
        heroCard.addView(Ui.keyValueRow(activity, "Architecture", entry.archBadge));
        heroCard.addView(Ui.keyValueRow(activity, "Source", entry.sourcePath));

        body.addView(heroCard);

        // Action row: Compatibility Check vs Mach-O Inspector
        LinearLayout actionRow = new LinearLayout(activity);
        actionRow.setOrientation(HORIZONTAL);
        LayoutParams arLp = new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT);
        arLp.topMargin = Ui.dp(activity, 10);
        arLp.bottomMargin = Ui.dp(activity, 10);
        actionRow.setLayoutParams(arLp);

        TextView checkBtn = Ui.secondaryButton(activity, "COMPATIBILITY CHECK");
        checkBtn.setOnClickListener(v -> runLaunchCheck());
        LayoutParams c1 = new LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f);
        c1.rightMargin = Ui.dp(activity, 6);
        actionRow.addView(checkBtn, c1);

        TextView inspectBtn = Ui.secondaryButton(activity, "MACH-O INSPECTOR");
        inspectBtn.setOnClickListener(v -> runInspect());
        LayoutParams c2 = new LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f);
        c2.leftMargin = Ui.dp(activity, 6);
        actionRow.addView(inspectBtn, c2);

        body.addView(actionRow);

        LinearLayout outCard = Ui.card(activity);
        output = Ui.mono(activity, "Running pre-flight check...", 12);
        outCard.addView(output);
        body.addView(outCard);

        runLaunchCheck();
    }

    private void addChip(LinearLayout row, String label, int color) {
        TextView c = Ui.chip(activity, label, color);
        LayoutParams lp = new LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT);
        lp.rightMargin = Ui.dp(activity, 6);
        row.addView(c, lp);
    }

    private void runLaunchCheck() {
        output.setText("Running native pre-flight verification...");
        new Thread(() -> {
            final String raw = NativeBridge.nativeLaunchCheck(entry.sourcePath);
            main.post(() -> output.setText(formatLaunchCheck(raw)));
        }).start();
    }

    private void runInspect() {
        output.setText("Parsing Mach-O headers, segments, and dyld fixups...");
        new Thread(() -> {
            final String raw = NativeBridge.nativeInspectApp(entry.sourcePath);
            main.post(() -> output.setText(formatInspect(raw)));
        }).start();
    }

    private CharSequence formatLaunchCheck(String raw) {
        SpannableStringBuilder sb = new SpannableStringBuilder();
        if (raw == null || raw.isEmpty()) {
            sb.append("No launch check output.");
            return sb;
        }
        for (String line : raw.split("\n")) {
            if (line.isEmpty()) {
                continue;
            }
            String[] p = line.split("\t", 2);
            String level = p[0];
            String msg = p.length > 1 ? p[1] : "";
            int color;
            String tag;
            switch (level) {
                case "OK":
                    color = Ui.OK;
                    tag = "[PASS]  ";
                    break;
                case "WARN":
                    color = Ui.WARN;
                    tag = "[INFO]  ";
                    break;
                default:
                    color = Ui.FAIL;
                    tag = "[FAIL]  ";
                    break;
            }
            int start = sb.length();
            sb.append(tag);
            sb.setSpan(new ForegroundColorSpan(color), start, sb.length(),
                    Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            sb.setSpan(new StyleSpan(Typeface.BOLD), start, sb.length(),
                    Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            sb.append(msg).append("\n");
        }
        return sb;
    }

    private CharSequence formatInspect(String raw) {
        if (raw == null || raw.isEmpty()) {
            return "Empty inspection report.";
        }
        StringBuilder out = new StringBuilder();
        for (String line : raw.split("\n")) {
            if (line.isEmpty()) {
                continue;
            }
            int eq = line.indexOf('=');
            if (eq <= 0) {
                out.append(line).append('\n');
                continue;
            }
            String k = line.substring(0, eq);
            String v = line.substring(eq + 1);
            out.append(String.format("%-16s %s\n", k, v));
        }
        return out.toString();
    }
}
