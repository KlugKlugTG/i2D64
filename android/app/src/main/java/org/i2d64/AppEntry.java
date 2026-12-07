package org.i2d64;

import android.graphics.Bitmap;
import android.util.Base64;

import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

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
    final boolean hasArm64;
    final boolean encrypted;
    final boolean swift;
    final boolean isSwift;
    final boolean hasIcon;
    final int iconWidth;
    final int iconHeight;
    final String sourcePath;
    final String bundleRelPath;

    AppEntry(String title, String bundleId, String version, String executable,
             String archBadge, boolean encrypted, boolean swift, boolean hasIcon,
             int iconWidth, int iconHeight, String sourcePath, String bundleRelPath) {
        this.title = title != null ? title : "";
        this.bundleId = bundleId != null ? bundleId : "";
        this.version = version != null ? version : "";
        this.executable = executable != null ? executable : "";
        this.archBadge = archBadge != null ? archBadge : "";
        this.hasArm64 = this.archBadge.toLowerCase(Locale.US).contains("arm64");
        this.encrypted = encrypted;
        this.swift = swift;
        this.isSwift = swift;
        this.hasIcon = hasIcon;
        this.iconWidth = iconWidth;
        this.iconHeight = iconHeight;
        this.sourcePath = sourcePath != null ? sourcePath : "";
        this.bundleRelPath = bundleRelPath != null ? bundleRelPath : "";
    }

    static List<AppEntry> parseList(String raw) {
        List<AppEntry> out = new ArrayList<>();
        if (raw == null || raw.isEmpty()) {
            return out;
        }
        String[] lines = raw.split("\n");
        for (String line : lines) {
            if (line == null || line.trim().isEmpty()) continue;
            AppEntry e = fromScanLine(line);
            if (e != null) {
                out.add(e);
            }
        }
        return out;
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

    Bitmap decodeIcon() {
        if (!hasIcon || sourcePath.isEmpty()) {
            return null;
        }
        try {
            String b64 = NativeBridge.loadIcon(sourcePath);
            if (b64 == null || b64.isEmpty()) return null;
            byte[] raw = Base64.decode(b64, Base64.DEFAULT);
            if (raw == null || raw.length < 12) return null;
            int w = (raw[0] & 0xFF)
                    | ((raw[1] & 0xFF) << 8)
                    | ((raw[2] & 0xFF) << 16)
                    | ((raw[3] & 0xFF) << 24);
            int h = (raw[4] & 0xFF)
                    | ((raw[5] & 0xFF) << 8)
                    | ((raw[6] & 0xFF) << 16)
                    | ((raw[7] & 0xFF) << 24);
            if (w <= 0 || h <= 0 || w > 1024 || h > 1024) return null;
            int needed = 8 + w * h * 4;
            if (raw.length < needed) return null;
            int[] pixels = new int[w * h];
            int idx = 8;
            for (int i = 0; i < pixels.length; i++) {
                int r = raw[idx] & 0xFF;
                int g = raw[idx + 1] & 0xFF;
                int b = raw[idx + 2] & 0xFF;
                int a = raw[idx + 3] & 0xFF;
                pixels[i] = (a << 24) | (r << 16) | (g << 8) | b;
                idx += 4;
            }
            return Bitmap.createBitmap(pixels, w, h, Bitmap.Config.ARGB_8888);
        } catch (Throwable t) {
            return null;
        }
    }

    boolean isRunnableArch() {
        return hasArm64;
    }
}
