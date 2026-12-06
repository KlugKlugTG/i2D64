package org.i2d64;

/**
 * One app found by the library scan. Mirrors the tab-separated
 * record produced by {@code NativeBridge.nativeScanLibrary}:
 * title, bundle id, version, executable, arch badge, encrypted,
 * swift, has icon, icon w, icon h, source path, bundle rel path.
 */
final class AppEntry {

    final String title;
    final String bundleId;
    final String version;
    final String executable;
    final String archBadge;
    final boolean encrypted;
    final boolean swift;
    final boolean hasIcon;
    final int iconWidth;
    final int iconHeight;
    final String sourcePath;
    final String bundleRelPath;

    AppEntry(String title, String bundleId, String version, String executable,
             String archBadge, boolean encrypted, boolean swift, boolean hasIcon,
             int iconWidth, int iconHeight, String sourcePath, String bundleRelPath) {
        this.title = title;
        this.bundleId = bundleId;
        this.version = version;
        this.executable = executable;
        this.archBadge = archBadge;
        this.encrypted = encrypted;
        this.swift = swift;
        this.hasIcon = hasIcon;
        this.iconWidth = iconWidth;
        this.iconHeight = iconHeight;
        this.sourcePath = sourcePath;
        this.bundleRelPath = bundleRelPath;
    }

    /** Parse one scan record; returns null for malformed lines. */
    static AppEntry fromScanLine(String line) {
        String[] f = line.split("\t", -1);
        if (f.length < 12) {
            return null;
        }
        try {
            return new AppEntry(
                    f[0], f[1], f[2], f[3], f[4],
                    "1".equals(f[5]), "1".equals(f[6]), "1".equals(f[7]),
                    Integer.parseInt(f[8]), Integer.parseInt(f[9]),
                    f[10], f[11]);
        } catch (NumberFormatException e) {
            return null;
        }
    }

    boolean isRunnableArch() {
        return archBadge.contains("arm64");
    }
}
