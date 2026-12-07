package org.i2d64;

import android.app.Activity;
import android.content.pm.ActivityInfo;
import android.opengl.GLSurfaceView;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.Window;
import android.view.WindowManager;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import java.io.File;

import javax.microedition.khronos.egl.EGLConfig;
import javax.microedition.khronos.opengles.GL10;

/**
 * Full-screen hardware-accelerated iOS emulation activity.
 *
 * <p>Hosts a 60 FPS OpenGL ES 2.0 {@link GLSurfaceView} backed by the native
 * Metal-to-Vulkan / UIKit framebuffer blitter, multi-touch coordinate mapping,
 * a collapsible telemetry HUD, an optional virtual gamepad overlay, and an
 * in-game live log drawer.</p>
 */
public final class EmulatorActivity extends Activity {

    public static final String EXTRA_PATH = "path";
    public static final String EXTRA_TITLE = "title";

    private GLSurfaceView glView;
    private TextView hudStatsText;
    private TextView pauseBtn;
    private View controlsOverlay;
    private View logDrawer;
    private TextView logDrawerText;

    private final Handler uiHandler = new Handler(Looper.getMainLooper());
    private boolean paused = false;
    private boolean controlsVisible = false;
    private boolean logsVisible = false;
    private boolean landscape = false;
    private int viewWidth = 1080;
    private int viewHeight = 1920;
    private int guestWidth = 393;
    private int guestHeight = 852;

    private final Runnable statsTicker = new Runnable() {
        @Override
        public void run() {
            if (isFinishing()) {
                return;
            }
            updateHud();
            uiHandler.postDelayed(this, 350);
        }
    };

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        requestWindowFeature(Window.FEATURE_NO_TITLE);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);

        SettingsScreen.applyFromPrefs(this);

        String path = getIntent().getStringExtra(EXTRA_PATH);
        String title = getIntent().getStringExtra(EXTRA_TITLE);
        if (title == null || title.isEmpty()) {
            title = "iOS Game";
        }

        FrameLayout root = new FrameLayout(this);
        root.setBackgroundColor(0xFF05070A);

        // 1. OpenGL ES 2.0 Surface
        glView = new GLSurfaceView(this);
        glView.setEGLContextClientVersion(2);
        glView.setRenderer(new GLSurfaceView.Renderer() {
            @Override
            public void onSurfaceCreated(GL10 gl, EGLConfig config) {
                NativeBridge.nativeGlSurfaceCreated();
            }

            @Override
            public void onSurfaceChanged(GL10 gl, int width, int height) {
                viewWidth = Math.max(1, width);
                viewHeight = Math.max(1, height);
            }

            @Override
            public void onDrawFrame(GL10 gl) {
                NativeBridge.nativeGlRenderFrame(viewWidth, viewHeight);
            }
        });
        glView.setRenderMode(GLSurfaceView.RENDERMODE_CONTINUOUSLY);
        glView.setOnTouchListener((v, ev) -> {
            forwardTouchEvent(ev);
            return true;
        });
        root.addView(glView, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT));

        // 2. Virtual Gamepad Overlay (hidden by default, toggleable from HUD)
        controlsOverlay = buildVirtualControls();
        controlsOverlay.setVisibility(View.GONE);
        root.addView(controlsOverlay, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT));

        // 3. Live Log Drawer Overlay
        logDrawer = buildLogDrawer();
        logDrawer.setVisibility(View.GONE);
        FrameLayout.LayoutParams drawerLp = new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                Ui.dp(this, 280),
                Gravity.BOTTOM);
        drawerLp.setMargins(Ui.dp(this, 12), Ui.dp(this, 12), Ui.dp(this, 12), Ui.dp(this, 12));
        root.addView(logDrawer, drawerLp);

        // 4. Top Floating HUD Bar
        LinearLayout hudBar = buildHudBar(title);
        FrameLayout.LayoutParams hudLp = new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.WRAP_CONTENT,
                Gravity.TOP);
        hudLp.setMargins(Ui.dp(this, 10), Ui.dp(this, 10), Ui.dp(this, 10), 0);
        root.addView(hudBar, hudLp);

        setContentView(root);

        if (path != null && !path.isEmpty()) {
            File extractDir = new File(getFilesDir(), "containers");
            if (!extractDir.exists()) {
                //noinspection ResultOfMethodCallIgnored
                extractDir.mkdirs();
            }
            NativeBridge.nativeStartGame(path, extractDir.getAbsolutePath());
        }
        uiHandler.post(statsTicker);
    }

    private LinearLayout buildHudBar(String gameTitle) {
        LinearLayout bar = new LinearLayout(this);
        bar.setOrientation(LinearLayout.VERTICAL);
        bar.setBackground(Ui.roundedBox(this, 0xD8111620, Ui.BORDER, 12));
        int p = Ui.dp(this, 10);
        bar.setPadding(p, Ui.dp(this, 8), p, Ui.dp(this, 8));

        LinearLayout topRow = new LinearLayout(this);
        topRow.setOrientation(LinearLayout.HORIZONTAL);
        topRow.setGravity(Gravity.CENTER_VERTICAL);

        TextView titleTv = Ui.title(this, gameTitle, 13);
        titleTv.setLayoutParams(new LinearLayout.LayoutParams(
                0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f));
        topRow.addView(titleTv);

        pauseBtn = hudButton("PAUSE", v -> {
            paused = !paused;
            NativeBridge.nativeSetPaused(paused);
            pauseBtn.setText(paused ? "RESUME" : "PAUSE");
        });
        topRow.addView(pauseBtn);

        TextView padBtn = hudButton("PAD", v -> {
            controlsVisible = !controlsVisible;
            controlsOverlay.setVisibility(controlsVisible ? View.VISIBLE : View.GONE);
        });
        topRow.addView(padBtn);

        TextView rotBtn = hudButton("ROTATE", v -> {
            landscape = !landscape;
            setRequestedOrientation(landscape
                    ? ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                    : ActivityInfo.SCREEN_ORIENTATION_PORTRAIT);
        });
        topRow.addView(rotBtn);

        TextView logBtn = hudButton("LOGS", v -> {
            logsVisible = !logsVisible;
            logDrawer.setVisibility(logsVisible ? View.VISIBLE : View.GONE);
            if (logsVisible) {
                logDrawerText.setText(NativeBridge.nativeGetLogs());
            }
        });
        topRow.addView(logBtn);

        TextView exitBtn = hudButton("EXIT", v -> {
            NativeBridge.nativeStopGame();
            finish();
        });
        exitBtn.setTextColor(Ui.FAIL);
        topRow.addView(exitBtn);

        hudStatsText = Ui.mono(this, "METAL -> VULKAN  |  60.0 FPS  |  393x852", 11);
        hudStatsText.setTextColor(Ui.TEXT_SUB);
        hudStatsText.setPadding(0, Ui.dp(this, 4), 0, 0);

        bar.addView(topRow);
        bar.addView(hudStatsText);
        return bar;
    }

    private TextView hudButton(String text, View.OnClickListener onClick) {
        TextView tv = new TextView(this);
        tv.setText(text);
        tv.setTextColor(Ui.TEXT);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 10);
        tv.setTypeface(android.graphics.Typeface.DEFAULT_BOLD);
        tv.setBackground(Ui.roundedBox(this, Ui.CARD_ALT, Ui.BORDER, 7));
        tv.setPadding(Ui.dp(this, 9), Ui.dp(this, 5), Ui.dp(this, 9), Ui.dp(this, 5));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT,
                LinearLayout.LayoutParams.WRAP_CONTENT);
        lp.leftMargin = Ui.dp(this, 5);
        tv.setLayoutParams(lp);
        tv.setOnClickListener(onClick);
        return tv;
    }

    private View buildVirtualControls() {
        FrameLayout padRoot = new FrameLayout(this);

        // Left D-Pad cluster
        LinearLayout dpad = new LinearLayout(this);
        dpad.setOrientation(LinearLayout.VERTICAL);
        dpad.setGravity(Gravity.CENTER);

        dpad.addView(virtualPadButton("U", 0.22f, 0.72f));
        LinearLayout mid = new LinearLayout(this);
        mid.setOrientation(LinearLayout.HORIZONTAL);
        mid.addView(virtualPadButton("L", 0.12f, 0.80f));
        View spacer = new View(this);
        spacer.setLayoutParams(new LinearLayout.LayoutParams(Ui.dp(this, 36), Ui.dp(this, 36)));
        mid.addView(spacer);
        mid.addView(virtualPadButton("R", 0.32f, 0.80f));
        dpad.addView(mid);
        dpad.addView(virtualPadButton("D", 0.22f, 0.88f));

        FrameLayout.LayoutParams leftLp = new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.WRAP_CONTENT,
                FrameLayout.LayoutParams.WRAP_CONTENT,
                Gravity.BOTTOM | Gravity.START);
        leftLp.setMargins(Ui.dp(this, 20), 0, 0, Ui.dp(this, 28));
        padRoot.addView(dpad, leftLp);

        // Right Action Buttons (Y / X / B / A)
        LinearLayout actions = new LinearLayout(this);
        actions.setOrientation(LinearLayout.VERTICAL);
        actions.setGravity(Gravity.CENTER);

        actions.addView(virtualPadButton("Y", 0.78f, 0.72f));
        LinearLayout amid = new LinearLayout(this);
        amid.setOrientation(LinearLayout.HORIZONTAL);
        amid.addView(virtualPadButton("X", 0.68f, 0.80f));
        View aspacer = new View(this);
        aspacer.setLayoutParams(new LinearLayout.LayoutParams(Ui.dp(this, 36), Ui.dp(this, 36)));
        amid.addView(aspacer);
        amid.addView(virtualPadButton("B", 0.88f, 0.80f));
        actions.addView(amid);
        actions.addView(virtualPadButton("A", 0.78f, 0.88f));

        FrameLayout.LayoutParams rightLp = new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.WRAP_CONTENT,
                FrameLayout.LayoutParams.WRAP_CONTENT,
                Gravity.BOTTOM | Gravity.END);
        rightLp.setMargins(0, 0, Ui.dp(this, 20), Ui.dp(this, 28));
        padRoot.addView(actions, rightLp);

        return padRoot;
    }

    private TextView virtualPadButton(String label, final float normX, final float normY) {
        TextView b = new TextView(this);
        b.setText(label);
        b.setTextColor(0xDDFFFFFF);
        b.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        b.setTypeface(android.graphics.Typeface.DEFAULT_BOLD);
        b.setGravity(Gravity.CENTER);
        b.setBackground(Ui.roundedBox(this, 0x661C2434, 0x99FF5500, 24));
        int sz = Ui.dp(this, 48);
        b.setLayoutParams(new LinearLayout.LayoutParams(sz, sz));
        b.setOnTouchListener((v, ev) -> {
            float gx = normX * guestWidth;
            float gy = normY * guestHeight;
            int action = ev.getActionMasked();
            if (action == MotionEvent.ACTION_DOWN) {
                NativeBridge.nativeSendTouch(0, gx, gy, 9);
            } else if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
                NativeBridge.nativeSendTouch(2, gx, gy, 9);
            }
            return true;
        });
        return b;
    }

    private View buildLogDrawer() {
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setBackground(Ui.roundedBox(this, 0xEE0D121B, Ui.BORDER, 12));
        int p = Ui.dp(this, 10);
        box.setPadding(p, p, p, p);

        TextView hdr = Ui.sectionHeader(this, "Runtime Telemetry & HLE Log");
        hdr.setPadding(0, 0, 0, Ui.dp(this, 4));
        box.addView(hdr);

        ScrollView sv = new ScrollView(this);
        logDrawerText = Ui.mono(this, "", 11);
        sv.addView(logDrawerText);
        box.addView(sv, new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.MATCH_PARENT));
        return box;
    }

    private void forwardTouchEvent(MotionEvent ev) {
        int masked = ev.getActionMasked();
        int phase;
        switch (masked) {
            case MotionEvent.ACTION_DOWN:
            case MotionEvent.ACTION_POINTER_DOWN:
                phase = 0;
                break;
            case MotionEvent.ACTION_MOVE:
                phase = 1;
                break;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_POINTER_UP:
                phase = 2;
                break;
            default:
                phase = 3;
                break;
        }
        int idx = ev.getActionIndex();
        int pid = ev.getPointerId(idx);
        float vx = ev.getX(idx);
        float vy = ev.getY(idx);
        float gx = (vx / Math.max(1f, viewWidth)) * guestWidth;
        float gy = (vy / Math.max(1f, viewHeight)) * guestHeight;
        NativeBridge.nativeSendTouch(phase, gx, gy, pid);
    }

    private void updateHud() {
        String raw = NativeBridge.nativeGetSessionStats();
        if (raw == null || raw.isEmpty()) {
            return;
        }
        String[] f = raw.split("\t", -1);
        if (f.length >= 9) {
            try {
                guestWidth = Integer.parseInt(f[2]);
                guestHeight = Integer.parseInt(f[3]);
            } catch (NumberFormatException ignored) {
            }
            String frame = f[4];
            String fps = f[5];
            String draws = f[6];
            String backend = f[7];
            String status = f[8];
            hudStatsText.setText(backend + "  |  " + fps + " FPS  |  F:" + frame
                    + "  D:" + draws + "  |  " + status);
        }
        if (logsVisible) {
            logDrawerText.setText(NativeBridge.nativeGetLogs());
        }
    }

    @Override
    protected void onPause() {
        super.onPause();
        if (glView != null) {
            glView.onPause();
        }
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (glView != null) {
            glView.onResume();
        }
    }

    @Override
    protected void onDestroy() {
        uiHandler.removeCallbacks(statsTicker);
        NativeBridge.nativeStopGame();
        super.onDestroy();
    }
}
