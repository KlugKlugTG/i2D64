package org.i2d64;

/**
 * JNI boundary to the Rust core (libi2d64_android.so).
 */
public final class NativeBridge {

    static {
        System.loadLibrary("i2d64_android");
    }

    private NativeBridge() {
    }

    public static native int nativePing();

    public static native String nativeCoreInfo();

    public static native String nativeDeviceModels();

    public static native String nativeScanLibrary(String root);

    public static native String nativeLoadIcon(String path);

    public static native String nativeInspectApp(String path);

    public static native String nativeLaunchCheck(String path);

    public static native String nativeGetLogs();

    public static native void nativeClearLogs();

    public static native String nativeCurrentSettings();

    public static native String nativeApplySettings(
            String deviceId, boolean autoStub, boolean traceHle, String logLevel);

    public static native String nativeStartGame(String path, String extractRoot);

    public static native void nativeStopGame();

    public static native void nativeSetPaused(boolean paused);

    public static native void nativeSendTouch(int phase, float x, float y, int pointerId);

    public static native String nativeGetSessionStats();

    public static native void nativeGlSurfaceCreated();

    public static native void nativeGlRenderFrame(int viewWidth, int viewHeight);
}
