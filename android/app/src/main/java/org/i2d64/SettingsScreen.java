package org.i2d64;

import android.app.Activity;
import android.content.Context;
import android.content.SharedPreferences;
import android.os.Handler;
import android.os.Looper;
import android.view.View;
import android.widget.AdapterView;
import android.widget.ArrayAdapter;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.Spinner;
import android.widget.Switch;
import android.widget.TextView;

import java.util.ArrayList;
import java.util.List;

/**
 * Settings tab: emulated device model, debugging switches and log
 * level. Values persist in SharedPreferences and are pushed into
 * the Rust core via {@code NativeBridge.nativeApplySettings} —
 * the same call {@link #applyFromPrefs} makes at app start, so
 * the native side always matches what the UI shows.
 */
final class SettingsScreen extends LinearLayout {

    private static final String PREFS = "i2d64_settings";
    private static final String KEY_DEVICE = "device_id";
    private static final String KEY_AUTO_STUB = "auto_stub";
    private static final String KEY_TRACE_HLE = "trace_hle";
    private static final String KEY_LOG_LEVEL = "log_level";

    private static final String[] LOG_LEVELS = {"error", "warn", "info", "debug", "trace"};

    private final Activity activity;
    private final Handler main = new Handler(Looper.getMainLooper());

    private final List<String[]> devices = new ArrayList<>(); // id, name, machine, pts, scale, native
    private Spinner deviceSpinner;
    private TextView deviceInfo;
    private Switch autoStubSwitch;
    private Switch traceSwitch;
    private Spinner logSpinner;
    private TextView statusText;

    SettingsScreen(Activity activity) {
        super(activity);
        this.activity = activity;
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

        body.addView(Ui.title(activity, "Settings"));

        // Device card.
        LinearLayout deviceCard = Ui.card(activity);
        deviceCard.addView(Ui.sectionTitle(activity, "EMULATED DEVICE"));
        deviceSpinner = new Spinner(activity);
        deviceSpinner.setBackground(Ui.rounded(activity, 0xFF2A2A2A, Ui.CARD_STROKE, 10));
        deviceCard.addView(deviceSpinner, Ui.withTopMargin(activity, 10));
        deviceInfo = Ui.text(activity, "", 12, Ui.TEXT_DIM);
        deviceCard.addView(deviceInfo, Ui.withTopMargin(activity, 8));
        body.addView(deviceCard, Ui.withTopMargin(activity, 14));

        // Debugging card.
        LinearLayout debugCard = Ui.card(activity);
        debugCard.addView(Ui.sectionTitle(activity, "DEBUGGING"));

        autoStubSwitch = new Switch(activity);
        autoStubSwitch.setText("Auto-stub missing symbols");
        autoStubSwitch.setTextColor(Ui.TEXT);
        autoStubSwitch.setTextSize(15);
        debugCard.addView(autoStubSwitch, Ui.withTopMargin(activity, 10));
        debugCard.addView(Ui.text(activity,
                "When a game calls a not-yet-implemented function, fake a return of 0 and keep running. Every faked call is logged. Debugging aid — off by default.",
                12, Ui.TEXT_DIM), Ui.withTopMargin(activity, 4));

        traceSwitch = new Switch(activity);
        traceSwitch.setText("Trace HLE calls");
        traceSwitch.setTextColor(Ui.TEXT);
        traceSwitch.setTextSize(15);
        debugCard.addView(traceSwitch, Ui.withTopMargin(activity, 14));
        debugCard.addView(Ui.text(activity,
                "Record every guest→host call in the Logs tab.",
                12, Ui.TEXT_DIM), Ui.withTopMargin(activity, 4));

        TextView logLabel = Ui.text(activity, "Log level", 15, Ui.TEXT);
        debugCard.addView(logLabel, Ui.withTopMargin(activity, 14));
        logSpinner = new Spinner(activity);
        logSpinner.setBackground(Ui.rounded(activity, 0xFF2A2A2A, Ui.CARD_STROKE, 10));
        debugCard.addView(logSpinner, Ui.withTopMargin(activity, 6));
        body.addView(debugCard, Ui.withTopMargin(activity, 12));

        Button save = Ui.primaryButton(activity, "Apply settings");
        save.setOnClickListener(v -> applyAndSave());
        body.addView(save, Ui.withTopMargin(activity, 16));

        statusText = Ui.text(activity, "", 13, Ui.TEXT_DIM);
        body.addView(statusText, Ui.withTopMargin(activity, 10));

        loadDevicesAndPrefs();
    }

    private void loadDevicesAndPrefs() {
        SharedPreferences prefs = activity.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
        String savedDevice = prefs.getString(KEY_DEVICE, "");
        boolean savedAutoStub = prefs.getBoolean(KEY_AUTO_STUB, false);
        boolean savedTrace = prefs.getBoolean(KEY_TRACE_HLE, false);
        String savedLevel = prefs.getString(KEY_LOG_LEVEL, "info");

        new Thread(() -> {
            List<String[]> parsed = new ArrayList<>();
            try {
                String raw = NativeBridge.nativeDeviceModels();
                if (raw != null) {
                    for (String line : raw.split("\n")) {
                        String[] f = line.split("\t", -1);
                        if (f.length >= 8) {
                            parsed.add(f);
                        }
                    }
                }
            } catch (Throwable ignored) {
            }
            if (parsed.isEmpty()) {
                parsed.add(new String[]{"iphone15promax", "iPhone 15 Pro Max", "iPhone16,2",
                        "393", "852", "3", "1179", "2556"});
            }
            List<String[]> devicesCopy = parsed;
            main.post(() -> {
                devices.clear();
                devices.addAll(devicesCopy);
                List<String> names = new ArrayList<>();
                int selected = 0;
                for (int i = 0; i < devices.size(); i++) {
                    names.add(devices.get(i)[1]);
                    if (devices.get(i)[0].equals(savedDevice)) {
                        selected = i;
                    }
                }
                ArrayAdapter<String> adapter = new ArrayAdapter<>(
                        activity, android.R.layout.simple_spinner_item, names);
                adapter.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item);
                deviceSpinner.setAdapter(adapter);
                deviceSpinner.setSelection(selected);
                deviceSpinner.setOnItemSelectedListener(new AdapterView.OnItemSelectedListener() {
                    @Override
                    public void onItemSelected(AdapterView<?> parent, View view, int pos, long id) {
                        updateDeviceInfo(pos);
                    }

                    @Override
                    public void onNothingSelected(AdapterView<?> parent) {
                    }
                });
                updateDeviceInfo(selected);

                ArrayAdapter<String> logAdapter = new ArrayAdapter<>(
                        activity, android.R.layout.simple_spinner_item, LOG_LEVELS);
                logAdapter.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item);
                logSpinner.setAdapter(logAdapter);
                for (int i = 0; i < LOG_LEVELS.length; i++) {
                    if (LOG_LEVELS[i].equals(savedLevel)) {
                        logSpinner.setSelection(i);
                        break;
                    }
                }

                autoStubSwitch.setChecked(savedAutoStub);
                traceSwitch.setChecked(savedTrace);
            });
        }).start();
    }

    private void updateDeviceInfo(int pos) {
        if (pos < 0 || pos >= devices.size()) {
            deviceInfo.setText("");
            return;
        }
        String[] d = devices.get(pos);
        deviceInfo.setText(d[2] + "  ·  " + d[3] + "×" + d[4] + " pts @"
                + d[5] + "x  ·  native " + d[6] + "×" + d[7] + " px");
    }

    private void applyAndSave() {
        int pos = deviceSpinner.getSelectedItemPosition();
        String deviceId = (pos >= 0 && pos < devices.size()) ? devices.get(pos)[0] : "";
        String deviceName = (pos >= 0 && pos < devices.size()) ? devices.get(pos)[1] : "";
        boolean autoStub = autoStubSwitch.isChecked();
        boolean trace = traceSwitch.isChecked();
        int lvlPos = logSpinner.getSelectedItemPosition();
        String level = (lvlPos >= 0 && lvlPos < LOG_LEVELS.length) ? LOG_LEVELS[lvlPos] : "info";

        activity.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
                .putString(KEY_DEVICE, deviceId)
                .putBoolean(KEY_AUTO_STUB, autoStub)
                .putBoolean(KEY_TRACE_HLE, trace)
                .putString(KEY_LOG_LEVEL, level)
                .apply();

        statusText.setText("Applying…");
        new Thread(() -> {
            String result;
            try {
                result = NativeBridge.nativeApplySettings(deviceId, autoStub, trace, level);
            } catch (Throwable t) {
                result = null;
            }
            String msg = result != null && result.startsWith("OK")
                    ? "Applied: " + deviceName + " (log level " + level + ")"
                    : "Saved — native core did not confirm";
            main.post(() -> statusText.setText(msg));
        }).start();
    }

    /**
     * Push persisted settings into the native core. Called from
     * {@code MainActivity.onCreate} so the core matches the UI
     * from the first frame.
     */
    static void applyFromPrefs(Context ctx) {
        SharedPreferences prefs = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
        try {
            NativeBridge.nativeApplySettings(
                    prefs.getString(KEY_DEVICE, ""),
                    prefs.getBoolean(KEY_AUTO_STUB, false),
                    prefs.getBoolean(KEY_TRACE_HLE, false),
                    prefs.getString(KEY_LOG_LEVEL, "info"));
        } catch (Throwable ignored) {
            // Native lib unavailable (e.g. preview builds) — the
            // shell still renders; About explains the state.
        }
    }
}
