package org.i2d64;

import android.app.Activity;
import android.app.Dialog;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.graphics.Typeface;
import android.opengl.GLSurfaceView;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.Window;
import android.view.WindowManager;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

import java.io.File;
import java.util.Locale;

import javax.microedition.khronos.egl.EGLConfig;
import javax.microedition.khronos.opengles.GL10;

/**
 * Full-screen interactive emulation session activity.
 * Hosts a hardware-accelerated OpenGL ES 2.0 surface blitting the guest
 * framebuffer, multi-touch UIKit UITouch dispatch, and a compact HUD bar
 * with Pause, Logs, and Exit controls.
 */
public final class EmulatorActivity extends Activity {
    public static final String EXTRA_SOURCE_PATH = "source_path";
    public static final String EXTRA_TITLE = "title";
    public static final String EXTRA_BUNDLE_ID = "bundle_id";

    private GLSurfaceView glView;
    private TextView hudStats;
    private TextView pauseBtn;
    private boolean paused = false;
    private int guestWidth = 390;
    private int guestHeight = 844;
    private final Handler handler = new Handler(Looper.getMainLooper());

    private final Runnable statsTicker = new Runnable() {
        @Override
        public void run() {
            updateHud();
            handler.postDelayed(this, 250);
        }
    };

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        requestWindowFeature(Window.FEATURE_NO_TITLE);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        if (Build.VERSION.SDK_INT >= 21) {
            getWindow().setStatusBarColor(0xFF090B10);
            getWindow().setNavigationBarColor(0xFF090B10);
        }

        final String sourcePath = getIntent().getStringExtra(EXTRA_SOURCE_PATH);
        final String title = getIntent().getStringExtra(EXTRA_TITLE);

        FrameLayout root = new FrameLayout(this);
        root.setBackgroundColor(0xFF090B10);

        glView = new GLSurfaceView(this);
        glView.setEGLContextClientVersion(2);
        glView.setRenderer(new GLSurfaceView.Renderer() {
            @Override
            public void onSurfaceCreated(GL10 gl, EGLConfig config) {
                NativeBridge.glSurfaceCreated();
            }

            @Override
            public void onSurfaceChanged(GL10 gl, int width, int height) {
                NativeBridge.glSurfaceChanged(width, height);
            }

            @Override
            public void onDrawFrame(GL10 gl) {
                NativeBridge.glDrawFrame();
            }
        });
        glView.setRenderMode(GLSurfaceView.RENDERMODE_CONTINUOUSLY);
        glView.setOnTouchListener(new View.OnTouchListener() {
            @Override
            public boolean onTouch(View v, MotionEvent event) {
                dispatchTouchToGuest(v, event);
                return true;
            }
        });

        root.addView(glView, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT));

        // Top floating HUD bar
        final LinearLayout hud = new LinearLayout(this);
        hud.setOrientation(LinearLayout.HORIZONTAL);
        hud.setGravity(Gravity.CENTER_VERTICAL);
        hud.setBackground(Ui.roundRect(this, 0xD8111622, Ui.BORDER, 10, 1));
        int hp = Ui.dp(this, 10);
        int vp = Ui.dp(this, 6);
        hud.setPadding(hp, vp, hp, vp);

        TextView dot = new TextView(this);
        dot.setText("●");
        dot.setTextColor(Ui.SUCCESS);
        dot.setTextSize(11f);
        dot.setPadding(0, 0, Ui.dp(this, 6), 0);
        hud.addView(dot);

        TextView titleTv = new TextView(this);
        titleTv.setText(title != null && !title.isEmpty() ? title : "iOS Session");
        titleTv.setTextColor(Ui.TEXT_PRIMARY);
        titleTv.setTextSize(13f);
        titleTv.setTypeface(Typeface.DEFAULT_BOLD);
        titleTv.setPadding(0, 0, Ui.dp(this, 10), 0);
        hud.addView(titleTv);

        hudStats = new TextView(this);
        hudStats.setText("390x844 • 60.0 FPS • ARM64 NCE + HLE");
        hudStats.setTextColor(Ui.TEXT_SECONDARY);
        hudStats.setTextSize(11.5f);
        hudStats.setTypeface(Typeface.MONOSPACE);
        LinearLayout.LayoutParams slp = new LinearLayout.LayoutParams(
                0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f);
        hud.addView(hudStats, slp);

        TextView logsBtn = hudButton("Logs", new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                showLogsDialog();
            }
        });
        hud.addView(logsBtn);

        pauseBtn = hudButton("Pause", new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                paused = !paused;
                NativeBridge.setPaused(paused);
                pauseBtn.setText(paused ? "Resume" : "Pause");
            }
        });
        hud.addView(pauseBtn);

        TextView exitBtn = hudButton("Exit", new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                NativeBridge.stopGame();
                finish();
            }
        });
        hud.addView(exitBtn);

        FrameLayout.LayoutParams hlp = new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.WRAP_CONTENT,
                Gravity.TOP);
        int m = Ui.dp(this, 10);
        hlp.setMargins(m, m, m, m);
        root.addView(hud, hlp);

        // Bottom iOS Home Indicator pill (tap to toggle HUD visibility)
        View homeIndicator = new View(this);
        homeIndicator.setBackground(Ui.roundRect(this, 0x88E8ECF4, 0, 4, 0));
        FrameLayout.LayoutParams hilp = new FrameLayout.LayoutParams(
                Ui.dp(this, 134), Ui.dp(this, 5), Gravity.BOTTOM | Gravity.CENTER_HORIZONTAL);
        hilp.bottomMargin = Ui.dp(this, 8);
        homeIndicator.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                hud.setVisibility(hud.getVisibility() == View.VISIBLE ? View.GONE : View.VISIBLE);
            }
        });
        root.addView(homeIndicator, hilp);

        setContentView(root);

        if (sourcePath != null && !sourcePath.isEmpty()) {
            File extractDir = new File(getFilesDir(), "extracted");
            if (!extractDir.exists()) {
                //noinspection ResultOfMethodCallIgnored
                extractDir.mkdirs();
            }
            NativeBridge.startGame(sourcePath, extractDir.getAbsolutePath());
        }
    }

    private TextView hudButton(String label, View.OnClickListener onClick) {
        TextView tv = new TextView(this);
        tv.setText(label);
        tv.setTextColor(Ui.TEXT_PRIMARY);
        tv.setTextSize(12f);
        tv.setTypeface(Typeface.DEFAULT_BOLD);
        int hp = Ui.dp(this, 10);
        int vp = Ui.dp(this, 5);
        tv.setPadding(hp, vp, hp, vp);
        tv.setBackground(Ui.roundRect(this, Ui.BG_ELEVATED, Ui.BORDER, 7, 1));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT,
                LinearLayout.LayoutParams.WRAP_CONTENT);
        lp.leftMargin = Ui.dp(this, 6);
        tv.setLayoutParams(lp);
        tv.setOnClickListener(onClick);
        return tv;
    }

    private void showLogsDialog() {
        final Dialog d = new Dialog(this, android.R.style.Theme_Black_NoTitleBar);
        d.requestWindowFeature(Window.FEATURE_NO_TITLE);
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setBackgroundColor(Ui.BG_PRIMARY);
        int p = Ui.dp(this, 16);
        box.setPadding(p, p, p, p);

        LinearLayout bar = new LinearLayout(this);
        bar.setOrientation(LinearLayout.HORIZONTAL);
        bar.setGravity(Gravity.CENTER_VERTICAL);

        TextView close = Ui.button(this, "← Back to Game", false, new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                d.dismiss();
            }
        });
        bar.addView(close);

        final TextView logTv = Ui.mono(this, NativeBridge.getLogs());
        logTv.setTextIsSelectable(true);

        TextView copy = Ui.button(this, "Copy Logs", true, new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                ClipboardManager cm = (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
                if (cm != null) {
                    cm.setPrimaryClip(ClipData.newPlainText("i2d64-logs", logTv.getText()));
                    Toast.makeText(EmulatorActivity.this, "Logs copied", Toast.LENGTH_SHORT).show();
                }
            }
        });
        LinearLayout.LayoutParams clp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT,
                LinearLayout.LayoutParams.WRAP_CONTENT);
        clp.leftMargin = Ui.dp(this, 10);
        bar.addView(copy, clp);
        box.addView(bar);

        ScrollView sv = new ScrollView(this);
        sv.setFillViewport(true);
        sv.setBackground(Ui.roundRect(this, Ui.BG_SURFACE, Ui.BORDER, 10, 1));
        int sp = Ui.dp(this, 12);
        sv.setPadding(sp, sp, sp, sp);
        sv.addView(logTv);

        LinearLayout.LayoutParams slp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f);
        slp.topMargin = Ui.dp(this, 12);
        box.addView(sv, slp);

        d.setContentView(box);
        d.show();
    }

    private void dispatchTouchToGuest(View v, MotionEvent event) {
        int vw = Math.max(1, v.getWidth());
        int vh = Math.max(1, v.getHeight());
        int action = event.getActionMasked();
        int phase;
        switch (action) {
            case MotionEvent.ACTION_DOWN:
            case MotionEvent.ACTION_POINTER_DOWN:
                phase = 0;
                break;
            case MotionEvent.ACTION_MOVE:
                phase = 1;
                break;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_POINTER_UP:
                phase = 3;
                break;
            default:
                phase = 4;
                break;
        }
        int idx = event.getActionIndex();
        if (action == MotionEvent.ACTION_MOVE) {
            for (int i = 0; i < event.getPointerCount(); i++) {
                float gx = (event.getX(i) / vw) * guestWidth;
                float gy = (event.getY(i) / vh) * guestHeight;
                NativeBridge.sendTouch(phase, gx, gy, event.getPointerId(i));
            }
        } else {
            float gx = (event.getX(idx) / vw) * guestWidth;
            float gy = (event.getY(idx) / vh) * guestHeight;
            NativeBridge.sendTouch(phase, gx, gy, event.getPointerId(idx));
        }
    }

    private void updateHud() {
        String raw = NativeBridge.getSessionStats();
        if (raw == null || raw.isEmpty()) return;
        String[] cols = raw.split("\t");
        if (cols.length >= 9) {
            try {
                guestWidth = Integer.parseInt(cols[2]);
                guestHeight = Integer.parseInt(cols[3]);
            } catch (Throwable ignored) {}
            String fps = cols[5];
            String status = cols[8];
            hudStats.setText(String.format(Locale.US, "%sx%s • %s FPS • %s",
                    cols[2], cols[3], fps, status));
        }
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (glView != null) glView.onResume();
        handler.post(statsTicker);
    }

    @Override
    protected void onPause() {
        handler.removeCallbacks(statsTicker);
        if (glView != null) glView.onPause();
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        handler.removeCallbacks(statsTicker);
        NativeBridge.stopGame();
        super.onDestroy();
    }
}
