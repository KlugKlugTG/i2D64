package org.i2d64;

import android.app.Activity;
import android.content.ContentResolver;
import android.content.Context;
import android.content.Intent;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.PorterDuff;
import android.graphics.PorterDuffXfermode;
import android.graphics.RectF;
import android.graphics.Shader;
import android.graphics.Typeface;
import android.net.Uri;
import android.provider.DocumentsContract;
import android.provider.OpenableColumns;
import android.text.Editable;
import android.text.TextUtils;
import android.text.TextWatcher;
import android.view.Gravity;
import android.view.View;
import android.widget.EditText;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

/**
 * Main library screen: search bar, action bar (Add .ipa / Add Folder / Rescan),
 * and clean app cards with launch & details actions.
 */
public final class LibraryScreen {
    private static LinearLayout listContainer;
    private static TextView countBadge;
    private static String currentQuery = "";
    private static List<AppEntry> cachedEntries = new ArrayList<>();
    private static boolean importing = false;

    private LibraryScreen() {}

    public static File libraryDir(Context c) {
        File base = c.getExternalFilesDir(null);
        if (base == null) base = c.getFilesDir();
        File dir = new File(base, "apps");
        if (!dir.exists()) {
            //noinspection ResultOfMethodCallIgnored
            dir.mkdirs();
        }
        return dir;
    }

    public static View create(final MainActivity activity) {
        ScrollView scroll = new ScrollView(activity);
        scroll.setFillViewport(true);
        scroll.setBackgroundColor(Ui.BG_PRIMARY);

        LinearLayout root = new LinearLayout(activity);
        root.setOrientation(LinearLayout.VERTICAL);
        int pad = Ui.dp(activity, 16);
        root.setPadding(pad, Ui.dp(activity, 12), pad, Ui.dp(activity, 28));

        // Action row: Add .ipa + Add Folder + Rescan
        LinearLayout actions = new LinearLayout(activity);
        actions.setOrientation(LinearLayout.HORIZONTAL);
        actions.setGravity(Gravity.CENTER_VERTICAL);

        TextView addIpa = Ui.button(activity, "+ Add .ipa", true, new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                activity.pickIpaFile();
            }
        });
        LinearLayout.LayoutParams lp1 = new LinearLayout.LayoutParams(
                0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f);
        lp1.rightMargin = Ui.dp(activity, 8);
        actions.addView(addIpa, lp1);

        TextView addFolder = Ui.button(activity, "+ Folder", false, new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                activity.pickIpaFolder();
            }
        });
        LinearLayout.LayoutParams lp2 = new LinearLayout.LayoutParams(
                0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f);
        lp2.rightMargin = Ui.dp(activity, 8);
        actions.addView(addFolder, lp2);

        TextView refresh = Ui.button(activity, "Rescan", false, new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                refresh(activity);
            }
        });
        actions.addView(refresh);
        root.addView(actions);

        // Search box
        EditText search = new EditText(activity);
        search.setHint("Filter apps by title or bundle ID...");
        search.setHintTextColor(Ui.TEXT_MUTED);
        search.setTextColor(Ui.TEXT_PRIMARY);
        search.setTextSize(14f);
        search.setSingleLine(true);
        search.setBackground(Ui.roundRect(activity, Ui.BG_SURFACE, Ui.BORDER, 10, 1));
        int sp = Ui.dp(activity, 12);
        search.setPadding(sp, Ui.dp(activity, 10), sp, Ui.dp(activity, 10));
        LinearLayout.LayoutParams slp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT);
        slp.topMargin = Ui.dp(activity, 10);
        slp.bottomMargin = Ui.dp(activity, 12);
        search.addTextChangedListener(new TextWatcher() {
            @Override
            public void beforeTextChanged(CharSequence s, int start, int count, int after) {}

            @Override
            public void onTextChanged(CharSequence s, int start, int before, int count) {
                currentQuery = s != null ? s.toString().trim().toLowerCase(Locale.US) : "";
                renderList(activity);
            }

            @Override
            public void afterTextChanged(Editable s) {}
        });
        root.addView(search, slp);

        // Section header + count badge
        LinearLayout hdr = new LinearLayout(activity);
        hdr.setOrientation(LinearLayout.HORIZONTAL);
        hdr.setGravity(Gravity.CENTER_VERTICAL);
        TextView hdrTitle = Ui.sectionHeader(activity, "INSTALLED BUNDLES");
        LinearLayout.LayoutParams hlp = new LinearLayout.LayoutParams(
                0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f);
        hdr.addView(hdrTitle, hlp);

        countBadge = Ui.badge(activity, "0 APPS", Ui.BG_ELEVATED, Ui.TEXT_SECONDARY);
        hdr.addView(countBadge);
        root.addView(hdr);

        listContainer = new LinearLayout(activity);
        listContainer.setOrientation(LinearLayout.VERTICAL);
        LinearLayout.LayoutParams llp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT);
        llp.topMargin = Ui.dp(activity, 6);
        root.addView(listContainer, llp);

        scroll.addView(root);
        refresh(activity);
        return scroll;
    }

    public static void refresh(final Activity activity) {
        if (listContainer == null) return;
        File dir = libraryDir(activity);
        String raw = NativeBridge.scanLibrary(dir.getAbsolutePath());
        cachedEntries = AppEntry.parseList(raw);
        renderList(activity);
    }

    private static void renderList(final Activity activity) {
        if (listContainer == null) return;
        listContainer.removeAllViews();

        List<AppEntry> filtered = new ArrayList<>();
        for (AppEntry e : cachedEntries) {
            if (currentQuery.isEmpty()
                    || e.title.toLowerCase(Locale.US).contains(currentQuery)
                    || e.bundleId.toLowerCase(Locale.US).contains(currentQuery)
                    || e.executable.toLowerCase(Locale.US).contains(currentQuery)) {
                filtered.add(e);
            }
        }

        if (countBadge != null) {
            countBadge.setText(filtered.size() + (filtered.size() == 1 ? " APP" : " APPS"));
        }

        if (filtered.isEmpty()) {
            listContainer.addView(emptyState(activity));
            return;
        }

        for (final AppEntry entry : filtered) {
            listContainer.addView(appCard(activity, entry));
        }
    }

    private static View emptyState(Context c) {
        LinearLayout card = Ui.card(c);
        card.setGravity(Gravity.CENTER_HORIZONTAL);
        int p = Ui.dp(c, 24);
        card.setPadding(p, p, p, p);

        TextView title = Ui.title(c, importing ? "Importing Bundle..." : "No iOS Apps in Library", 16f);
        title.setGravity(Gravity.CENTER);
        card.addView(title);

        TextView body = Ui.body(c,
                "Tap '+ Add .ipa' to import a decrypted 64-bit iOS .ipa archive, or '+ Folder' "
                        + "to import a folder containing .ipa files or unpacked .app bundles.\n\n"
                        + "Library path:\n" + libraryDir(c).getAbsolutePath());
        body.setGravity(Gravity.CENTER);
        body.setPadding(0, Ui.dp(c, 8), 0, 0);
        card.addView(body);
        return card;
    }

    private static View appCard(final Activity a, final AppEntry e) {
        LinearLayout card = Ui.card(a);
        card.setOrientation(LinearLayout.HORIZONTAL);
        card.setGravity(Gravity.CENTER_VERTICAL);

        ImageView icon = new ImageView(a);
        int iconPx = Ui.dp(a, 60);
        LinearLayout.LayoutParams ilp = new LinearLayout.LayoutParams(iconPx, iconPx);
        ilp.rightMargin = Ui.dp(a, 14);
        icon.setLayoutParams(ilp);
        icon.setImageBitmap(buildAppIcon(a, e, iconPx));
        card.addView(icon);

        LinearLayout meta = new LinearLayout(a);
        meta.setOrientation(LinearLayout.VERTICAL);
        LinearLayout.LayoutParams mlp = new LinearLayout.LayoutParams(
                0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f);
        meta.setLayoutParams(mlp);

        TextView title = Ui.title(a, e.title, 16f);
        title.setMaxLines(1);
        title.setEllipsize(TextUtils.TruncateAt.END);
        meta.addView(title);

        String subText = e.bundleId.isEmpty() ? e.executable : e.bundleId;
        if (!e.version.isEmpty()) {
            subText = subText + "  •  v" + e.version;
        }
        TextView sub = Ui.subtitle(a, subText);
        sub.setMaxLines(1);
        sub.setEllipsize(TextUtils.TruncateAt.END);
        sub.setPadding(0, Ui.dp(a, 2), 0, Ui.dp(a, 6));
        meta.addView(sub);

        LinearLayout badges = new LinearLayout(a);
        badges.setOrientation(LinearLayout.HORIZONTAL);
        int archBg = e.hasArm64 ? 0xFF143529 : 0xFF3B1D1D;
        int archFg = e.hasArm64 ? Ui.SUCCESS : Ui.DANGER;
        TextView archBadge = Ui.badge(a,
                e.archBadge.isEmpty() ? "UNKNOWN" : e.archBadge.toUpperCase(Locale.US),
                archBg, archFg);
        LinearLayout.LayoutParams blp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT,
                LinearLayout.LayoutParams.WRAP_CONTENT);
        blp.rightMargin = Ui.dp(a, 6);
        badges.addView(archBadge, blp);

        if (e.encrypted) {
            TextView encBadge = Ui.badge(a, "ENCRYPTED", 0xFF3B1D1D, Ui.DANGER);
            badges.addView(encBadge, blp);
        } else if (e.isSwift) {
            TextView swBadge = Ui.badge(a, "SWIFT", 0xFF2E1E0F, Ui.ACCENT);
            badges.addView(swBadge, blp);
        }
        meta.addView(badges);
        card.addView(meta);

        // Quick Launch button on the right
        TextView playBtn = new TextView(a);
        playBtn.setText("Run");
        playBtn.setTextColor(0xFFFFFFFF);
        playBtn.setTextSize(13f);
        playBtn.setTypeface(Typeface.DEFAULT_BOLD);
        playBtn.setGravity(Gravity.CENTER);
        int hp = Ui.dp(a, 14);
        int vp = Ui.dp(a, 8);
        playBtn.setPadding(hp, vp, hp, vp);
        playBtn.setBackground(Ui.roundRect(a,
                (e.hasArm64 && !e.encrypted) ? Ui.ACCENT : Ui.BG_ELEVATED,
                Ui.BORDER, 8, 0));
        LinearLayout.LayoutParams plp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT,
                LinearLayout.LayoutParams.WRAP_CONTENT);
        plp.leftMargin = Ui.dp(a, 8);
        playBtn.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                if (e.encrypted || !e.hasArm64) {
                    AppDetailsScreen.show(a, e);
                    return;
                }
                Intent intent = new Intent(a, EmulatorActivity.class);
                intent.putExtra(EmulatorActivity.EXTRA_SOURCE_PATH, e.sourcePath);
                intent.putExtra(EmulatorActivity.EXTRA_TITLE, e.title);
                intent.putExtra(EmulatorActivity.EXTRA_BUNDLE_ID, e.bundleId);
                a.startActivity(intent);
            }
        });
        card.addView(playBtn, plp);

        card.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                AppDetailsScreen.show(a, e);
            }
        });
        return card;
    }

    public static Bitmap buildAppIcon(Context c, AppEntry e, int sizePx) {
        Bitmap raw = e.decodeIcon();
        Bitmap out = Bitmap.createBitmap(sizePx, sizePx, Bitmap.Config.ARGB_8888);
        Canvas canvas = new Canvas(out);
        Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        float radius = sizePx * 0.225f;
        RectF rect = new RectF(0, 0, sizePx, sizePx);

        if (raw != null) {
            canvas.drawRoundRect(rect, radius, radius, paint);
            paint.setXfermode(new PorterDuffXfermode(PorterDuff.Mode.SRC_IN));
            Bitmap scaled = Bitmap.createScaledBitmap(raw, sizePx, sizePx, true);
            canvas.drawBitmap(scaled, 0, 0, paint);
            paint.setXfermode(null);
        } else {
            int hash = Math.abs((e.title + e.bundleId).hashCode());
            int[][] palettes = new int[][]{
                    {0xFFFF6B2B, 0xFFB83214},
                    {0xFF3B82F6, 0xFF1D4ED8},
                    {0xFF10B981, 0xFF047857},
                    {0xFF8B5CF6, 0xFF5B21B6},
                    {0xFFEC4899, 0xFF9D174D},
                    {0xFFF59E0B, 0xFFB45309},
            };
            int[] pal = palettes[hash % palettes.length];
            paint.setShader(new LinearGradient(0, 0, sizePx, sizePx,
                    pal[0], pal[1], Shader.TileMode.CLAMP));
            canvas.drawRoundRect(rect, radius, radius, paint);
            paint.setShader(null);

            paint.setColor(0xFFFFFFFF);
            paint.setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD));
            paint.setTextSize(sizePx * 0.42f);
            paint.setTextAlign(Paint.Align.CENTER);
            String initials = extractInitials(e.title);
            Paint.FontMetrics fm = paint.getFontMetrics();
            float textY = (sizePx - fm.ascent - fm.descent) / 2f;
            canvas.drawText(initials, sizePx / 2f, textY, paint);
        }

        Paint border = new Paint(Paint.ANTI_ALIAS_FLAG);
        border.setStyle(Paint.Style.STROKE);
        border.setStrokeWidth(Math.max(1f, sizePx * 0.02f));
        border.setColor(0x33FFFFFF);
        RectF inset = new RectF(1, 1, sizePx - 1, sizePx - 1);
        canvas.drawRoundRect(inset, radius, radius, border);
        return out;
    }

    private static String extractInitials(String title) {
        if (title == null || title.trim().isEmpty()) return "iOS";
        String t = title.trim();
        String[] parts = t.split("[\\s_\\-]+");
        if (parts.length >= 2 && !parts[0].isEmpty() && !parts[1].isEmpty()) {
            return ("" + parts[0].charAt(0) + parts[1].charAt(0)).toUpperCase(Locale.US);
        }
        return t.substring(0, Math.min(2, t.length())).toUpperCase(Locale.US);
    }

    private static String sanitizeFileName(String raw, String fallbackExt) {
        if (raw == null || raw.trim().isEmpty()) {
            return "imported_" + System.currentTimeMillis() + fallbackExt;
        }
        String name = raw.trim();
        int slash = Math.max(name.lastIndexOf('/'), Math.max(name.lastIndexOf('\\'), name.lastIndexOf(':')));
        if (slash >= 0 && slash + 1 < name.length()) {
            name = name.substring(slash + 1);
        }
        name = name.replaceAll("[^a-zA-Z0-9._\\- ()\\[\\]]", "_");
        if (name.isEmpty() || name.equals(".") || name.equals("..")) {
            name = "imported_" + System.currentTimeMillis() + fallbackExt;
        }
        if (!fallbackExt.isEmpty()) {
            String lower = name.toLowerCase(Locale.US);
            if (!lower.endsWith(".ipa") && !lower.endsWith(".tipa")) {
                name = name + fallbackExt;
            }
        }
        return name;
    }

    public static void copyPickedFile(final Activity a, final Uri uri) {
        if (uri == null) return;
        importing = true;
        renderList(a);
        Toast.makeText(a, "Importing .ipa bundle...", Toast.LENGTH_SHORT).show();

        new Thread(new Runnable() {
            @Override
            public void run() {
                String rawName = queryDisplayName(a.getContentResolver(), uri);
                if (rawName == null || rawName.isEmpty()) {
                    rawName = uri.getLastPathSegment();
                }
                final String name = sanitizeFileName(rawName, ".ipa");
                final File dst = new File(libraryDir(a), name);
                boolean ok = copyUriToFile(a.getContentResolver(), uri, dst);
                final boolean success = ok && dst.exists() && dst.length() > 0;
                a.runOnUiThread(new Runnable() {
                    @Override
                    public void run() {
                        importing = false;
                        if (success) {
                            Toast.makeText(a, "Imported " + name, Toast.LENGTH_SHORT).show();
                        } else {
                            Toast.makeText(a, "Failed to import " + name, Toast.LENGTH_LONG).show();
                        }
                        refresh(a);
                    }
                });
            }
        }).start();
    }

    public static void copyPickedFolder(final Activity a, final Uri treeUri) {
        if (treeUri == null) return;
        importing = true;
        renderList(a);
        Toast.makeText(a, "Scanning folder for iOS apps...", Toast.LENGTH_SHORT).show();

        new Thread(new Runnable() {
            @Override
            public void run() {
                ContentResolver cr = a.getContentResolver();
                String rootDocId = DocumentsContract.getTreeDocumentId(treeUri);
                String rootName = queryDocDisplayName(cr, treeUri, rootDocId);
                final int count = importDocumentTree(cr, treeUri, rootDocId, rootName, libraryDir(a), 0);
                a.runOnUiThread(new Runnable() {
                    @Override
                    public void run() {
                        importing = false;
                        if (count > 0) {
                            Toast.makeText(a,
                                    "Imported " + count + (count == 1 ? " iOS bundle" : " iOS bundles"),
                                    Toast.LENGTH_SHORT).show();
                        } else {
                            Toast.makeText(a,
                                    "No .ipa or .app bundles found in selected folder",
                                    Toast.LENGTH_LONG).show();
                        }
                        refresh(a);
                    }
                });
            }
        }).start();
    }

    /**
     * Recursively inspects a SAF document directory for:
     * 1) `.ipa` / `.tipa` files
     * 2) `.app` directories (or directories directly containing `Info.plist`)
     * 3) `Payload/` directories or nested subdirectories (up to depth 3)
     */
    private static int importDocumentTree(
            ContentResolver cr,
            Uri treeUri,
            String dirDocId,
            String dirDisplayName,
            File libDir,
            int depth
    ) {
        if (depth > 4) return 0;
        List<DocNode> children = listChildren(cr, treeUri, dirDocId);
        if (children.isEmpty()) return 0;

        // Check if this directory itself is an unpacked .app bundle (contains Info.plist directly).
        boolean hasInfoPlist = false;
        for (DocNode child : children) {
            if (!child.isDir && "info.plist".equalsIgnoreCase(child.name)) {
                hasInfoPlist = true;
                break;
            }
        }
        if (hasInfoPlist) {
            String folderName = sanitizeFileName(dirDisplayName, "");
            if (!folderName.toLowerCase(Locale.US).endsWith(".app")) {
                folderName = folderName + ".app";
            }
            File targetAppDir = new File(libDir, folderName);
            if (copyDocDirectoryRecursive(cr, treeUri, dirDocId, targetAppDir, 0)) {
                return 1;
            }
            return 0;
        }

        int imported = 0;
        for (DocNode child : children) {
            String lower = child.name.toLowerCase(Locale.US);
            if (!child.isDir) {
                if (lower.endsWith(".ipa") || lower.endsWith(".tipa")) {
                    String safe = sanitizeFileName(child.name, ".ipa");
                    File dst = new File(libDir, safe);
                    Uri fileUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, child.docId);
                    if (copyUriToFile(cr, fileUri, dst)) {
                        imported++;
                    }
                }
            } else {
                if (lower.endsWith(".app")) {
                    String safe = sanitizeFileName(child.name, "");
                    if (!safe.toLowerCase(Locale.US).endsWith(".app")) {
                        safe = safe + ".app";
                    }
                    File targetAppDir = new File(libDir, safe);
                    if (copyDocDirectoryRecursive(cr, treeUri, child.docId, targetAppDir, 0)) {
                        imported++;
                    }
                } else {
                    imported += importDocumentTree(cr, treeUri, child.docId, child.name, libDir, depth + 1);
                }
            }
        }
        return imported;
    }

    private static boolean copyDocDirectoryRecursive(
            ContentResolver cr,
            Uri treeUri,
            String dirDocId,
            File dstDir,
            int depth
    ) {
        if (depth > 12) return false;
        if (!dstDir.exists() && !dstDir.mkdirs()) {
            return false;
        }
        List<DocNode> children = listChildren(cr, treeUri, dirDocId);
        boolean any = false;
        for (DocNode child : children) {
            String safeName = sanitizeFileName(child.name, "");
            File target = new File(dstDir, safeName);
            if (child.isDir) {
                if (copyDocDirectoryRecursive(cr, treeUri, child.docId, target, depth + 1)) {
                    any = true;
                }
            } else {
                Uri fileUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, child.docId);
                if (copyUriToFile(cr, fileUri, target)) {
                    any = true;
                }
            }
        }
        return any;
    }

    private static final class DocNode {
        final String docId;
        final String name;
        final boolean isDir;

        DocNode(String docId, String name, boolean isDir) {
            this.docId = docId;
            this.name = name;
            this.isDir = isDir;
        }
    }

    private static List<DocNode> listChildren(ContentResolver cr, Uri treeUri, String parentDocId) {
        List<DocNode> out = new ArrayList<>();
        Uri childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentDocId);
        Cursor c = null;
        try {
            c = cr.query(childrenUri, new String[]{
                    DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                    DocumentsContract.Document.COLUMN_DISPLAY_NAME,
                    DocumentsContract.Document.COLUMN_MIME_TYPE
            }, null, null, null);
            if (c != null) {
                while (c.moveToNext()) {
                    String id = c.getString(0);
                    String name = c.getString(1);
                    String mime = c.getString(2);
                    if (id == null || name == null) continue;
                    boolean isDir = DocumentsContract.Document.MIME_TYPE_DIR.equals(mime);
                    out.add(new DocNode(id, name, isDir));
                }
            }
        } catch (Throwable ignored) {
        } finally {
            if (c != null) c.close();
        }
        return out;
    }

    private static String queryDocDisplayName(ContentResolver cr, Uri treeUri, String docId) {
        Cursor c = null;
        try {
            Uri u = DocumentsContract.buildDocumentUriUsingTree(treeUri, docId);
            c = cr.query(u, new String[]{DocumentsContract.Document.COLUMN_DISPLAY_NAME}, null, null, null);
            if (c != null && c.moveToFirst()) {
                String n = c.getString(0);
                if (n != null && !n.isEmpty()) return n;
            }
        } catch (Throwable ignored) {
        } finally {
            if (c != null) c.close();
        }
        return docId;
    }

    private static boolean copyUriToFile(ContentResolver cr, Uri src, File dst) {
        InputStream in = null;
        OutputStream out = null;
        try {
            File parent = dst.getParentFile();
            if (parent != null && !parent.exists()) {
                //noinspection ResultOfMethodCallIgnored
                parent.mkdirs();
            }
            in = cr.openInputStream(src);
            if (in == null) return false;
            out = new FileOutputStream(dst);
            byte[] buf = new byte[128 * 1024];
            int n;
            while ((n = in.read(buf)) >= 0) {
                if (n > 0) {
                    out.write(buf, 0, n);
                }
            }
            out.flush();
            return true;
        } catch (Throwable t) {
            return false;
        } finally {
            try {
                if (in != null) in.close();
            } catch (Throwable ignored) {}
            try {
                if (out != null) out.close();
            } catch (Throwable ignored) {}
        }
    }

    private static String queryDisplayName(ContentResolver cr, Uri uri) {
        Cursor c = null;
        try {
            c = cr.query(uri, new String[]{OpenableColumns.DISPLAY_NAME}, null, null, null);
            if (c != null && c.moveToFirst()) {
                return c.getString(0);
            }
        } catch (Throwable ignored) {
        } finally {
            if (c != null) c.close();
        }
        return null;
    }
}
