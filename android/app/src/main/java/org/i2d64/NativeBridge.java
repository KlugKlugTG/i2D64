package org.i2d64;

/**
 * JNI boundary to the Rust core (libi2d64_android.so, built from
 * crates/i2d64-android). Every method here has a matching
 * {@code Java_org_i2d64_NativeBridge_*} export in Rust.
 *
 * <p>Multi-record results are tab-separated lines; {@code key=value}
 * results are one pair per line. See the Rust side for the exact
 * field order.</p>
 */
public final class NativeBridge {

    static {
        System.loadLibrary("i2d64_android");
    }

    private NativeBridge() {
    }

    /** Configured device model's native screen width in pixels. */
    public static native int nativePing();

    /** Build + effective-device info as key=value lines. */
    public static native String nativeCoreInfo();

    /** All emulatable device models, tab-separated per line. */
    public static native String nativeDeviceModels();

    /**
     * Scan a directory tree for .app bundles and .ipa files.
     * Returns one tab-separated record per app (title, bundle id,
     * version, executable, arch badge, encrypted, swift, has icon,
     * icon w, icon h, source path, bundle rel path), preceded by a
     * {@code #errors=<n>} line.
     */
    public static native String nativeScanLibrary(String root);

    /**
     * App icon, Base64-encoded: u32 LE width, u32 LE height, then
     * RGBA pixels. Empty string when the app has no decodable icon.
     */
    public static native String nativeLoadIcon(String path);

    /** Full inspection report (key=value lines) for an app path. */
    public static native String nativeInspectApp(String path);

    /** Launch readiness checklist: LEVEL TAB message per line. */
    public static native String nativeLaunchCheck(String path);

    /** Buffered log lines + traced calls as plain text. */
    public static native String nativeGetLogs();

    /** Drop all buffered log lines and traced calls. */
    public static native void nativeClearLogs();

    /** Currently applied settings as key=value lines. */
    public static native String nativeCurrentSettings();

    /** Apply settings to the native core. Returns a summary line. */
    public static native String nativeApplySettings(
            String deviceId, boolean autoStub, boolean traceHle, String logLevel);
}
