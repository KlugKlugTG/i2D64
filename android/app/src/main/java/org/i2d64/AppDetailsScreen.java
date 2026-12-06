package org.i2d64;

import android.app.Activity;
import android.graphics.Typeface;
import android.os.Handler;
import android.os.Looper;
import android.text.SpannableStringBuilder;
import android.text.Spanned;
import android.text.style.ForegroundColorSpan;
import android.text.style.StyleSpan;
import android.view.View;
import android.widget.Button;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

/**
 * App details: identity card from the library scan, a native
 * "launch check" readiness checklist, and the full Mach-O
 * inspection report from the Rust core.
 */
final class AppDetailsScreen extends LinearLayout {

    private final Activity activity;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final AppEntry entry;

    private TextView output;
    private Button checkButton;
    private Button inspectButton;

    AppDetailsScreen(Activity activity, MainActivity host, AppEntry entry) {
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
        int pad = Ui.dp(activity, 16);
        body.setPadding(pad, pad, pad, pad);
        scroll.addView(body, new LayoutParams(
                LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT));

        Button back = Ui.ghostButton(activity, "←  Library");
        back.setOnClickListener(v -> host.showLibrary());
        body.addView(back, Ui.matchWidth(activity));

        // Header card: icon + title + ids.
        LinearLayout headerCard = Ui.card(activity);
        LinearLayout headerRow = new LinearLayout(activity);
        headerRow.setOrientation(HORIZONTAL);

        ImageView icon = new ImageView(activity);
        int iconSize = Ui.dp(activity, 68);
        icon.setLayoutParams(new LayoutParams(iconSize, iconSize));
        icon.setScaleType(ImageView.ScaleType.CENTER_CROP);
        headerRow.addView(icon);
        new Thread(() -> {
            android.graphics.Bitmap bmp = LibraryScreen.decodeIcon(entry.sourcePath);
            main.post(() -> {
                if (bmp != null) {
                    icon.setImageBitmap(bmp);
                    icon.setColorFilter(null);
                } else {
                    icon.setImageResource(R.drawable.ic_launcher_foreground);
                    icon.setColorFilter(Ui.ACCENT);
                }
            });
        }).start();

        LinearLayout texts = new LinearLayout(activity);
        texts.setOrientation(VERTICAL);
        LayoutParams textLp = new LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f);
        textLp.leftMargin = Ui.dp(activity, 14);
        texts.setLayoutParams(textLp);

        TextView title = Ui.text(activity,
                entry.title.isEmpty() ? entry.executable : entry.title, 20, Ui.TEXT);
        title.setTypeface(Typeface.DEFAULT_BOLD);
        texts.addView(title);

        TextView bundle = Ui.text(activity,
                entry.bundleId.isEmpty() ? "(no bundle id)" : entry.bundleId, 13, Ui.TEXT_DIM);
        texts.addView(bundle, Ui.withTopMargin(activity, 2));

        StringBuilder ver = new StringBuilder();
        if (!entry.version.isEmpty()) {
            ver.append("version ").append(entry.version).append("   ");
        }
        ver.append(entry.executable);
        TextView sub = Ui.text(activity, ver.toString(), 12, Ui.TEXT_FAINT);
        texts.addView(sub, Ui.withTopMargin(activity, 2));
        headerRow.addView(texts);
        headerCard.addView(headerRow);
        body.addView(headerCard, Ui.withTopMargin(activity, 12));

        // Facts card.
        LinearLayout facts = Ui.card(activity);
        facts.addView(Ui.keyValueRow(activity, "Architecture", entry.archBadge));
        facts.addView(Ui.keyValueRow(activity, "Encrypted",
                entry.encrypted ? "yes (FairPlay)" : "no"));
        facts.addView(Ui.keyValueRow(activity, "Swift", entry.swift ? "yes" : "no"));
        facts.addView(Ui.keyValueRow(activity, "Executable", entry.executable));
        TextView path = Ui.mono(activity, entry.sourcePath, 11);
        facts.addView(Ui.keyValueRow(activity, "Source", ""));
        facts.addView(path, Ui.withTopMargin(activity, 2));
        body.addView(facts, Ui.withTopMargin(activity, 12));

        // Actions.
        checkButton = Ui.primaryButton(activity, "Launch check");
        checkButton.setOnClickListener(v -> runLaunchCheck());
        body.addView(checkButton, Ui.withTopMargin(activity, 14));

        inspectButton = Ui.ghostButton(activity, "Inspect Mach-O");
        inspectButton.setOnClickListener(v -> runInspect());
        body.addView(inspectButton, Ui.withTopMargin(activity, 8));

        // Output card.
        LinearLayout outCard = Ui.card(activity);
        output = Ui.mono(activity, "Pick an action above.", 12);
        output.setLineSpacing(Ui.dp(activity, 3), 1f);
        outCard.addView(output);
        body.addView(outCard, Ui.withTopMargin(activity, 12));
    }

    private void setBusy(boolean busy) {
        checkButton.setEnabled(!busy);
        inspectButton.setEnabled(!busy);
    }

    private void runLaunchCheck() {
        setBusy(true);
        output.setText("Checking…");
        new Thread(() -> {
            String result = safeCall(() -> NativeBridge.nativeLaunchCheck(entry.sourcePath));
            main.post(() -> {
                setBusy(false);
                output.setText(renderChecklist(result));
            });
        }).start();
    }

    private void runInspect() {
        setBusy(true);
        output.setText("Inspecting…");
        new Thread(() -> {
            String result = safeCall(() -> NativeBridge.nativeInspectApp(entry.sourcePath));
            main.post(() -> {
                setBusy(false);
                output.setText(renderInspect(result));
            });
        }).start();
    }

    private interface NativeCall {
        String run();
    }

    private String safeCall(NativeCall call) {
        try {
            String s = call.run();
            return s == null ? "(no response from native core)" : s;
        } catch (Throwable t) {
            return "error=native call failed: " + t;
        }
    }

    /** LEVEL TAB message lines, level colored. */
    private CharSequence renderChecklist(String result) {
        SpannableStringBuilder sb = new SpannableStringBuilder();
        for (String line : result.split("\n")) {
            if (line.isEmpty()) {
                continue;
            }
            String level = line;
            String msg = "";
            int tab = line.indexOf('\t');
            if (tab > 0) {
                level = line.substring(0, tab);
                msg = line.substring(tab + 1);
            }
            int color = Ui.TEXT_DIM;
            if ("OK".equals(level)) {
                color = Ui.OK;
            } else if ("WARN".equals(level)) {
                color = Ui.WARN;
            } else if ("FAIL".equals(level)) {
                color = Ui.FAIL;
            }
            int start = sb.length();
            sb.append(level);
            sb.setSpan(new ForegroundColorSpan(color), start, sb.length(),
                    Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            sb.setSpan(new StyleSpan(Typeface.BOLD), start, sb.length(),
                    Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            sb.append("  ").append(msg).append("\n");
        }
        if (sb.length() == 0) {
            sb.append("(empty result)");
        }
        return sb;
    }

    /** key=value lines; keys dimmed. */
    private CharSequence renderInspect(String result) {
        SpannableStringBuilder sb = new SpannableStringBuilder();
        for (String line : result.split("\n")) {
            if (line.isEmpty()) {
                continue;
            }
            int eq = line.indexOf('=');
            if (eq > 0) {
                int start = sb.length();
                sb.append(line, 0, eq);
                sb.setSpan(new ForegroundColorSpan(Ui.TEXT_FAINT), start, sb.length(),
                        Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
                sb.append(": ");
                sb.append(line.substring(eq + 1));
            } else {
                sb.append(line);
            }
            sb.append("\n");
        }
        if (sb.length() == 0) {
            sb.append("(empty result)");
        }
        return sb;
    }
}
