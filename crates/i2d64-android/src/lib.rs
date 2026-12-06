/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! Android JNI entry points for the i2D64 shell app.
//!
//! The app (`android/`) is a thin host: a Java UI (library,
//! settings, logs, about) on top of this library. Everything with
//! real logic — IPA/.app scanning, Mach-O inspection, device
//! models, log buffers — lives in `i2d64-core` / `i2d64-ipa` /
//! `i2d64-log`; this crate is only the JNI boundary. It builds as
//! a cdylib (`libi2d64_android.so`) for `aarch64-linux-android`
//! and is packaged into the APK's `jniLibs/arm64-v8a/` by CI.
//!
//! Wire format notes (Java side splits on these):
//! * multi-field records are tab-separated, one record per line;
//!   field values are sanitized (tabs/newlines become spaces);
//! * `key=value` lines for inspect/settings output.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use i2d64_core::macho::{MachO, CPU_TYPE_ARM64, MH_BUNDLE, MH_DYLIB, MH_EXECUTE};
use i2d64_core::settings::{Settings, DEVICE_MODELS};
use jni::objects::{JClass, JString};
use jni::sys::{jboolean, jint, jstring};
use jni::JNIEnv;

/// JNI version returned by `JNI_OnLoad` (JNI_VERSION_1_6).
const JNI_VERSION_1_6: i32 = 0x0001_0006;

#[no_mangle]
pub extern "system" fn JNI_OnLoad(_vm: *mut c_void, _reserved: *mut c_void) -> i32 {
    JNI_VERSION_1_6
}

// ---------------------------------------------------------------------------
// Shared settings state
// ---------------------------------------------------------------------------

static SETTINGS: OnceLock<Mutex<Settings>> = OnceLock::new();

fn settings_lock() -> &'static Mutex<Settings> {
    SETTINGS.get_or_init(|| Mutex::new(Settings::default()))
}

/// A snapshot of the currently applied settings.
fn current_settings() -> Settings {
    settings_lock()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// (Re)install the global logger from the current settings.
fn apply_logger(settings: &Settings) {
    i2d64_log::init(i2d64_log::Config {
        level: i2d64_log::Level::from_name(&settings.log_level),
        trace_hle_calls: settings.trace_hle_calls,
        ..Default::default()
    });
}

fn ensure_logger() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| apply_logger(&current_settings()));
}

// ---------------------------------------------------------------------------
// JNI string helpers
// ---------------------------------------------------------------------------

fn from_jstring(env: &mut JNIEnv, input: &JString) -> String {
    match env.get_string(input) {
        Ok(s) => s.to_string(),
        Err(_) => String::new(),
    }
}

fn to_jstring(env: &mut JNIEnv, text: &str) -> jstring {
    match env.new_string(text.to_owned()) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// Replace the record/field separators so values are safe to embed
/// in the tab/newline wire format.
fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| if c == '\t' || c == '\n' || c == '\r' { ' ' } else { c })
        .collect()
}

fn prot_string(p: i32) -> String {
    let mut s = String::new();
    if p & 0x1 != 0 {
        s.push('r');
    }
    if p & 0x2 != 0 {
        s.push('w');
    }
    if p & 0x4 != 0 {
        s.push('x');
    }
    if s.is_empty() {
        s.push('-');
    }
    s
}

fn filetype_name(t: u32) -> &'static str {
    match t {
        MH_EXECUTE => "MH_EXECUTE",
        MH_DYLIB => "MH_DYLIB",
        MH_BUNDLE => "MH_BUNDLE",
        1 => "MH_OBJECT",
        4 => "MH_FVMLIB",
        5 => "MH_CORE",
        7 => "MH_PRELOAD",
        9 => "MH_DSYM",
        10 => "MH_KEXT_BUNDLE",
        11 => "MH_FILESET",
        _ => "unknown",
    }
}

// ---------------------------------------------------------------------------
// App loading helpers (shared by inspect / icon / launch check)
// ---------------------------------------------------------------------------

/// Load [i2d64_ipa::AppInfo] for a path that may be an `.ipa` file,
/// an `.app` directory, or (for a bare Mach-O) synthesize a minimal
/// record from the file name.
fn load_app_info(path: &Path) -> Result<i2d64_ipa::AppInfo, String> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if path.is_dir() {
        i2d64_ipa::scan_app_dir(path).map_err(|e| e.to_string())
    } else if ext == "ipa" {
        i2d64_ipa::scan_ipa(path).map_err(|e| e.to_string())
    } else {
        // Bare Mach-O binary.
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        let report = i2d64_core::macho::ArchReport {
            slices: i2d64_core::macho::parse_fat_slices(&data).map_err(|e| e.to_string())?,
        };
        let encrypted = report
            .preferred_slice()
            .and_then(|s| slice_bytes(&data, &s))
            .and_then(|b| MachO::parse(b).ok())
            .map(|m| m.is_encrypted())
            .unwrap_or(false);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "unknown".to_string());
        Ok(i2d64_ipa::AppInfo {
            title: name.clone(),
            bundle_id: String::new(),
            bundle_name: name,
            version: String::new(),
            executable_name: path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default(),
            arch_badge: report.badge(),
            has_arm64: report.has_arm64(),
            has_arm32: report.has_arm32(),
            encrypted,
            is_swift: false,
            icon: None,
            source_path: path.to_path_buf(),
            bundle_rel_path: String::new(),
        })
    }
}

fn slice_bytes<'a>(
    data: &'a [u8],
    slice: &i2d64_core::macho::ArchSlice,
) -> Option<&'a [u8]> {
    let start = slice.offset as usize;
    let end = start.checked_add(slice.size as usize)?;
    data.get(start..end)
}

/// Read the main executable's bytes for an app (from the `.app`
/// directory or out of the `.ipa` ZIP).
fn load_executable_bytes(path: &Path, info: &i2d64_ipa::AppInfo) -> Result<Vec<u8>, String> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if path.is_dir() {
        std::fs::read(path.join(&info.executable_name)).map_err(|e| e.to_string())
    } else if ext == "ipa" {
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        let archive =
            i2d64_ipa::zip::ZipArchive::new(&data).map_err(|e| e.to_string())?;
        let entry = if info.bundle_rel_path.is_empty() {
            info.executable_name.clone()
        } else {
            format!("{}/{}", info.bundle_rel_path, info.executable_name)
        };
        archive
            .read_entry(&entry, 512 * 1024 * 1024)
            .map_err(|e| e.to_string())
    } else {
        std::fs::read(path).map_err(|e| e.to_string())
    }
}

/// Parse the preferred (arm64) slice of an executable, falling back
/// to the first slice. Returns the arch report and the parsed Mach-O.
fn parse_main_macho(data: &[u8]) -> Result<(i2d64_core::macho::ArchReport, MachO), String> {
    let report = i2d64_core::macho::ArchReport {
        slices: i2d64_core::macho::parse_fat_slices(data).map_err(|e| e.to_string())?,
    };
    let slice = report
        .preferred_slice()
        .or_else(|| report.slices.first().copied())
        .ok_or_else(|| "no Mach-O slices".to_string())?;
    let bytes = slice_bytes(data, &slice).ok_or_else(|| "slice out of bounds".to_string())?;
    let macho = MachO::parse(bytes).map_err(|e| e.to_string())?;
    Ok((report, macho))
}

/// Standard-alphabet Base64 with padding (no line breaks), for
/// shipping binary icon data inside a JNI string.
fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { TABLE[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[n as usize & 63] as char } else { '=' });
    }
    out
}

// ---------------------------------------------------------------------------
// org.i2d64.NativeBridge
// ---------------------------------------------------------------------------

/// `NativeBridge.nativePing()` — device model's native screen width
/// under the currently applied settings.
#[no_mangle]
pub extern "system" fn Java_org_i2d64_NativeBridge_nativePing(
    _env: *mut c_void,
    _class: *mut c_void,
) -> jint {
    current_settings().device_model().native_pixels.0 as jint
}

/// `NativeBridge.nativeCoreInfo()` — `key=value` lines describing
/// the native core build and the currently applied device model.
#[no_mangle]
pub extern "system" fn Java_org_i2d64_NativeBridge_nativeCoreInfo(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    ensure_logger();
    let settings = current_settings();
    let model = settings.device_model();
    let mut out = String::new();
    out.push_str(&format!("version={}\n", env!("CARGO_PKG_VERSION")));
    out.push_str(&format!("device_id={}\n", sanitize(model.id)));
    out.push_str(&format!("device_name={}\n", sanitize(model.marketing_name)));
    out.push_str(&format!(
        "device_machine={}\n",
        sanitize(model.model_identifier)
    ));
    out.push_str(&format!(
        "screen_points={}x{}@{}\n",
        model.screen_points.0 as u32,
        model.screen_points.1 as u32,
        model.scale as u32
    ));
    out.push_str(&format!(
        "native_pixels={}x{}\n",
        model.native_pixels.0, model.native_pixels.1
    ));
    out.push_str(&format!(
        "hle_libraries={}\n",
        i2d64_core::dyld::HLE_LIBRARIES.len()
    ));
    out.push_str(&format!("auto_stub={}\n", settings.auto_stub as u8));
    out.push_str(&format!("log_level={}\n", sanitize(&settings.log_level)));
    to_jstring(&mut env, &out)
}

/// `NativeBridge.nativeDeviceModels()` — one tab-separated record
/// per device: id, marketing name, hw.machine, points w/h, scale,
/// native pixels w/h.
#[no_mangle]
pub extern "system" fn Java_org_i2d64_NativeBridge_nativeDeviceModels(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    let mut out = String::new();
    for m in DEVICE_MODELS {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            sanitize(m.id),
            sanitize(m.marketing_name),
            sanitize(m.model_identifier),
            m.screen_points.0 as u32,
            m.screen_points.1 as u32,
            m.scale as u32,
            m.native_pixels.0,
            m.native_pixels.1,
        ));
    }
    to_jstring(&mut env, &out)
}

/// `NativeBridge.nativeScanLibrary(root)` — scan a directory tree
/// for `.app` bundles and `.ipa` files. One tab-separated record
/// per app: title, bundle id, version, executable, arch badge,
/// encrypted (0/1), swift (0/1), has icon (0/1), icon w, icon h,
/// source path, bundle rel path. A leading `#errors=<n>` line
/// reports how many candidates failed to parse.
#[no_mangle]
pub extern "system" fn Java_org_i2d64_NativeBridge_nativeScanLibrary(
    mut env: JNIEnv,
    _class: JClass,
    root: JString,
) -> jstring {
    ensure_logger();
    let root = from_jstring(&mut env, &root);
    let (apps, errors) = i2d64_ipa::scan_directory(Path::new(&root));
    i2d64_log::log_info!(
        "library scan of {}: {} app(s), {} error(s)",
        root,
        apps.len(),
        errors.len()
    );
    let mut out = format!("#errors={}\n", errors.len());
    for app in &apps {
        let (icon_w, icon_h, has_icon) = match &app.icon {
            Some(img) => (img.width, img.height, 1),
            None => (0, 0, 0),
        };
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            sanitize(&app.title),
            sanitize(&app.bundle_id),
            sanitize(&app.version),
            sanitize(&app.executable_name),
            sanitize(&app.arch_badge),
            app.encrypted as u8,
            app.is_swift as u8,
            has_icon,
            icon_w,
            icon_h,
            sanitize(&app.source_path.to_string_lossy()),
            sanitize(&app.bundle_rel_path),
        ));
    }
    to_jstring(&mut env, &out)
}

/// `NativeBridge.nativeLoadIcon(path)` — the app's icon, Base64
/// encoded: little-endian u32 width, u32 height, then RGBA pixels.
/// Returns an empty string when the app has no decodable icon.
#[no_mangle]
pub extern "system" fn Java_org_i2d64_NativeBridge_nativeLoadIcon(
    mut env: JNIEnv,
    _class: JClass,
    path: JString,
) -> jstring {
    let path = from_jstring(&mut env, &path);
    let info = match load_app_info(Path::new(&path)) {
        Ok(info) => info,
        Err(_) => return to_jstring(&mut env, ""),
    };
    let img = match info.icon {
        Some(img) => img,
        None => return to_jstring(&mut env, ""),
    };
    let mut bytes = Vec::with_capacity(8 + img.rgba.len());
    bytes.extend_from_slice(&img.width.to_le_bytes());
    bytes.extend_from_slice(&img.height.to_le_bytes());
    bytes.extend_from_slice(&img.rgba);
    to_jstring(&mut env, &base64_encode(&bytes))
}

/// Build the `key=value` inspection report shared by the details
/// screen and the launch checklist.
fn inspect_report(path: &Path) -> Result<String, String> {
    let info = load_app_info(path)?;
    let mut out = String::new();
    let kv = |out: &mut String, k: &str, v: &str| {
        out.push_str(&format!("{}={}\n", k, sanitize(v)));
    };
    kv(&mut out, "title", &info.title);
    kv(&mut out, "bundle_id", &info.bundle_id);
    kv(&mut out, "bundle_name", &info.bundle_name);
    kv(&mut out, "version", &info.version);
    kv(&mut out, "executable", &info.executable_name);
    kv(&mut out, "arch", &info.arch_badge);
    kv(&mut out, "encrypted", if info.encrypted { "yes" } else { "no" });
    kv(&mut out, "swift", if info.is_swift { "yes" } else { "no" });
    kv(&mut out, "source", &info.source_path.to_string_lossy());
    kv(&mut out, "bundle", &info.bundle_rel_path);

    let data = load_executable_bytes(path, &info)?;
    let (report, macho) = parse_main_macho(&data)?;
    kv(&mut out, "slices", &report.slices.len().to_string());
    for (i, s) in report.slices.iter().enumerate() {
        kv(
            &mut out,
            &format!("slice{}", i),
            &format!(
                "{} @{} ({} bytes)",
                s.arch_name(),
                s.offset,
                s.size
            ),
        );
    }
    kv(&mut out, "file_type", filetype_name(macho.filetype));
    kv(
        &mut out,
        "arch_name",
        i2d64_core::macho::arch_name(macho.cputype, macho.cpusubtype),
    );
    match macho.minos {
        Some((maj, min, pat)) => {
            kv(&mut out, "min_os", &format!("{}.{}.{}", maj, min, pat));
        }
        None => kv(&mut out, "min_os", "-"),
    }
    match macho.entry_point {
        Some(ep) => kv(&mut out, "entry_point", &format!("0x{:x}", ep)),
        None => kv(&mut out, "entry_point", "-"),
    }
    kv(
        &mut out,
        "segments",
        &macho.segments.len().to_string(),
    );
    for seg in &macho.segments {
        kv(
            &mut out,
            "segment",
            &format!(
                "{} vm=0x{:x}+0x{:x} file=0x{:x}+0x{:x} prot={}",
                seg.name, seg.vmaddr, seg.vmsize, seg.fileoff, seg.filesize,
                prot_string(seg.initprot)
            ),
        );
    }
    kv(&mut out, "dylibs", &macho.dylibs.len().to_string());
    for lib in &macho.dylibs {
        let mut line = lib.name.clone();
        if lib.weak {
            line.push_str(" (weak)");
        }
        if lib.reexport {
            line.push_str(" (re-export)");
        }
        kv(&mut out, "dylib", &line);
    }
    for rp in &macho.rpaths {
        kv(&mut out, "rpath", rp);
    }
    kv(
        &mut out,
        "chained_fixups",
        if macho.chained_fixups.is_some() { "yes" } else { "no" },
    );
    kv(
        &mut out,
        "exports_trie",
        if macho.exports_trie.is_some() { "yes" } else { "no" },
    );
    kv(
        &mut out,
        "code_signature",
        if macho.code_signature.is_some() { "yes" } else { "no" },
    );
    Ok(out)
}

/// `NativeBridge.nativeInspectApp(path)` — full inspection report
/// (`key=value` lines) for an `.ipa`, `.app` dir or bare Mach-O.
/// On failure returns a single `error=...` line.
#[no_mangle]
pub extern "system" fn Java_org_i2d64_NativeBridge_nativeInspectApp(
    mut env: JNIEnv,
    _class: JClass,
    path: JString,
) -> jstring {
    ensure_logger();
    let path = from_jstring(&mut env, &path);
    match inspect_report(Path::new(&path)) {
        Ok(report) => to_jstring(&mut env, &report),
        Err(e) => to_jstring(&mut env, &format!("error={}\n", sanitize(&e))),
    }
}

/// `NativeBridge.nativeLaunchCheck(path)` — readiness checklist,
/// one `LEVEL\tmessage` record per line (LEVEL = OK/WARN/FAIL).
/// This reports how far i2D64 can take the app today; it does not
/// execute guest code.
#[no_mangle]
pub extern "system" fn Java_org_i2d64_NativeBridge_nativeLaunchCheck(
    mut env: JNIEnv,
    _class: JClass,
    path: JString,
) -> jstring {
    ensure_logger();
    let path = from_jstring(&mut env, &path);
    let p = Path::new(&path);
    let mut out = String::new();
    let line = |out: &mut String, level: &str, msg: &str| {
        out.push_str(&format!("{}\t{}\n", level, sanitize(msg)));
    };
    match load_app_info(p) {
        Err(e) => {
            line(&mut out, "FAIL", &format!("cannot read app: {}", e));
        }
        Ok(info) => {
            if info.has_arm64 {
                line(&mut out, "OK", "arm64 slice present");
            } else {
                line(
                    &mut out,
                    "FAIL",
                    "no arm64 slice — i2D64 currently runs arm64 only",
                );
            }
            if info.encrypted {
                line(
                    &mut out,
                    "FAIL",
                    "FairPlay encrypted — needs a decrypted (dumped) binary",
                );
            } else {
                line(&mut out, "OK", "not encrypted");
            }
            if info.is_swift {
                line(
                    &mut out,
                    "WARN",
                    "Swift app — libswift compatibility is partial",
                );
            }
            match load_executable_bytes(p, &info) {
                Err(e) => line(&mut out, "FAIL", &format!("executable unreadable: {}", e)),
                Ok(data) => match parse_main_macho(&data) {
                    Err(e) => line(&mut out, "FAIL", &format!("Mach-O parse failed: {}", e)),
                    Ok((_report, macho)) => {
                        if macho.filetype == MH_EXECUTE || macho.filetype == MH_DYLIB {
                            line(
                                &mut out,
                                "OK",
                                &format!("{} ({} dylibs)", filetype_name(macho.filetype), macho.dylibs.len()),
                            );
                        } else {
                            line(
                                &mut out,
                                "WARN",
                                &format!("unusual file type {}", filetype_name(macho.filetype)),
                            );
                        }
                        match macho.entry_point {
                            Some(_) => line(&mut out, "OK", "entry point present"),
                            None => line(&mut out, "WARN", "no LC_MAIN/LC_UNIXTHREAD entry point"),
                        }
                        if macho.chained_fixups.is_some() {
                            line(&mut out, "OK", "chained fixups (dyld3) supported");
                        }
                        let uses_uikit = macho.dylibs.iter().any(|d| {
                            d.name.contains("UIKit") || d.name.contains("QuartzCore")
                        });
                        if uses_uikit {
                            line(
                                &mut out,
                                "WARN",
                                "links UIKit/QuartzCore — on-screen rendering is not implemented yet; the app loads and runs until it draws",
                            );
                        } else {
                            line(&mut out, "OK", "no UIKit dependency detected");
                        }
                    }
                },
            }
        }
    }
    i2d64_log::log_info!("launch check for {} done", path);
    to_jstring(&mut env, &out)
}

/// `NativeBridge.nativeGetLogs()` — buffered log lines plus the
/// traced-call ring, as plain text for the Logs screen.
#[no_mangle]
pub extern "system" fn Java_org_i2d64_NativeBridge_nativeGetLogs(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    ensure_logger();
    let mut out = String::from("== log ==\n");
    let lines = i2d64_log::recent_lines(512);
    if lines.is_empty() {
        out.push_str("(no log lines yet)\n");
    } else {
        out.push_str(&lines.join("\n"));
        out.push('\n');
    }
    let calls = i2d64_log::recent_calls();
    out.push_str("== traced guest calls ==\n");
    if calls.is_empty() {
        out.push_str("(none — enable \"Trace HLE calls\" in Settings)\n");
    } else {
        out.push_str(&calls.join("\n"));
        out.push('\n');
    }
    to_jstring(&mut env, &out)
}

/// `NativeBridge.nativeClearLogs()` — drop all buffered lines.
#[no_mangle]
pub extern "system" fn Java_org_i2d64_NativeBridge_nativeClearLogs(
    mut env: JNIEnv,
    _class: JClass,
) {
    ensure_logger();
    i2d64_log::clear_buffers();
    let _ = &mut env;
}

/// `NativeBridge.nativeCurrentSettings()` — `key=value` lines with
/// the currently applied settings.
#[no_mangle]
pub extern "system" fn Java_org_i2d64_NativeBridge_nativeCurrentSettings(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    let s = current_settings();
    let mut out = String::new();
    out.push_str(&format!("device_id={}\n", sanitize(&s.device_model_id)));
    out.push_str(&format!("auto_stub={}\n", s.auto_stub as u8));
    out.push_str(&format!("trace_hle={}\n", s.trace_hle_calls as u8));
    out.push_str(&format!("log_level={}\n", sanitize(&s.log_level)));
    to_jstring(&mut env, &out)
}

/// `NativeBridge.nativeApplySettings(deviceId, autoStub, traceHle,
/// logLevel)` — store settings in the native core and reconfigure
/// the logger. Returns `OK` plus the effective device name.
#[no_mangle]
pub extern "system" fn Java_org_i2d64_NativeBridge_nativeApplySettings(
    mut env: JNIEnv,
    _class: JClass,
    device_id: JString,
    auto_stub: jboolean,
    trace_hle: jboolean,
    log_level: JString,
) -> jstring {
    let device_id = from_jstring(&mut env, &device_id);
    let log_level = from_jstring(&mut env, &log_level);
    let effective = {
        let mut guard = settings_lock().lock().unwrap_or_else(|e| e.into_inner());
        if DEVICE_MODELS.iter().any(|m| m.id == device_id) {
            guard.device_model_id = device_id;
        }
        guard.auto_stub = auto_stub != 0;
        guard.trace_hle_calls = trace_hle != 0;
        if !log_level.is_empty() {
            guard.log_level = log_level;
        }
        guard.clone()
    };
    apply_logger(&effective);
    let model = effective.device_model();
    i2d64_log::log_info!(
        "settings applied: device={} auto_stub={} trace_hle={} log_level={}",
        model.marketing_name,
        effective.auto_stub,
        effective.trace_hle_calls,
        effective.log_level
    );
    to_jstring(
        &mut env,
        &format!(
            "OK\t{}\t{}x{}",
            sanitize(model.marketing_name),
            model.native_pixels.0,
            model.native_pixels.1
        ),
    )
}

/// Kept for internal reuse/tests: the canonical library folder name
/// the Java shell mirrors into the app's files directory.
pub fn default_library_dir(base: PathBuf) -> PathBuf {
    base.join("apps")
}
