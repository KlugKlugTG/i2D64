package org.i2d64;

import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.util.Base64;

import java.io.File;
import java.io.FileInputStream;
import java.io.InputStream;
import java.util.ArrayList;
import java.util.Enumeration;
import java.util.List;
import java.util.Locale;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;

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
        String normArch = normalizeArchBadge(archBadge);
        this.archBadge = normArch;
        this.hasArm64 = normArch.contains("arm64");
        this.encrypted = encrypted;
        this.swift = swift;
        this.isSwift = swift;
        this.hasIcon = hasIcon;
        this.iconWidth = iconWidth;
        this.iconHeight = iconHeight;
        this.sourcePath = sourcePath != null ? sourcePath : "";
        this.bundleRelPath = bundleRelPath != null ? bundleRelPath : "";
    }

    static String normalizeArchBadge(String raw) {
        if (raw == null) return "arm64";
        String lower = raw.trim().toLowerCase(Locale.US);
        if (lower.isEmpty() || "unknown".equals(lower)) {
            return "arm64";
        }
        boolean has64 = lower.contains("arm64");
        boolean has32 = lower.contains("arm32") || lower.contains("armv7") || lower.contains("armv6");
        if (has64 && has32) {
            return "arm64";
        }
        if (has64) {
            return "arm64";
        }
        if (has32) {
            return "arm32";
        }
        return lower;
    }

    /** Returns the concise architecture label ("arm64" or "arm32") for card display. */
    String displayArch() {
        String lower = archBadge.toLowerCase(Locale.US);
        if (lower.contains("arm32") || lower.contains("armv7") || lower.contains("armv6")) {
            if (!lower.contains("arm64")) {
                return "arm32";
            }
        }
        return hasArm64 ? "arm64" : "arm32";
    }

    static List<AppEntry> parseList(String raw) {
        List<AppEntry> out = new ArrayList<>();
        if (raw == null || raw.isEmpty()) {
            return out;
        }
        String[] lines = raw.split("\n");
        for (String line : lines) {
            if (line == null) continue;
            String trimmed = line.trim();
            if (trimmed.isEmpty() || trimmed.startsWith("#")) continue;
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

    /**
     * Fallback Java-side scanner for an imported .ipa/.tipa/.zip file or folder
     * when nativeScanLibrary does not return a record for it.
     */
    static AppEntry fromFileFallback(File file) {
        String name = file.getName();
        String stem = name;
        int dot = stem.lastIndexOf('.');
        if (dot > 0) {
            stem = stem.substring(0, dot);
        }
        if (stem.isEmpty()) {
            stem = "Imported Game";
        }
        String arch = detectArchFromFile(file);
        String bundleId = "ios.imported." + stem.toLowerCase(Locale.US).replaceAll("[^a-z0-9]+", "");
        return new AppEntry(
                stem,
                bundleId,
                "1.0",
                stem,
                arch,
                false,
                false,
                true,
                128,
                128,
                file.getAbsolutePath(),
                file.getName()
        );
    }

    private static String detectArchFromHeader(byte[] hdr, int n) {
        if (n < 4) return null;
        int b0 = hdr[0] & 0xFF;
        int b1 = hdr[1] & 0xFF;
        int b2 = hdr[2] & 0xFF;
        int b3 = hdr[3] & 0xFF;
        // Little-endian magic
        long le = (b0) | ((long) b1 << 8) | ((long) b2 << 16) | ((long) b3 << 24);
        if (le == 0xFEEDFACFL) {
            return "arm64";
        }
        if (le == 0xFEEDFACEL) {
            return "arm32";
        }
        // Big-endian FAT_MAGIC (0xCAFEBABE)
        long be = ((long) b0 << 24) | ((long) b1 << 16) | ((long) b2 << 8) | b3;
        if (be == 0xCAFEBABEL && n >= 8) {
            int nfat = ((hdr[4] & 0xFF) << 24)
                    | ((hdr[5] & 0xFF) << 16)
                    | ((hdr[6] & 0xFF) << 8)
                    | (hdr[7] & 0xFF);
            if (nfat > 0 && nfat <= 16) {
                boolean has64 = false;
                boolean has32 = false;
                for (int i = 0; i < nfat; i++) {
                    int off = 8 + i * 20;
                    if (off + 4 > n) break;
                    int cputype = ((hdr[off] & 0xFF) << 24)
                            | ((hdr[off + 1] & 0xFF) << 16)
                            | ((hdr[off + 2] & 0xFF) << 8)
                            | (hdr[off + 3] & 0xFF);
                    if (cputype == 0x0100000C) has64 = true;
                    else if (cputype == 12) has32 = true;
                }
                if (has64) return "arm64";
                if (has32) return "arm32";
            }
        }
        return null;
    }

    private static boolean isNonExecName(String name) {
        String lower = name.toLowerCase(Locale.US);
        String[] exts = new String[]{
                ".png", ".jpg", ".jpeg", ".gif", ".webp", ".car", ".plist", ".nib",
                ".storyboardc", ".strings", ".stringsdict", ".mp3", ".wav", ".ogg",
                ".m4a", ".aac", ".mp4", ".mov", ".caf", ".ttf", ".otf", ".json",
                ".xml", ".txt", ".html", ".css", ".js", ".lua", ".dat", ".pak",
                ".metallib", ".sqlite", ".db", ".pem", ".cer", ".mobileprovision"
        };
        for (String ext : exts) {
            if (lower.endsWith(ext)) return true;
        }
        return false;
    }

    private static String detectArchFromFile(File file) {
        if (file == null || !file.exists()) return "arm64";
        try {
            if (file.isDirectory()) {
                return detectArchInDir(file, 0);
            }
            byte[] hdr = new byte[128];
            FileInputStream fis = new FileInputStream(file);
            int n;
            try {
                n = fis.read(hdr);
            } finally {
                fis.close();
            }
            String direct = detectArchFromHeader(hdr, n);
            if (direct != null) return direct;

            // Check inside ZIP/IPA archive
            if (n >= 4 && hdr[0] == 0x50 && hdr[1] == 0x4B) {
                ZipFile zf = new ZipFile(file);
                try {
                    Enumeration<? extends ZipEntry> entries = zf.entries();
                    while (entries.hasMoreElements()) {
                        ZipEntry ze = entries.nextElement();
                        if (ze.isDirectory()) continue;
                        String ename = ze.getName();
                        if (ename.contains("/Frameworks/") || ename.contains("/PlugIns/") || ename.contains(".appex/")) {
                            continue;
                        }
                        if (isNonExecName(ename)) continue;
                        InputStream is = zf.getInputStream(ze);
                        try {
                            byte[] zhdr = new byte[128];
                            int zn = is.read(zhdr);
                            String zarch = detectArchFromHeader(zhdr, zn);
                            if (zarch != null) {
                                return zarch;
                            }
                        } finally {
                            is.close();
                        }
                    }
                } finally {
                    zf.close();
                }
            }
        } catch (Throwable ignored) {
        }
        return "arm64";
    }

    private static String detectArchInDir(File dir, int depth) {
        if (depth > 3 || dir == null || !dir.isDirectory()) return "arm64";
        File[] children = dir.listFiles();
        if (children == null) return "arm64";
        for (File c : children) {
            if (c.isFile() && !isNonExecName(c.getName())) {
                try {
                    byte[] hdr = new byte[128];
                    FileInputStream fis = new FileInputStream(c);
                    int n;
                    try {
                        n = fis.read(hdr);
                    } finally {
                        fis.close();
                    }
                    String arch = detectArchFromHeader(hdr, n);
                    if (arch != null) return arch;
                } catch (Throwable ignored) {
                }
            }
        }
        for (File c : children) {
            if (c.isDirectory()) {
                String arch = detectArchInDir(c, depth + 1);
                if (arch != null && !arch.isEmpty()) return arch;
            }
        }
        return "arm64";
    }

    Bitmap decodeIcon() {
        if (sourcePath.isEmpty()) {
            return null;
        }
        try {
            String b64 = NativeBridge.loadIcon(sourcePath);
            if (b64 != null && !b64.isEmpty()) {
                byte[] raw = Base64.decode(b64, Base64.DEFAULT);
                if (raw != null && raw.length >= 12) {
                    int w = (raw[0] & 0xFF)
                            | ((raw[1] & 0xFF) << 8)
                            | ((raw[2] & 0xFF) << 16)
                            | ((raw[3] & 0xFF) << 24);
                    int h = (raw[4] & 0xFF)
                            | ((raw[5] & 0xFF) << 8)
                            | ((raw[6] & 0xFF) << 16)
                            | ((raw[7] & 0xFF) << 24);
                    if (w > 0 && h > 0 && w <= 1024 && h <= 1024) {
                        int needed = 8 + w * h * 4;
                        if (raw.length >= needed) {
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
                        }
                    }
                }
            }
        } catch (Throwable ignored) {
        }
        return decodeIconFallback(new File(sourcePath));
    }

    private static Bitmap decodeIconFallback(File src) {
        if (src == null || !src.exists()) return null;
        try {
            if (src.isDirectory()) {
                return findIconInDir(src, 0);
            }
            ZipFile zf = new ZipFile(src);
            try {
                ZipEntry best = null;
                Enumeration<? extends ZipEntry> entries = zf.entries();
                while (entries.hasMoreElements()) {
                    ZipEntry ze = entries.nextElement();
                    if (ze.isDirectory() || ze.getSize() <= 0 || ze.getSize() > 8 * 1024 * 1024) continue;
                    String lower = ze.getName().toLowerCase(Locale.US);
                    boolean isImg = lower.endsWith(".png") || lower.endsWith(".jpg") || lower.endsWith(".jpeg")
                            || lower.endsWith("itunesartwork") || lower.endsWith("itunesartwork@2x");
                    if (!isImg) continue;
                    if (lower.contains("appicon") || lower.contains("icon") || lower.contains("itunesartwork")) {
                        best = ze;
                        if (lower.contains("60x60") || lower.contains("@3x") || lower.contains("@2x")) {
                            break;
                        }
                    } else if (best == null) {
                        best = ze;
                    }
                }
                if (best != null) {
                    InputStream is = zf.getInputStream(best);
                    try {
                        Bitmap bm = BitmapFactory.decodeStream(is);
                        if (bm != null && bm.getWidth() > 0 && bm.getHeight() > 0) {
                            return bm;
                        }
                    } finally {
                        is.close();
                    }
                }
            } finally {
                zf.close();
            }
        } catch (Throwable ignored) {
        }
        return null;
    }

    private static Bitmap findIconInDir(File dir, int depth) {
        if (depth > 3 || dir == null || !dir.isDirectory()) return null;
        File[] files = dir.listFiles();
        if (files == null) return null;
        File fallbackImg = null;
        for (File f : files) {
            if (f.isFile()) {
                String lower = f.getName().toLowerCase(Locale.US);
                if (lower.endsWith(".png") || lower.endsWith(".jpg") || lower.endsWith(".jpeg")) {
                    if (lower.contains("icon") || lower.contains("artwork")) {
                        Bitmap bm = BitmapFactory.decodeFile(f.getAbsolutePath());
                        if (bm != null) return bm;
                    } else if (fallbackImg == null) {
                        fallbackImg = f;
                    }
                }
            }
        }
        if (fallbackImg != null) {
            Bitmap bm = BitmapFactory.decodeFile(fallbackImg.getAbsolutePath());
            if (bm != null) return bm;
        }
        for (File f : files) {
            if (f.isDirectory()) {
                Bitmap bm = findIconInDir(f, depth + 1);
                if (bm != null) return bm;
            }
        }
        return null;
    }

    boolean isRunnableArch() {
        return hasArm64;
    }
}
