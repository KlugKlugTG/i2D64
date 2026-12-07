package org.i2d64;

import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.util.Base64;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.InputStream;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.Enumeration;
import java.util.List;
import java.util.Locale;
import java.util.zip.Inflater;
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

    private Bitmap cachedIcon;

    Bitmap decodeIcon() {
        if (cachedIcon != null && !cachedIcon.isRecycled()) {
            return cachedIcon;
        }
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
                            cachedIcon = Bitmap.createBitmap(pixels, w, h, Bitmap.Config.ARGB_8888);
                            return cachedIcon;
                        }
                    }
                }
            }
        } catch (Throwable ignored) {
        }
        cachedIcon = decodeIconFallback(new File(sourcePath));
        return cachedIcon;
    }

    private static byte[] readStreamBytes(InputStream is, int maxBytes) throws Exception {
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        byte[] buf = new byte[8192];
        int total = 0;
        int n;
        while ((n = is.read(buf)) > 0) {
            if (total + n > maxBytes) {
                bos.write(buf, 0, maxBytes - total);
                break;
            }
            bos.write(buf, 0, n);
            total += n;
        }
        return bos.toByteArray();
    }

    private static Bitmap decodeBytesOrCgbi(byte[] data) {
        if (data == null || data.length < 16) return null;
        try {
            Bitmap bm = BitmapFactory.decodeByteArray(data, 0, data.length);
            if (bm != null && bm.getWidth() > 0 && bm.getHeight() > 0) {
                return bm;
            }
        } catch (Throwable ignored) {
        }
        return decodeCgbiPng(data);
    }

    private static int readBe32(byte[] d, int off) {
        return ((d[off] & 0xFF) << 24)
                | ((d[off + 1] & 0xFF) << 16)
                | ((d[off + 2] & 0xFF) << 8)
                | (d[off + 3] & 0xFF);
    }

    private static int paethPredictor(int a, int b, int c) {
        int p = a + b - c;
        int pa = Math.abs(p - a);
        int pb = Math.abs(p - b);
        int pc = Math.abs(p - c);
        if (pa <= pb && pa <= pc) return a;
        if (pb <= pc) return b;
        return c;
    }

    /** Pure-Java decoder for Apple CgBI PNGs so fallback icons always work. */
    private static Bitmap decodeCgbiPng(byte[] data) {
        try {
            if (data.length < 32
                    || (data[0] & 0xFF) != 0x89
                    || data[1] != 'P' || data[2] != 'N' || data[3] != 'G') {
                return null;
            }
            int pos = 8;
            boolean isCgbi = false;
            int width = 0;
            int height = 0;
            int bitDepth = 0;
            int colorType = 0;
            ByteArrayOutputStream idat = new ByteArrayOutputStream();
            while (pos + 8 <= data.length) {
                int len = readBe32(data, pos);
                if (len < 0 || pos + 12 + len > data.length) break;
                String type = new String(data, pos + 4, 4, "US-ASCII");
                int cstart = pos + 8;
                if ("CgBI".equals(type)) {
                    isCgbi = true;
                } else if ("IHDR".equals(type) && len >= 13) {
                    width = readBe32(data, cstart);
                    height = readBe32(data, cstart + 4);
                    bitDepth = data[cstart + 8] & 0xFF;
                    colorType = data[cstart + 9] & 0xFF;
                } else if ("IDAT".equals(type)) {
                    idat.write(data, cstart, len);
                } else if ("IEND".equals(type)) {
                    break;
                }
                pos += 12 + len;
            }
            if (!isCgbi || width <= 0 || height <= 0 || width > 1024 || height > 1024 || bitDepth != 8) {
                return null;
            }
            int bpp = (colorType == 6) ? 4 : (colorType == 2 ? 3 : 0);
            if (bpp == 0) return null;
            byte[] compressed = idat.toByteArray();
            int rowBytes = width * bpp;
            int expected = (rowBytes + 1) * height;
            byte[] raw = new byte[expected];
            Inflater inf = new Inflater(true);
            inf.setInput(compressed);
            int got = 0;
            while (got < expected && !inf.finished() && !inf.needsInput()) {
                int n = inf.inflate(raw, got, expected - got);
                if (n <= 0) break;
                got += n;
            }
            inf.end();
            if (got < expected) return null;

            byte[] unfiltered = new byte[rowBytes * height];
            for (int y = 0; y < height; y++) {
                int rstart = y * (rowBytes + 1);
                int filter = raw[rstart] & 0xFF;
                int dstart = y * rowBytes;
                for (int x = 0; x < rowBytes; x++) {
                    int src = raw[rstart + 1 + x] & 0xFF;
                    int a = (x >= bpp) ? (unfiltered[dstart + x - bpp] & 0xFF) : 0;
                    int b = (y > 0) ? (unfiltered[(y - 1) * rowBytes + x] & 0xFF) : 0;
                    int c = (x >= bpp && y > 0) ? (unfiltered[(y - 1) * rowBytes + x - bpp] & 0xFF) : 0;
                    int pred = 0;
                    if (filter == 1) pred = a;
                    else if (filter == 2) pred = b;
                    else if (filter == 3) pred = (a + b) >>> 1;
                    else if (filter == 4) pred = paethPredictor(a, b, c);
                    unfiltered[dstart + x] = (byte) ((src + pred) & 0xFF);
                }
            }
            int[] pixels = new int[width * height];
            for (int i = 0; i < width * height; i++) {
                if (bpp == 4) {
                    int s = i * 4;
                    int pb = unfiltered[s] & 0xFF;
                    int pg = unfiltered[s + 1] & 0xFF;
                    int pr = unfiltered[s + 2] & 0xFF;
                    int a = unfiltered[s + 3] & 0xFF;
                    int r = (a == 0) ? 0 : (a == 255 ? pr : Math.min(255, (pr * 255 + a / 2) / a));
                    int g = (a == 0) ? 0 : (a == 255 ? pg : Math.min(255, (pg * 255 + a / 2) / a));
                    int b = (a == 0) ? 0 : (a == 255 ? pb : Math.min(255, (pb * 255 + a / 2) / a));
                    pixels[i] = (a << 24) | (r << 16) | (g << 8) | b;
                } else {
                    int s = i * 3;
                    int b = unfiltered[s] & 0xFF;
                    int g = unfiltered[s + 1] & 0xFF;
                    int r = unfiltered[s + 2] & 0xFF;
                    pixels[i] = 0xFF000000 | (r << 16) | (g << 8) | b;
                }
            }
            return Bitmap.createBitmap(pixels, width, height, Bitmap.Config.ARGB_8888);
        } catch (Throwable ignored) {
            return null;
        }
    }

    private static int scoreIconEntryName(String name) {
        String lower = name.toLowerCase(Locale.US);
        String base = lower;
        int slash = lower.lastIndexOf('/');
        if (slash >= 0) base = lower.substring(slash + 1);
        if (base.startsWith("itunesartwork@3x") || base.startsWith("itunesartwork@2x")) return 0;
        if (base.startsWith("itunesartwork")) return 1;
        if (base.contains("appicon") && (base.contains("@3x") || base.contains("180") || base.contains("120"))) return 2;
        if (base.contains("appicon") && (base.contains("@2x") || base.contains("152") || base.contains("76"))) return 3;
        if (base.contains("appicon")) return 4;
        if (base.contains("icon") && (base.contains("@3x") || base.contains("@2x") || base.contains("120") || base.contains("114"))) return 5;
        if (base.contains("icon")) return 6;
        if (base.contains("logo") || base.contains("artwork")) return 7;
        return 10;
    }

    private static Bitmap decodeIconFallback(File src) {
        if (src == null || !src.exists()) return null;
        try {
            if (src.isDirectory()) {
                return findIconInDir(src, 0);
            }
            ZipFile zf = new ZipFile(src);
            try {
                List<ZipEntry> candidates = new ArrayList<>();
                Enumeration<? extends ZipEntry> entries = zf.entries();
                while (entries.hasMoreElements()) {
                    ZipEntry ze = entries.nextElement();
                    if (ze.isDirectory() || ze.getSize() <= 0 || ze.getSize() > 8 * 1024 * 1024) continue;
                    String lower = ze.getName().toLowerCase(Locale.US);
                    String base = lower;
                    int slash = lower.lastIndexOf('/');
                    if (slash >= 0) base = lower.substring(slash + 1);
                    boolean isImg = base.endsWith(".png") || base.endsWith(".jpg") || base.endsWith(".jpeg")
                            || base.startsWith("itunesartwork");
                    if (!isImg) continue;
                    candidates.add(ze);
                }
                Collections.sort(candidates, new Comparator<ZipEntry>() {
                    @Override
                    public int compare(ZipEntry a, ZipEntry b) {
                        return Integer.compare(scoreIconEntryName(a.getName()), scoreIconEntryName(b.getName()));
                    }
                });
                int tried = 0;
                for (ZipEntry ze : candidates) {
                    if (tried >= 32) break;
                    tried++;
                    InputStream is = zf.getInputStream(ze);
                    try {
                        byte[] bytes = readStreamBytes(is, 8 * 1024 * 1024);
                        Bitmap bm = decodeBytesOrCgbi(bytes);
                        if (bm != null && bm.getWidth() >= 24 && bm.getHeight() >= 24) {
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
                if (lower.endsWith(".png") || lower.endsWith(".jpg") || lower.endsWith(".jpeg")
                        || lower.startsWith("itunesartwork")) {
                    if (lower.contains("icon") || lower.contains("artwork")) {
                        try {
                            FileInputStream fis = new FileInputStream(f);
                            try {
                                byte[] bytes = readStreamBytes(fis, 8 * 1024 * 1024);
                                Bitmap bm = decodeBytesOrCgbi(bytes);
                                if (bm != null) return bm;
                            } finally {
                                fis.close();
                            }
                        } catch (Throwable ignored) {
                        }
                    } else if (fallbackImg == null) {
                        fallbackImg = f;
                    }
                }
            }
        }
        if (fallbackImg != null) {
            try {
                FileInputStream fis = new FileInputStream(fallbackImg);
                try {
                    byte[] bytes = readStreamBytes(fis, 8 * 1024 * 1024);
                    Bitmap bm = decodeBytesOrCgbi(bytes);
                    if (bm != null) return bm;
                } finally {
                    fis.close();
                }
            } catch (Throwable ignored) {
            }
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
