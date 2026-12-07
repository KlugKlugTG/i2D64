package org.i2d64;

import android.Manifest;
import android.app.Activity;
import android.content.ContentResolver;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;
import android.os.Handler;
import android.os.Looper;
import android.provider.DocumentsContract;
import android.provider.OpenableColumns;
import android.view.View;
import android.view.ViewGroup;
import android.widget.AdapterView;
import android.widget.BaseAdapter;
import android.widget.Button;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ListView;
import android.widget.TextView;
import android.widget.Toast;

import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

/**
 * Library tab: apps found in the i2D64 folders, plus pickers to
 * add .ipa files (single file or whole folder, via the Storage
 * Access Framework — no broad storage permission needed).
 *
 * <p>Scanning and icon decoding run on a background thread; the
 * actual parsing is done by the Rust core
 * ({@code NativeBridge.nativeScanLibrary} / {@code nativeLoadIcon}).</p>
 */
final class LibraryScreen extends LinearLayout {

    static final int REQ_OPEN_IPA = 1001;
    static final int REQ_OPEN_TREE = 1002;
    static final int REQ_PERM_STORAGE = 1003;

    private final Activity activity;
    private final MainActivity host;
    private final Handler main = new Handler(Looper.getMainLooper());

    private final List<AppEntry> entries = new ArrayList<>();
    private final Map<String, Bitmap> iconCache = new HashMap<>();
    private final Set<String> iconLoading = new HashSet<>();
    private AppAdapter adapter;

    private TextView statusText;
    private TextView countText;
    private TextView emptyText;
    private ListView listView;

    LibraryScreen(Activity activity, MainActivity host) {
        super(activity);
        this.activity = activity;
        this.host = host;
        setOrientation(VERTICAL);
        setBackgroundColor(Ui.BG);
        int pad = Ui.dp(activity, 16);
        setPadding(pad, pad, pad, pad);

        LinearLayout header = new LinearLayout(activity);
        header.setOrientation(HORIZONTAL);
        TextView title = Ui.title(activity, "Library");
        header.addView(title, new LinearLayout.LayoutParams(
                0, LayoutParams.WRAP_CONTENT, 1f));
        countText = Ui.text(activity, "", 13, Ui.TEXT_DIM);
        header.addView(countText);
        addView(header, Ui.matchWidth(activity));

        LinearLayout buttons = new LinearLayout(activity);
        buttons.setOrientation(HORIZONTAL);
        int gap = Ui.dp(activity, 8);

        Button scan = Ui.primaryButton(activity, "Scan");
        scan.setOnClickListener(v -> scan());
        LinearLayout.LayoutParams scanLp = new LinearLayout.LayoutParams(
                0, LayoutParams.WRAP_CONTENT, 1f);
        buttons.addView(scan, scanLp);

        Button openIpa = Ui.ghostButton(activity, "Open .ipa…");
        openIpa.setOnClickListener(v -> openIpa());
        LinearLayout.LayoutParams openLp = new LinearLayout.LayoutParams(
                0, LayoutParams.WRAP_CONTENT, 1f);
        openLp.leftMargin = gap;
        buttons.addView(openIpa, openLp);

        Button openFolder = Ui.ghostButton(activity, "Folder…");
        openFolder.setOnClickListener(v -> openFolder());
        LinearLayout.LayoutParams folderLp = new LinearLayout.LayoutParams(
                0, LayoutParams.WRAP_CONTENT, 1f);
        folderLp.leftMargin = gap;
        buttons.addView(openFolder, folderLp);
        addView(buttons, Ui.withTopMargin(activity, 12));

        statusText = Ui.text(activity, "Not scanned yet.", 12, Ui.TEXT_FAINT);
        addView(statusText, Ui.withTopMargin(activity, 8));

        listView = new ListView(activity);
        listView.setDivider(null);
        listView.setSelector(android.R.color.transparent);
        adapter = new AppAdapter();
        listView.setAdapter(adapter);
        listView.setOnItemClickListener((AdapterView<?> parent, View view, int pos, long id) -> {
            if (pos >= 0 && pos < entries.size()) {
                host.openDetails(entries.get(pos));
            }
        });
        LinearLayout.LayoutParams listLp = new LinearLayout.LayoutParams(
                LayoutParams.MATCH_PARENT, 0, 1f);
        listLp.topMargin = Ui.dp(activity, 10);
        addView(listView, listLp);

        emptyText = Ui.text(activity, "", 13, Ui.TEXT_DIM);
        emptyText.setLineSpacing(Ui.dp(activity, 3), 1f);
        addView(emptyText, Ui.withTopMargin(activity, 4));
        updateEmptyText();
    }

    // ------------------------------------------------------------------
    // Folders
    // ------------------------------------------------------------------

    /** App-owned folder where picked .ipa files are copied. */
    File libraryDir() {
        File dir = new File(activity.getFilesDir(), "apps");
        //noinspection ResultOfMethodCallIgnored
        dir.mkdirs();
        return dir;
    }

    /** Directories the native scanner walks. */
    private List<File> scanRoots() {
        List<File> roots = new ArrayList<>();
        roots.add(libraryDir());
        File ext = activity.getExternalFilesDir(null);
        if (ext != null) {
            File extApps = new File(ext, "apps");
            //noinspection ResultOfMethodCallIgnored
            extApps.mkdirs();
            roots.add(extApps);
            roots.add(ext);
        }
        // Public Download/i2D64 — only readable with permission on
        // older Android versions; harmless when it is not.
        File downloads = new File(
                Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS),
                "i2D64");
        if (downloads.isDirectory()) {
            roots.add(downloads);
        }
        return roots;
    }

    private void updateEmptyText() {
        StringBuilder sb = new StringBuilder();
        sb.append("No apps found yet.\n\n");
        sb.append("• Tap “Open .ipa…” and pick an .ipa file, or\n");
        sb.append("• copy .ipa files into this folder:\n  ");
        sb.append(libraryDir().getAbsolutePath());
        sb.append("\n\nDecrypted (dumped) IPAs work best — FairPlay-\nencrypted binaries are listed but cannot run.");
        emptyText.setText(sb.toString());
    }

    // ------------------------------------------------------------------
    // Scanning
    // ------------------------------------------------------------------

    void scan() {
        maybeRequestStoragePermission();
        statusText.setText("Scanning…");
        List<File> roots = scanRoots();
        new Thread(() -> {
            List<AppEntry> found = new ArrayList<>();
            Set<String> seen = new HashSet<>();
            int errors = 0;
            for (File root : roots) {
                String out;
                try {
                    out = NativeBridge.nativeScanLibrary(root.getAbsolutePath());
                } catch (Throwable t) {
                    continue;
                }
                if (out == null) {
                    continue;
                }
                for (String line : out.split("\n")) {
                    if (line.startsWith("#errors=")) {
                        try {
                            errors += Integer.parseInt(line.substring("#errors=".length()).trim());
                        } catch (NumberFormatException ignored) {
                        }
                        continue;
                    }
                    AppEntry e = AppEntry.fromScanLine(line);
                    if (e != null && seen.add(e.sourcePath)) {
                        found.add(e);
                    }
                }
            }
            List<AppEntry> result = found;
            int errorCount = errors;
            int rootCount = roots.size();
            main.post(() -> {
                entries.clear();
                entries.addAll(result);
                adapter.notifyDataSetChanged();
                countText.setText(result.isEmpty() ? "" : result.size() + " app(s)");
                emptyText.setVisibility(result.isEmpty() ? VISIBLE : GONE);
                statusText.setText("Scanned " + rootCount + " folder(s): "
                        + result.size() + " app(s)"
                        + (errorCount > 0 ? ", " + errorCount + " unreadable" : ""));
            });
        }).start();
    }

    private void maybeRequestStoragePermission() {
        if (Build.VERSION.SDK_INT <= 32) {
            if (activity.checkSelfPermission(Manifest.permission.READ_EXTERNAL_STORAGE)
                    != PackageManager.PERMISSION_GRANTED) {
                activity.requestPermissions(
                        new String[]{Manifest.permission.READ_EXTERNAL_STORAGE},
                        REQ_PERM_STORAGE);
            }
        }
    }

    // ------------------------------------------------------------------
    // Pickers (Storage Access Framework)
    // ------------------------------------------------------------------

    private void openIpa() {
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        intent.setType("*/*");
        intent.putExtra(Intent.EXTRA_MIME_TYPES,
                new String[]{"application/octet-stream", "application/zip", "application/x-itunes-ipa"});
        activity.startActivityForResult(intent, REQ_OPEN_IPA);
    }

    private void openFolder() {
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
        activity.startActivityForResult(intent, REQ_OPEN_TREE);
    }

    void onActivityResult(int requestCode, int resultCode, Intent data) {
        if (resultCode != Activity.RESULT_OK || data == null || data.getData() == null) {
            return;
        }
        Uri uri = data.getData();
        if (requestCode == REQ_OPEN_IPA) {
            copyPickedFile(uri);
        } else if (requestCode == REQ_OPEN_TREE) {
            copyPickedFolder(uri);
        }
    }

    private void copyPickedFile(Uri uri) {
        statusText.setText("Copying .ipa…");
        new Thread(() -> {
            String name = queryDisplayName(uri);
            if (name == null || name.isEmpty()) {
                name = "picked.ipa";
            }
            if (!name.toLowerCase().endsWith(".ipa")) {
                name += ".ipa";
            }
            boolean ok = copyUriToFile(uri, new File(libraryDir(), name));
            final String addedName = name;
            main.post(() -> {
                if (ok) {
                    Toast.makeText(activity, "Added " + addedName, Toast.LENGTH_SHORT).show();
                    scan();
                } else {
                    statusText.setText("Could not read the picked file.");
                }
            });
        }).start();
    }

    private void copyPickedFolder(Uri treeUri) {
        statusText.setText("Copying .ipa files from folder…");
        new Thread(() -> {
            int copied = 0;
            try {
                Uri docs = DocumentsContract.buildChildDocumentsUriUsingTree(
                        treeUri, DocumentsContract.getTreeDocumentId(treeUri));
                ContentResolver resolver = activity.getContentResolver();
                try (Cursor c = resolver.query(docs, new String[]{
                        DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                        DocumentsContract.Document.COLUMN_DISPLAY_NAME,
                        DocumentsContract.Document.COLUMN_MIME_TYPE}, null, null, null)) {
                    List<Uri> toCopy = new ArrayList<>();
                    List<String> names = new ArrayList<>();
                    if (c != null) {
                        while (c.moveToNext()) {
                            String mime = c.getString(2);
                            String name = c.getString(1);
                            if (name != null && name.toLowerCase().endsWith(".ipa")
                                    && !DocumentsContract.Document.MIME_TYPE_DIR.equals(mime)) {
                                toCopy.add(DocumentsContract.buildDocumentUriUsingTree(
                                        treeUri, c.getString(0)));
                                names.add(name);
                            }
                        }
                    }
                    for (int i = 0; i < toCopy.size(); i++) {
                        if (copyUriToFile(toCopy.get(i), new File(libraryDir(), names.get(i)))) {
                            copied++;
                        }
                    }
                }
            } catch (Exception ignored) {
                // Fall through with whatever was copied.
            }
            int n = copied;
            main.post(() -> {
                Toast.makeText(activity,
                        n == 0 ? "No .ipa files found in that folder"
                                : "Copied " + n + " .ipa file(s)",
                        Toast.LENGTH_SHORT).show();
                scan();
            });
        }).start();
    }

    private String queryDisplayName(Uri uri) {
        try (Cursor c = activity.getContentResolver().query(
                uri, new String[]{OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (c != null && c.moveToFirst()) {
                return c.getString(0);
            }
        } catch (Exception ignored) {
        }
        return null;
    }

    private boolean copyUriToFile(Uri uri, File dest) {
        try {
            File unique = dest;
            int suffix = 1;
            while (unique.exists()) {
                String name = dest.getName();
                int dot = name.lastIndexOf('.');
                String stem = dot > 0 ? name.substring(0, dot) : name;
                String ext = dot > 0 ? name.substring(dot) : "";
                unique = new File(dest.getParentFile(), stem + " (" + suffix++ + ")" + ext);
            }
            try (InputStream in = activity.getContentResolver().openInputStream(uri);
                 OutputStream out = new FileOutputStream(unique)) {
                if (in == null) {
                    return false;
                }
                byte[] buf = new byte[256 * 1024];
                int n;
                while ((n = in.read(buf)) >= 0) {
                    out.write(buf, 0, n);
                }
            }
            return unique.length() > 0;
        } catch (Exception e) {
            return false;
        }
    }

    // ------------------------------------------------------------------
    // Icons
    // ------------------------------------------------------------------

    Bitmap iconFor(AppEntry entry) {
        if (!entry.hasIcon) {
            return null;
        }
        Bitmap cached = iconCache.get(entry.sourcePath);
        if (cached != null) {
            return cached;
        }
        if (!iconLoading.contains(entry.sourcePath)) {
            iconLoading.add(entry.sourcePath);
            String path = entry.sourcePath;
            new Thread(() -> {
                Bitmap bmp = decodeIcon(path);
                main.post(() -> {
                    iconLoading.remove(path);
                    if (bmp != null) {
                        iconCache.put(path, bmp);
                        adapter.notifyDataSetChanged();
                    }
                });
            }).start();
        }
        return null;
    }

    static Bitmap decodeIcon(String path) {
        try {
            String encoded = NativeBridge.nativeLoadIcon(path);
            if (encoded == null || encoded.isEmpty()) {
                return null;
            }
            byte[] raw = java.util.Base64.getDecoder().decode(encoded);
            if (raw.length < 8) {
                return null;
            }
            ByteBuffer bb = ByteBuffer.wrap(raw);
            bb.order(java.nio.ByteOrder.LITTLE_ENDIAN);
            int w = bb.getInt(0);
            int h = bb.getInt(4);
            if (w <= 0 || h <= 0 || w > 1024 || h > 1024) {
                return null;
            }
            Bitmap bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
            ByteBuffer pixels = ByteBuffer.wrap(raw, 8, raw.length - 8);
            bmp.copyPixelsFromBuffer(pixels);
            return bmp;
        } catch (Throwable t) {
            return null;
        }
    }

    // ------------------------------------------------------------------
    // Adapter
    // ------------------------------------------------------------------

    private final class AppAdapter extends BaseAdapter {

        @Override
        public int getCount() {
            return entries.size();
        }

        @Override
        public Object getItem(int position) {
            return entries.get(position);
        }

        @Override
        public long getItemId(int position) {
            return position;
        }

        @Override
        public View getView(int position, View convertView, ViewGroup parent) {
            AppEntry entry = entries.get(position);
            RowHolder holder;
            LinearLayout row;
            if (convertView instanceof LinearLayout && convertView.getTag() instanceof RowHolder) {
                row = (LinearLayout) convertView;
                holder = (RowHolder) row.getTag();
            } else {
                row = buildRow();
                holder = (RowHolder) row.getTag();
            }
            holder.title.setText(entry.title.isEmpty() ? entry.executable : entry.title);
            StringBuilder sub = new StringBuilder();
            if (!entry.bundleId.isEmpty()) {
                sub.append(entry.bundleId);
            }
            if (!entry.version.isEmpty()) {
                if (sub.length() > 0) sub.append(" · ");
                sub.append("v").append(entry.version);
            }
            holder.subtitle.setText(sub.toString());

            Bitmap icon = iconFor(entry);
            if (icon != null) {
                holder.icon.setImageBitmap(icon);
                holder.icon.setColorFilter(null);
            } else {
                holder.icon.setImageResource(R.drawable.ic_launcher_foreground);
                holder.icon.setColorFilter(Ui.ACCENT);
            }

            holder.badge.setText(entry.archBadge);
            int badgeColor = entry.isRunnableArch() ? Ui.OK : Ui.FAIL;
            holder.badge.setTextColor(badgeColor);
            holder.badge.setBackground(Ui.rounded(activity, 0x00000000, badgeColor, 999));

            holder.note.setText(entry.encrypted ? "encrypted" : (entry.swift ? "swift" : ""));
            holder.note.setTextColor(entry.encrypted ? Ui.FAIL : Ui.TEXT_FAINT);
            return row;
        }

        private LinearLayout buildRow() {
            LinearLayout row = new LinearLayout(activity);
            row.setOrientation(LinearLayout.HORIZONTAL);
            row.setPadding(Ui.dp(activity, 10), Ui.dp(activity, 10),
                    Ui.dp(activity, 10), Ui.dp(activity, 10));
            LinearLayout.LayoutParams rowLp = new LinearLayout.LayoutParams(
                    LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT);
            rowLp.bottomMargin = Ui.dp(activity, 8);
            row.setLayoutParams(rowLp);
            row.setBackground(Ui.roundCard(activity));

            RowHolder holder = new RowHolder();
            holder.icon = new ImageView(activity);
            int iconSize = Ui.dp(activity, 52);
            holder.icon.setLayoutParams(new LinearLayout.LayoutParams(iconSize, iconSize));
            holder.icon.setScaleType(ImageView.ScaleType.CENTER_CROP);
            row.addView(holder.icon);

            LinearLayout texts = new LinearLayout(activity);
            texts.setOrientation(LinearLayout.VERTICAL);
            LinearLayout.LayoutParams textLp = new LinearLayout.LayoutParams(
                    0, LayoutParams.WRAP_CONTENT, 1f);
            textLp.leftMargin = Ui.dp(activity, 12);
            texts.setLayoutParams(textLp);

            holder.title = Ui.text(activity, "", 16, Ui.TEXT);
            holder.title.setTypeface(android.graphics.Typeface.DEFAULT_BOLD);
            holder.title.setMaxLines(1);
            holder.title.setEllipsize(android.text.TextUtils.TruncateAt.END);
            texts.addView(holder.title);

            holder.subtitle = Ui.text(activity, "", 12, Ui.TEXT_DIM);
            holder.subtitle.setMaxLines(1);
            holder.subtitle.setEllipsize(android.text.TextUtils.TruncateAt.END);
            texts.addView(holder.subtitle);

            holder.note = Ui.text(activity, "", 11, Ui.TEXT_FAINT);
            texts.addView(holder.note);
            row.addView(texts);

            holder.badge = Ui.chip(activity, "", Ui.OK, Ui.OK);
            row.addView(holder.badge);

            row.setTag(holder);
            return row;
        }
    }

    private static final class RowHolder {
        ImageView icon;
        TextView title;
        TextView subtitle;
        TextView note;
        TextView badge;
    }
}
