package org.i2d64;

import android.app.Activity;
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
import android.text.Editable;
import android.text.TextUtils;
import android.text.TextWatcher;
import android.util.LruCache;
import android.util.TypedValue;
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
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.Base64;
import java.util.List;

/**
 * Game Library screen: iOS squircle icons, Grid/List view toggle, live search filter,
 * one-tap game launch into {@link EmulatorActivity}, and detail sheet navigation.
 */
final class LibraryScreen extends LinearLayout {

    static final int REQ_PICK_IPA = 1001;
    static final int REQ_PICK_FOLDER = 1002;
    static final int REQ_STORAGE_PERM = 1003;

    interface Listener {
        void onSelectApp(AppEntry app, Bitmap icon);
    }

    private static final LruCache<String, Bitmap> ICON_MEM_CACHE = new LruCache<>(64);

    private final Activity activity;
    private final Listener listener;
    private final Handler main = new Handler(Looper.getMainLooper());

    private final TextView statusText;
    private final TextView modeToggleBtn;
    private final EditText searchInput;
    private final LinearLayout listContainer;

    private final List<AppEntry> allApps = new ArrayList<>();
    private boolean gridMode = false;
    private String filterQuery = "";

    LibraryScreen(Activity activity, Listener listener) {
        super(activity);
        this.activity = activity;
        this.listener = listener;
        setOrientation(VERTICAL);
        setBackgroundColor(Ui.BG);
        int pad = Ui.dp(activity, 14);
        setPadding(pad, Ui.dp(activity, 10), pad, pad);

        // Top toolbar: Import IPA, Import Folder, Rescan, Grid/List toggle
        LinearLayout actions = new LinearLayout(activity);
        actions.setOrientation(HORIZONTAL);
        actions.setGravity(Gravity.CENTER_VERTICAL);

        TextView importIpa = Ui.primaryButton(activity, "IMPORT IPA");
        importIpa.setOnClickListener(v -> pickIpaFile());
        LinearLayout.LayoutParams b1 = new LinearLayout.LayoutParams(
                0, LayoutParams.WRAP_CONTENT, 1.15f);
        b1.rightMargin = Ui.dp(activity, 6);
        actions.addView(importIpa, b1);

        TextView importDir = Ui.secondaryButton(activity, "FOLDER");
        importDir.setOnClickListener(v -> pickFolder());
        LinearLayout.LayoutParams b2 = new LinearLayout.LayoutParams(
                0, LayoutParams.WRAP_CONTENT, 0.85f);
        b2.rightMargin = Ui.dp(activity, 6);
        actions.addView(importDir, b2);

        TextView rescanBtn = Ui.secondaryButton(activity, "RESCAN");
        rescanBtn.setOnClickListener(v -> scan());
        LinearLayout.LayoutParams b3 = new LinearLayout.LayoutParams(
                0, LayoutParams.WRAP_CONTENT, 0.85f);
        b3.rightMargin = Ui.dp(activity, 6);
        actions.addView(rescanBtn, b3);

        modeToggleBtn = Ui.secondaryButton(activity, "GRID");
        modeToggleBtn.setOnClickListener(v -> {
            gridMode = !gridMode;
            modeToggleBtn.setText(gridMode ? "LIST" : "GRID");
            renderList();
        });
        LinearLayout.LayoutParams b4 = new LinearLayout.LayoutParams(
                LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT);
        actions.addView(modeToggleBtn, b4);

        addView(actions, new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT));

        // Search input + status bar
        searchInput = new EditText(activity);
        searchInput.setHint("Filter games by title or bundle ID...");
        searchInput.setHintTextColor(Ui.TEXT_DIM);
        searchInput.setTextColor(Ui.TEXT);
        searchInput.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        searchInput.setSingleLine(true);
        searchInput.setBackground(Ui.roundedBox(activity, Ui.SURFACE, Ui.BORDER, 10));
        int sp = Ui.dp(activity, 10);
        searchInput.setPadding(Ui.dp(activity, 12), sp, Ui.dp(activity, 12), sp);
        LayoutParams slp = new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT);
        slp.topMargin = Ui.dp(activity, 8);
        addView(searchInput, slp);
        searchInput.addTextChangedListener(new TextWatcher() {
            @Override
            public void beforeTextChanged(CharSequence s, int start, int count, int after) {
            }

            @Override
            public void onTextChanged(CharSequence s, int start, int before, int count) {
                filterQuery = s != null ? s.toString().trim().toLowerCase() : "";
                renderList();
            }

            @Override
            public void afterTextChanged(Editable s) {
            }
        });

        statusText = Ui.mono(activity, "Scanning library...", 11);
        statusText.setTextColor(Ui.TEXT_DIM);
        statusText.setPadding(Ui.dp(activity, 2), Ui.dp(activity, 6), Ui.dp(activity, 2), Ui.dp(activity, 6));
        addView(statusText);

        ScrollView scroll = new ScrollView(activity);
        scroll.setFillViewport(true);
        listContainer = new LinearLayout(activity);
        listContainer.setOrientation(VERTICAL);
        scroll.addView(listContainer, new LayoutParams(
                LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT));
        addView(scroll, new LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f));
    }

    File libraryDir() {
        File base = activity.getExternalFilesDir(null);
        if (base == null) {
            base = activity.getFilesDir();
        }
        File dir = new File(base, "apps");
        if (!dir.exists()) {
            //noinspection ResultOfMethodCallIgnored
            dir.mkdirs();
        }
        return dir;
    }

    static void launchGame(Activity act, AppEntry app) {
        if (app.encrypted) {
            Toast.makeText(act,
                    "FairPlay encrypted IPA (cryptid != 0). Use a decrypted IPA.",
                    Toast.LENGTH_LONG).show();
            return;
        }
        if (!app.isRunnableArch()) {
            Toast.makeText(act,
                    "32-bit armv7 binary. i2D64 requires a 64-bit ARM64 IPA.",
                    Toast.LENGTH_LONG).show();
            return;
        }
        Intent intent = new Intent(act, EmulatorActivity.class);
        intent.putExtra(EmulatorActivity.EXTRA_PATH, app.sourcePath);
        intent.putExtra(EmulatorActivity.EXTRA_TITLE, app.title);
        act.startActivity(intent);
    }

    void scan() {
        if (Build.VERSION.SDK_INT <= 32
                && activity.checkSelfPermission(android.Manifest.permission.READ_EXTERNAL_STORAGE)
                != PackageManager.PERMISSION_GRANTED) {
            activity.requestPermissions(
                    new String[]{android.Manifest.permission.READ_EXTERNAL_STORAGE},
                    REQ_STORAGE_PERM);
        }
        final File primary = libraryDir();
        final File sdcard = new File(Environment.getExternalStorageDirectory(), "i2D64");
        statusText.setText("Scanning " + primary.getAbsolutePath() + "...");

        new Thread(() -> {
            List<AppEntry> found = new ArrayList<>();
            int errors = 0;
            errors += scanOneRoot(primary, found);
            if (sdcard.isDirectory() && sdcard.canRead()) {
                errors += scanOneRoot(sdcard, found);
            }
            // Pre-populate squircle icon bitmaps on the background thread
            int iconPx = Ui.dp(activity, 60);
            for (AppEntry app : found) {
                getOrLoadSquircleIcon(app, iconPx);
            }
            final int totalErrors = errors;
            main.post(() -> {
                allApps.clear();
                allApps.addAll(found);
                String status = allApps.size() + " TITLE(S) READY";
                if (totalErrors > 0) {
                    status += "  |  " + totalErrors + " UNREADABLE";
                }
                status += "  |  " + primary.getAbsolutePath();
                statusText.setText(status);
                renderList();
            });
        }).start();
    }

    private int scanOneRoot(File root, List<AppEntry> out) {
        if (!NativeBridge.isLoaded()) return 0;
        String raw = NativeBridge.nativeScanLibrary(root.getAbsolutePath());
        if (raw == null || raw.isEmpty()) {
            return 0;
        }
        int errors = 0;
        for (String line : raw.split("\n")) {
            if (line.isEmpty()) {
                continue;
            }
            if (line.startsWith("#errors=")) {
                try {
                    errors = Integer.parseInt(line.substring("#errors=".length()).trim());
                } catch (NumberFormatException ignored) {
                }
                continue;
            }
            AppEntry e = AppEntry.fromScanLine(line);
            if (e != null) {
                out.add(e);
            }
        }
        return errors;
    }

    static Bitmap getOrLoadSquircleIcon(AppEntry app, int sizePx) {
        String key = app.sourcePath + "@" + sizePx;
        Bitmap cached = ICON_MEM_CACHE.get(key);
        if (cached != null) {
            return cached;
        }
        Bitmap rawBmp = decodeIcon(app.sourcePath);
        Bitmap squircle = rawBmp != null
                ? Ui.toSquircleBitmap(rawBmp, sizePx)
                : Ui.generateMonogramSquircle(app.title, sizePx);
        if (squircle != null) {
            ICON_MEM_CACHE.put(key, squircle);
        }
        return squircle;
    }

    private void renderList() {
        listContainer.removeAllViews();
        List<AppEntry> filtered = new ArrayList<>();
        for (AppEntry app : allApps) {
            if (filterQuery.isEmpty()
                    || app.title.toLowerCase().contains(filterQuery)
                    || app.bundleId.toLowerCase().contains(filterQuery)) {
                filtered.add(app);
            }
        }

        if (filtered.isEmpty()) {
            LinearLayout empty = Ui.card(activity);
            empty.addView(Ui.title(activity,
                    allApps.isEmpty() ? "No iOS Games Imported" : "No Matching Titles", 15));
            TextView hint = Ui.body(activity,
                    allApps.isEmpty()
                            ? "Tap IMPORT IPA above to add a decrypted 64-bit (.ipa) game, or place .ipa / .app bundles in:\n"
                            + libraryDir().getAbsolutePath()
                            : "No titles matched your filter query.");
            hint.setPadding(0, Ui.dp(activity, 6), 0, 0);
            empty.addView(hint);
            listContainer.addView(empty);
            return;
        }

        if (gridMode) {
            for (int i = 0; i < filtered.size(); i += 2) {
                LinearLayout row = new LinearLayout(activity);
                row.setOrientation(HORIZONTAL);
                LayoutParams rlp = new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT);
                rlp.bottomMargin = Ui.dp(activity, 10);
                row.setLayoutParams(rlp);

                View left = buildGridTile(filtered.get(i));
                LayoutParams llp = new LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f);
                llp.rightMargin = Ui.dp(activity, 5);
                row.addView(left, llp);

                if (i + 1 < filtered.size()) {
                    View right = buildGridTile(filtered.get(i + 1));
                    LayoutParams rlp2 = new LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f);
                    rlp2.leftMargin = Ui.dp(activity, 5);
                    row.addView(right, rlp2);
                } else {
                    View filler = new View(activity);
                    LayoutParams flp = new LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f);
                    flp.leftMargin = Ui.dp(activity, 5);
                    row.addView(filler, flp);
                }
                listContainer.addView(row);
            }
        } else {
            for (AppEntry app : filtered) {
                View row = buildListRow(app);
                LayoutParams lp = new LayoutParams(
                        LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT);
                lp.bottomMargin = Ui.dp(activity, 10);
                listContainer.addView(row, lp);
            }
        }
    }

    private View buildListRow(AppEntry app) {
        LinearLayout card = Ui.card(activity);
        card.setOrientation(HORIZONTAL);
        card.setGravity(Gravity.CENTER_VERTICAL);

        int iconSize = Ui.dp(activity, 60);
        ImageView iconView = new ImageView(activity);
        iconView.setScaleType(ImageView.ScaleType.FIT_XY);
        Bitmap bmp = getOrLoadSquircleIcon(app, iconSize);
        iconView.setImageBitmap(bmp);
        LayoutParams ilp = new LayoutParams(iconSize, iconSize);
        ilp.rightMargin = Ui.dp(activity, 12);
        card.addView(iconView, ilp);

        LinearLayout meta = new LinearLayout(activity);
        meta.setOrientation(VERTICAL);
        meta.setLayoutParams(new LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f));

        TextView titleView = Ui.title(activity, app.title, 15);
        titleView.setSingleLine(true);
        titleView.setEllipsize(TextUtils.TruncateAt.END);
        meta.addView(titleView);

        String sub = app.bundleId.isEmpty() ? app.executable : app.bundleId;
        if (!app.version.isEmpty()) {
            sub += "  v" + app.version;
        }
        TextView subView = Ui.mono(activity, sub, 11);
        subView.setTextColor(Ui.TEXT_SUB);
        subView.setSingleLine(true);
        subView.setEllipsize(TextUtils.TruncateAt.END);
        meta.addView(subView);

        LinearLayout chips = new LinearLayout(activity);
        chips.setOrientation(HORIZONTAL);
        chips.setPadding(0, Ui.dp(activity, 6), 0, 0);
        addChip(chips, app.archBadge.toUpperCase(), app.isRunnableArch() ? Ui.OK : Ui.FAIL);
        if (app.encrypted) {
            addChip(chips, "ENCRYPTED", Ui.FAIL);
        } else {
            addChip(chips, "DECRYPTED", Ui.OK);
        }
        if (app.swift) {
            addChip(chips, "SWIFT", Ui.WARN);
        }
        meta.addView(chips);
        card.addView(meta);

        // Right-side action column: LAUNCH + INFO
        LinearLayout rightCol = new LinearLayout(activity);
        rightCol.setOrientation(VERTICAL);
        rightCol.setGravity(Gravity.END);
        LayoutParams rclp = new LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT);
        rclp.leftMargin = Ui.dp(activity, 8);
        rightCol.setLayoutParams(rclp);

        TextView playBtn = Ui.primaryButton(activity, "LAUNCH");
        playBtn.setPadding(Ui.dp(activity, 14), Ui.dp(activity, 8), Ui.dp(activity, 14), Ui.dp(activity, 8));
        playBtn.setOnClickListener(v -> launchGame(activity, app));
        rightCol.addView(playBtn);

        card.addView(rightCol);
        card.setOnClickListener(v -> listener.onSelectApp(app, bmp));
        return card;
    }

    private View buildGridTile(AppEntry app) {
        LinearLayout tile = Ui.card(activity);
        tile.setOrientation(VERTICAL);
        tile.setGravity(Gravity.CENTER_HORIZONTAL);

        int iconSize = Ui.dp(activity, 76);
        ImageView iconView = new ImageView(activity);
        iconView.setScaleType(ImageView.ScaleType.FIT_XY);
        Bitmap bmp = getOrLoadSquircleIcon(app, iconSize);
        iconView.setImageBitmap(bmp);
        tile.addView(iconView, new LayoutParams(iconSize, iconSize));

        TextView titleView = Ui.title(activity, app.title, 14);
        titleView.setSingleLine(true);
        titleView.setEllipsize(TextUtils.TruncateAt.END);
        titleView.setGravity(Gravity.CENTER);
        titleView.setPadding(0, Ui.dp(activity, 8), 0, Ui.dp(activity, 2));
        tile.addView(titleView);

        LinearLayout chips = new LinearLayout(activity);
        chips.setOrientation(HORIZONTAL);
        chips.setGravity(Gravity.CENTER);
        chips.setPadding(0, Ui.dp(activity, 2), 0, Ui.dp(activity, 8));
        addChip(chips, app.archBadge.toUpperCase(), app.isRunnableArch() ? Ui.OK : Ui.FAIL);
        if (app.encrypted) {
            addChip(chips, "ENC", Ui.FAIL);
        }
        tile.addView(chips);

        TextView launchBtn = Ui.primaryButton(activity, "LAUNCH");
        launchBtn.setPadding(0, Ui.dp(activity, 8), 0, Ui.dp(activity, 8));
        launchBtn.setOnClickListener(v -> launchGame(activity, app));
        tile.addView(launchBtn, new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT));

        tile.setOnClickListener(v -> listener.onSelectApp(app, bmp));
        return tile;
    }

    private void addChip(LinearLayout row, String text, int color) {
        TextView c = Ui.chip(activity, text, color);
        LayoutParams lp = new LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT);
        lp.rightMargin = Ui.dp(activity, 5);
        row.addView(c, lp);
    }

    static Bitmap decodeIcon(String path) {
        try {
            if (!NativeBridge.isLoaded()) return null;
            String encoded = NativeBridge.nativeLoadIcon(path);
            if (encoded == null || encoded.isEmpty()) {
                return null;
            }
            byte[] raw = Base64.getDecoder().decode(encoded);
            if (raw.length < 8) {
                return null;
            }
            ByteBuffer bb = ByteBuffer.wrap(raw);
            bb.order(ByteOrder.LITTLE_ENDIAN);
            int w = bb.getInt(0);
            int h = bb.getInt(4);
            if (w <= 0 || h <= 0 || w > 1024 || h > 1024 || raw.length < 8 + w * h * 4) {
                return null;
            }
            Bitmap bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
            bmp.copyPixelsFromBuffer(ByteBuffer.wrap(raw, 8, w * h * 4));
            return bmp;
        } catch (Throwable t) {
            return null;
        }
    }

    private void pickIpaFile() {
        Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT);
        i.addCategory(Intent.CATEGORY_OPENABLE);
        i.setType("*/*");
        activity.startActivityForResult(i, REQ_PICK_IPA);
    }

    private void pickFolder() {
        Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
        activity.startActivityForResult(i, REQ_PICK_FOLDER);
    }

    void onPickerResult(int requestCode, int resultCode, Intent data) {
        if (resultCode != Activity.RESULT_OK || data == null) {
            return;
        }
        Uri uri = data.getData();
        if (uri == null) {
            return;
        }
        if (requestCode == REQ_PICK_IPA) {
            copyPickedFile(uri);
        } else if (requestCode == REQ_PICK_FOLDER) {
            copyPickedFolder(uri);
        }
    }

    private void copyPickedFile(Uri uri) {
        statusText.setText("Importing .ipa into library...");
        new Thread(() -> {
            String name = queryDisplayName(uri);
            if (name == null || name.isEmpty()) {
                name = "game.ipa";
            }
            if (!name.toLowerCase().endsWith(".ipa")) {
                name += ".ipa";
            }
            boolean ok = copyUriToFile(uri, new File(libraryDir(), name));
            final String addedName = name;
            main.post(() -> {
                if (ok) {
                    Toast.makeText(activity, "Imported " + addedName, Toast.LENGTH_SHORT).show();
                    scan();
                } else {
                    statusText.setText("Failed to read selected file.");
                }
            });
        }).start();
    }

    private void copyPickedFolder(Uri treeUri) {
        statusText.setText("Importing .ipa files from folder...");
        new Thread(() -> {
            int copied = 0;
            try {
                String docId = DocumentsContract.getTreeDocumentId(treeUri);
                Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, docId);
                try (Cursor c = activity.getContentResolver().query(
                        children,
                        new String[]{
                                DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                                DocumentsContract.Document.COLUMN_DISPLAY_NAME
                        },
                        null, null, null)) {
                    if (c != null) {
                        while (c.moveToNext()) {
                            String id = c.getString(0);
                            String name = c.getString(1);
                            if (name != null && name.toLowerCase().endsWith(".ipa")) {
                                Uri doc = DocumentsContract.buildDocumentUriUsingTree(treeUri, id);
                                if (copyUriToFile(doc, new File(libraryDir(), name))) {
                                    copied++;
                                }
                            }
                        }
                    }
                }
            } catch (Throwable ignored) {
            }
            final int n = copied;
            main.post(() -> {
                Toast.makeText(activity, "Imported " + n + " .ipa file(s)", Toast.LENGTH_SHORT).show();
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
        } catch (Throwable ignored) {
        }
        return null;
    }

    private boolean copyUriToFile(Uri uri, File dst) {
        try (InputStream in = activity.getContentResolver().openInputStream(uri);
             OutputStream out = new FileOutputStream(dst)) {
            if (in == null) {
                return false;
            }
            byte[] buf = new byte[64 * 1024];
            int n;
            while ((n = in.read(buf)) > 0) {
                out.write(buf, 0, n);
            }
            return true;
        } catch (Throwable t) {
            return false;
        }
    }
}
