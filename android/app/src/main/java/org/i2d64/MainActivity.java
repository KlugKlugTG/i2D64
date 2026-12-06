package org.i2d64;

import android.app.Activity;
import android.os.Bundle;
import android.widget.TextView;

/**
 * Thin Android shell for i2D64. The real emulator core is Rust
 * (libi2d64_android.so, built from crates/i2d64-android); this
 * activity only proves the JNI boundary works by asking the
 * native side for the configured device model's screen width.
 */
public class MainActivity extends Activity {

    static {
        System.loadLibrary("i2d64_android");
    }

    /** Returns the emulated device's native screen width in pixels. */
    private static native int nativePing();

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        int width = nativePing();
        TextView text = new TextView(this);
        text.setTextSize(18);
        text.setText("i2D64 native core loaded (device width: " + width + " px)");
        setContentView(text);
    }
}
