package org.i2d64;

import android.app.Activity;
import android.content.Context;
import android.content.SharedPreferences;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.AdapterView;
import android.widget.ArrayAdapter;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.Spinner;
import android.widget.Switch;
import android.widget.TextView;
import android.widget.Toast;

import java.util.ArrayList;
import java.util.List;

/**
 * Emulator configuration screen: target iOS device hardware profile,
 * HLE auto-stub and call tracing switches, and log verbosity.
 */
final class SettingsScreen extends LinearLayout {

    private static final String PREFS = "i2d64_settings";
    private static final String KEY_DEVICE = "device_id";
    private static final String KEY_AUTO_STUB = "auto_stub";
    private static final String KEY_TRACE_HLE = "trace_hle";
    private static final String KEY_LOG_LEVEL = "log_level";

    private static final String DEFAULT_DEVICE = "iphone15promax";
    private static final String DEFAULT_LOG_LEVEL = "info";
    private static final String[] LOG_LEVELS = {"error", "warn", "info", "debug", "trace"};

    static final class DeviceOption {
        final String id;
        final String name;
        final String machine;
        final String points;
        final String pixels;

        DeviceOption(String id, String name, String machine, String points, String pixels) {
            this.id = id;
            this.name = name;
            this.machine = machine;
            this.points = points;
            this.pixels = pixels;
        }
    }

    private final Activity activity;
    private final List<DeviceOption> devices = new ArrayList<>();

    private Spinner deviceSpinner;
    private TextView deviceSummary;
    private Switch autoStubSwitch;
    private Switch traceHleSwitch;
    private Spinner logLevelSpinner;
    private TextView statusBanner;

    SettingsScreen(Activity activity) {
        super(activity);
        this.activity = activity;
        setOrientation(VERTICAL);
        setBackgroundColor(Ui.BG);

        loadDeviceOptions();

        ScrollView scroll = new ScrollView(activity);
        scroll.setFillViewport(true);
        addView(scroll, new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT));

        LinearLayout body = new LinearLayout(activity);
        body.setOrientation(VERTICAL);
        int pad = Ui.dp(activity, 14);
        body.setPadding(pad, Ui.dp(activity, 10), pad, pad);
        scroll.addView(body, new LayoutParams(
                LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT));

        body.addView(Ui.sectionHeader(activity, "Emulated iOS Hardware Profile"));
        LinearLayout deviceCard = Ui.card(activity);
        deviceCard.addView(Ui.title(activity, "Target Device Model", 15));
        TextView devDesc = Ui.body(activity,
                "Configures UIScreen bounds, retina scale factor, and sysctl hw.machine.");
        devDesc.setPadding(0, Ui.dp(activity, 4), 0, Ui.dp(activity, 10));
        deviceCard.addView(devDesc);

        String[] names = new String[devices.size()];
        for (int i = 0; i < devices.size(); i++) {
            names[i] = devices.get(i).name + "  (" + devices.get(i).pixels + ")";
        }
        deviceSpinner = styledSpinner(names);
        deviceCard.addView(deviceSpinner, new LayoutParams(
                LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT));

        deviceSummary = Ui.mono(activity, "", 12);
        deviceSummary.setTextColor(Ui.TEXT_SUB);
        deviceSummary.setPadding(0, Ui.dp(activity, 8), 0, 0);
        deviceCard.addView(deviceSummary);

        deviceSpinner.setOnItemSelectedListener(new AdapterView.OnItemSelectedListener() {
            @Override
            public void onItemSelected(AdapterView<?> parent, View view, int pos, long id) {
                if (pos >= 0 && pos < devices.size()) {
                    DeviceOption d = devices.get(pos);
                    deviceSummary.setText(d.machine + "  |  " + d.points + " pts  |  " + d.pixels + " px");
                }
            }

            @Override
            public void onNothingSelected(AdapterView<?> parent) {
            }
        });
        body.addView(deviceCard);

        // HLE & Compatibility
        body.addView(Ui.sectionHeader(activity, "HLE Execution & Compatibility"));
        LinearLayout hleCard = Ui.card(activity);

        autoStubSwitch = addSwitchRow(hleCard,
                "Auto-stub Unimplemented Symbols",
                "Recommended for 64-bit games: returns 0 for unimplemented optional symbols and logs each hit instead of halting.");
        hleCard.addView(Ui.divider(activity));
        traceHleSwitch = addSwitchRow(hleCard,
                "Trace Guest HLE Calls",
                "Records every guest-to-host HLE function call into the ring buffer in the Logs tab.");
        body.addView(hleCard);

        // Logging
        body.addView(Ui.sectionHeader(activity, "Diagnostics Verbosity"));
        LinearLayout logCard = Ui.card(activity);
        logCard.addView(Ui.title(activity, "Minimum Log Level", 15));
        TextView logDesc = Ui.body(activity, "Controls detail written to the runtime log buffer.");
        logDesc.setPadding(0, Ui.dp(activity, 4), 0, Ui.dp(activity, 10));
        logCard.addView(logDesc);
        logLevelSpinner = styledSpinner(LOG_LEVELS);
        logCard.addView(logLevelSpinner, new LayoutParams(
                LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT));
        body.addView(logCard);

        // Save / Reset buttons
        LinearLayout btnRow = new LinearLayout(activity);
        btnRow.setOrientation(HORIZONTAL);
        LayoutParams brLp = new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT);
        brLp.topMargin = Ui.dp(activity, 14);
        btnRow.setLayoutParams(brLp);

        TextView saveBtn = Ui.primaryButton(activity, "SAVE & APPLY");
        saveBtn.setOnClickListener(v -> saveAndApply());
        LayoutParams s1 = new LayoutParams(0, LayoutParams.WRAP_CONTENT, 1.2f);
        s1.rightMargin = Ui.dp(activity, 6);
        btnRow.addView(saveBtn, s1);

        TextView resetBtn = Ui.secondaryButton(activity, "RESET DEFAULTS");
        resetBtn.setOnClickListener(v -> resetDefaults());
        LayoutParams s2 = new LayoutParams(0, LayoutParams.WRAP_CONTENT, 0.8f);
        s2.leftMargin = Ui.dp(activity, 6);
        btnRow.addView(resetBtn, s2);
        body.addView(btnRow);

        statusBanner = Ui.mono(activity, "", 11);
        statusBanner.setTextColor(Ui.OK);
        statusBanner.setPadding(Ui.dp(activity, 2), Ui.dp(activity, 10), Ui.dp(activity, 2), 0);
        body.addView(statusBanner);

        loadControlsFromPrefs();
    }

    private Switch addSwitchRow(LinearLayout parent, String title, String subtitle) {
        LinearLayout row = new LinearLayout(activity);
        row.setOrientation(HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);

        LinearLayout textCol = new LinearLayout(activity);
        textCol.setOrientation(VERTICAL);
        textCol.setLayoutParams(new LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f));
        textCol.addView(Ui.title(activity, title, 14));
        TextView sub = Ui.body(activity, subtitle);
        sub.setPadding(0, Ui.dp(activity, 3), Ui.dp(activity, 8), 0);
        textCol.addView(sub);
        row.addView(textCol);

        Switch sw = new Switch(activity);
        row.addView(sw);
        parent.addView(row);
        return sw;
    }

    private Spinner styledSpinner(String[] items) {
        Spinner s = new Spinner(activity);
        s.setBackground(Ui.roundedBox(activity, Ui.CARD_ALT, Ui.BORDER, 10));
        int p = Ui.dp(activity, 10);
        s.setPadding(p, p, p, p);
        ArrayAdapter<String> adapter = new ArrayAdapter<String>(
                activity, android.R.layout.simple_spinner_item, items) {
            @Override
            public View getView(int position, View convertView, ViewGroup parent) {
                View v = super.getView(position, convertView, parent);
                if (v instanceof TextView) {
                    ((TextView) v).setTextColor(Ui.TEXT);
                    ((TextView) v).setTextSize(14);
                }
                return v;
            }

            @Override
            public View getDropDownView(int position, View convertView, ViewGroup parent) {
                View v = super.getDropDownView(position, convertView, parent);
                v.setBackgroundColor(Ui.CARD_ALT);
                if (v instanceof TextView) {
                    TextView tv = (TextView) v;
                    tv.setTextColor(Ui.TEXT);
                    int dp = Ui.dp(activity, 12);
                    tv.setPadding(dp, dp, dp, dp);
                }
                return v;
            }
        };
        adapter.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item);
        s.setAdapter(adapter);
        return s;
    }

    private void loadDeviceOptions() {
        devices.clear();
        String raw = NativeBridge.isLoaded() ? NativeBridge.nativeDeviceModels() : null;
        if (raw != null) {
            for (String line : raw.split("\n")) {
                if (line.isEmpty()) {
                    continue;
                }
                String[] f = line.split("\t", -1);
                if (f.length >= 8) {
                    devices.add(new DeviceOption(
                            f[0], f[1], f[2],
                            f[3] + "x" + f[4] + " @" + f[5] + "x",
                            f[6] + "x" + f[7]));
                }
            }
        }
        if (devices.isEmpty()) {
            devices.add(new DeviceOption(DEFAULT_DEVICE, "iPhone 15 Pro Max",
                    "iPhone16,2", "430x932 @3x", "1290x2796"));
        }
    }

    private void loadControlsFromPrefs() {
        SharedPreferences sp = activity.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
        String devId = sp.getString(KEY_DEVICE, DEFAULT_DEVICE);
        boolean autoStub = sp.getBoolean(KEY_AUTO_STUB, true);
        boolean traceHle = sp.getBoolean(KEY_TRACE_HLE, false);
        String level = sp.getString(KEY_LOG_LEVEL, DEFAULT_LOG_LEVEL);

        int devIdx = 0;
        for (int i = 0; i < devices.size(); i++) {
            if (devices.get(i).id.equals(devId)) {
                devIdx = i;
                break;
            }
        }
        deviceSpinner.setSelection(devIdx);
        autoStubSwitch.setChecked(autoStub);
        traceHleSwitch.setChecked(traceHle);

        int lvlIdx = 2;
        for (int i = 0; i < LOG_LEVELS.length; i++) {
            if (LOG_LEVELS[i].equalsIgnoreCase(level)) {
                lvlIdx = i;
                break;
            }
        }
        logLevelSpinner.setSelection(lvlIdx);
    }

    private void saveAndApply() {
        int devIdx = deviceSpinner.getSelectedItemPosition();
        String devId = (devIdx >= 0 && devIdx < devices.size())
                ? devices.get(devIdx).id : DEFAULT_DEVICE;
        boolean autoStub = autoStubSwitch.isChecked();
        boolean traceHle = traceHleSwitch.isChecked();
        int lvlIdx = logLevelSpinner.getSelectedItemPosition();
        String level = (lvlIdx >= 0 && lvlIdx < LOG_LEVELS.length)
                ? LOG_LEVELS[lvlIdx] : DEFAULT_LOG_LEVEL;

        activity.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
                .edit()
                .putString(KEY_DEVICE, devId)
                .putBoolean(KEY_AUTO_STUB, autoStub)
                .putBoolean(KEY_TRACE_HLE, traceHle)
                .putString(KEY_LOG_LEVEL, level)
                .apply();

        String res = NativeBridge.isLoaded() ? NativeBridge.nativeApplySettings(devId, autoStub, traceHle, level) : devId;
        statusBanner.setText("Applied: " + (res != null ? res.replace('\t', ' ') : devId));
        Toast.makeText(activity, "Settings applied", Toast.LENGTH_SHORT).show();
    }

    private void resetDefaults() {
        activity.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().clear().apply();
        loadControlsFromPrefs();
        saveAndApply();
    }

    static void applyFromPrefs(Context ctx) {
        SharedPreferences sp = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
        String devId = sp.getString(KEY_DEVICE, DEFAULT_DEVICE);
        boolean autoStub = sp.getBoolean(KEY_AUTO_STUB, true);
        boolean traceHle = sp.getBoolean(KEY_TRACE_HLE, false);
        String level = sp.getString(KEY_LOG_LEVEL, DEFAULT_LOG_LEVEL);
        if (NativeBridge.isLoaded()) {
            NativeBridge.nativeApplySettings(devId, autoStub, traceHle, level);
        }
    }
}
