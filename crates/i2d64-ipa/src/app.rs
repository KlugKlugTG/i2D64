/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! App discovery: turn an .ipa file or an extracted .app directory
//! into an [AppInfo] with everything the library UI and the launch
//! checks need (title, icon, architecture badge, cryptid, Swift
//! detection).
//!
//! Rules that matter here:
//! - The executable name comes from `CFBundleExecutable` in
//!   Info.plist; the Mach-O inside it decides the arch badge.
//! - Icon candidates are tried in `CFBundleIcons` order, then the
//!   classic `Icon*.png` / `AppIcon*.png` filename patterns.
//! - An encrypted main binary is reported, never silently accepted.

use crate::jpeg;
use crate::plist::{self, Value as PlistValue};
use crate::png::{self, Image};
use crate::zip::ZipArchive;
use i2d64_core::macho::{parse_fat_slices, ArchReport, MachO};
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppError {
    Io(String),
    BadZip(String),
    NoAppBundle,
    NoInfoPlist,
    BadInfoPlist(String),
    NoExecutable,
    BadExecutable(String),
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AppError::Io(m) => write!(f, "I/O error: {m}"),
            AppError::BadZip(m) => write!(f, "bad IPA: {m}"),
            AppError::NoAppBundle => write!(f, "no .app bundle found"),
            AppError::NoInfoPlist => write!(f, "no Info.plist in app bundle"),
            AppError::BadInfoPlist(m) => write!(f, "bad Info.plist: {m}"),
            AppError::NoExecutable => write!(f, "Info.plist has no CFBundleExecutable"),
            AppError::BadExecutable(m) => write!(f, "bad executable: {m}"),
        }
    }
}

impl std::error::Error for AppError {}

/// Everything the library screen and launch checks need about an app.
#[derive(Debug, Clone, PartialEq)]
pub struct AppInfo {
    pub title: String,
    pub bundle_id: String,
    pub bundle_name: String,
    pub version: String,
    pub executable_name: String,
    /// Architecture badge text: "arm64", "arm32", "arm64 + arm32".
    pub arch_badge: String,
    pub has_arm64: bool,
    pub has_arm32: bool,
    pub encrypted: bool,
    pub is_swift: bool,
    /// Decoded icon (RGBA), scaled down for display when large.
    pub icon: Option<Image>,
    /// Where this app came from (directory or .ipa path).
    pub source_path: PathBuf,
    /// `Payload/<X>.app` inside an IPA, or the .app dir itself.
    pub bundle_rel_path: String,
}

const MAX_IPA_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MAX_ENTRY_BYTES: usize = 512 * 1024 * 1024;
const MAX_ICON_BYTES: usize = 64 * 1024 * 1024;

/// Decode an icon image (PNG/CgBI or JPEG) and shrink it for the UI.
fn decode_icon(data: &[u8]) -> Option<Image> {
    let image = png::decode(data).ok().or_else(|| jpeg::decode(data).ok())?;
    Some(image.scaled(256))
}

/// Pick the best icon file name from Info.plist + directory listing.
fn icon_candidates(info: &PlistValue, available: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let push = |out: &mut Vec<String>, name: &str| {
        if !name.is_empty() && !out.iter().any(|n| n == name) {
            out.push(name.to_string());
        }
    };
    // CFBundleIcons -> CFBundlePrimaryIcon -> CFBundleIconFiles.
    if let Some(icons) = info.get("CFBundleIcons") {
        if let Some(primary) = icons.get("CFBundlePrimaryIcon") {
            if let Some(files) = primary.get("CFBundleIconFiles").and_then(|v| v.as_array()) {
                for f in files.iter().rev() {
                    if let Some(s) = f.as_str() {
                        push(&mut out, s);
                    }
                }
            }
        }
    }
    if let Some(files) = info.get("CFBundleIconFiles").and_then(|v| v.as_array()) {
        for f in files.iter().rev() {
            if let Some(s) = f.as_str() {
                push(&mut out, s);
            }
        }
    }
    if let Some(s) = info.get("CFBundleIconFile").and_then(|v| v.as_str()) {
        push(&mut out, s);
    }
    // Filename patterns, preferring larger (@3x/@2x) variants.
    let mut patterned: Vec<&String> = available
        .iter()
        .filter(|n| {
            let lower = n.to_ascii_lowercase();
            (lower.starts_with("appicon") || lower.starts_with("icon"))
                && (lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg"))
        })
        .collect();
    patterned.sort_by_key(|n| {
        let lower = n.to_ascii_lowercase();
        if lower.contains("@3x") {
            0
        } else if lower.contains("@2x") {
            1
        } else {
            2
        }
    });
    for n in patterned {
        push(&mut out, n);
    }
    out
}

fn fill_from_info(info: &AppInfo, plist: &PlistValue) -> AppInfo {
    let mut info = info.clone();
    let get_str = |key: &str| plist.get(key).and_then(|v| v.as_str()).map(|s| s.to_string());
    if let Some(name) = get_str("CFBundleDisplayName").or_else(|| get_str("CFBundleName")) {
        info.title = name;
    }
    if let Some(id) = get_str("CFBundleIdentifier") {
        info.bundle_id = id;
    }
    if let Some(name) = get_str("CFBundleName") {
        info.bundle_name = name;
    }
    if let Some(v) = get_str("CFBundleShortVersionString")
        .or_else(|| get_str("CFBundleVersion"))
    {
        info.version = v;
    }
    info
}

fn analyze_executable(data: &[u8]) -> Result<(ArchReport, bool, bool), AppError> {
    // Handles fat containers: badge from all slices, details from the
    // preferred (arm64) slice.
    let slices =
        parse_fat_slices(data).map_err(|e| AppError::BadExecutable(e.to_string()))?;
    let report = ArchReport { slices };
    let slice = report
        .preferred_slice()
        .or_else(|| report.slices.first().copied())
        .ok_or_else(|| AppError::BadExecutable("no Mach-O slices".to_string()))?;
    let start = slice.offset as usize;
    let end = start + slice.size as usize;
    let slice_data = data
        .get(start..end)
        .ok_or_else(|| AppError::BadExecutable("slice out of bounds".to_string()))?;
    let macho = MachO::parse(slice_data)
        .map_err(|e| AppError::BadExecutable(e.to_string()))?;
    let encrypted = macho.is_encrypted();
    let swift = macho.looks_like_swift(slice_data);
    Ok((report, encrypted, swift))
}

/// Scan an extracted .app directory.
pub fn scan_app_dir(app_dir: &Path) -> Result<AppInfo, AppError> {
    let info_bytes = std::fs::read(app_dir.join("Info.plist"))
        .map_err(|_| AppError::NoInfoPlist)?;
    let plist = plist::parse(&info_bytes)
        .map_err(|e| AppError::BadInfoPlist(e.to_string()))?;
    let executable_name = plist
        .get("CFBundleExecutable")
        .and_then(|v| v.as_str())
        .ok_or(AppError::NoExecutable)?
        .to_string();
    let exec_path = app_dir.join(&executable_name);
    let exec_data = std::fs::read(&exec_path)
        .map_err(|e| AppError::BadExecutable(format!("{executable_name}: {e}")))?;
    let (report, encrypted, swift) = analyze_executable(&exec_data)?;

    let mut available: Vec<String> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(app_dir) {
        for entry in rd.flatten() {
            if let Some(name) = entry.file_name().to_str() {
                available.push(name.to_string());
            }
        }
    }
    let mut icon = None;
    for candidate in icon_candidates(&plist, &available) {
        // Plist icon names may omit the extension or @scale suffix.
        for name in icon_name_variants(&candidate) {
            if let Ok(bytes) = std::fs::read(app_dir.join(&name)) {
                if bytes.len() <= MAX_ICON_BYTES {
                    if let Some(img) = decode_icon(&bytes) {
                        icon = Some(img);
                        break;
                    }
                }
            }
        }
        if icon.is_some() {
            break;
        }
    }

    let mut info = AppInfo {
        title: executable_name.clone(),
        bundle_id: String::new(),
        bundle_name: executable_name.clone(),
        version: String::new(),
        executable_name,
        arch_badge: report.badge().to_string(),
        has_arm64: report.has_arm64(),
        has_arm32: report.has_arm32(),
        encrypted,
        is_swift: swift,
        icon,
        source_path: app_dir.to_path_buf(),
        bundle_rel_path: app_dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default(),
    };
    info = fill_from_info(&info, &plist);
    Ok(info)
}

fn icon_name_variants(candidate: &str) -> Vec<String> {
    let mut out = vec![candidate.to_string()];
    let has_ext = candidate.rsplit('.').next().is_some_and(|ext| {
        !ext.contains('/') && ext.len() <= 5 && !candidate.ends_with('/')
    });
    if !has_ext {
        for ext in [".png", "@2x.png", "@3x.png", ".jpg", "@2x.jpg", "@3x.jpg"] {
            out.push(format!("{candidate}{ext}"));
        }
    }
    out
}

/// Scan an .ipa file. The whole archive is read into memory (IPAs
/// are user-chosen files picked in a file browser; 4 GiB cap).
pub fn scan_ipa(ipa_path: &Path) -> Result<AppInfo, AppError> {
    let metadata = std::fs::metadata(ipa_path)
        .map_err(|e| AppError::Io(e.to_string()))?;
    if metadata.len() > MAX_IPA_BYTES {
        return Err(AppError::BadZip("IPA larger than 4 GiB".to_string()));
    }
    let data = std::fs::read(ipa_path).map_err(|e| AppError::Io(e.to_string()))?;
    scan_ipa_bytes(&data, ipa_path.to_path_buf())
}

pub fn scan_ipa_bytes(data: &[u8], source_path: PathBuf) -> Result<AppInfo, AppError> {
    let archive = ZipArchive::new(data).map_err(|e| AppError::BadZip(e.to_string()))?;
    // Find Payload/<name>.app/Info.plist (shallowest match wins).
    let mut best: Option<String> = None;
    for name in archive.entry_names() {
        if let Some(rest) = name.strip_prefix("Payload/") {
            if let Some(app) = rest.strip_suffix("/Info.plist") {
                if app.ends_with(".app") && !app.contains('/') {
                    let candidate = format!("Payload/{app}/Info.plist");
                    if best.is_none() || candidate.len() < best.as_ref().unwrap().len() {
                        best = Some(candidate);
                    }
                }
            }
        }
    }
    let info_path = best.ok_or(AppError::NoAppBundle)?;
    let app_prefix = info_path
        .strip_suffix("/Info.plist")
        .unwrap()
        .to_string();
    let info_bytes = archive
        .read_entry(&info_path, MAX_ICON_BYTES)
        .map_err(|e| AppError::BadZip(e.to_string()))?;
    let plist = plist::parse(&info_bytes)
        .map_err(|e| AppError::BadInfoPlist(e.to_string()))?;
    let executable_name = plist
        .get("CFBundleExecutable")
        .and_then(|v| v.as_str())
        .ok_or(AppError::NoExecutable)?
        .to_string();
    let exec_path = format!("{app_prefix}/{executable_name}");
    let exec_data = archive
        .read_entry(&exec_path, MAX_ENTRY_BYTES)
        .map_err(|e| AppError::BadZip(e.to_string()))?;
    let (report, encrypted, swift) = analyze_executable(&exec_data)?;

    let available: Vec<String> = archive
        .entry_names()
        .filter_map(|n| {
            n.strip_prefix(&format!("{app_prefix}/"))
                .and_then(|rest| rest.split('/').next())
                .map(|s| s.to_string())
        })
        .collect();
    let mut icon = None;
    for candidate in icon_candidates(&plist, &available) {
        for name in icon_name_variants(&candidate) {
            let path = format!("{app_prefix}/{name}");
            if let Ok(bytes) = archive.read_entry(&path, MAX_ICON_BYTES) {
                if let Some(img) = decode_icon(&bytes) {
                    icon = Some(img);
                    break;
                }
            }
        }
        if icon.is_some() {
            break;
        }
    }

    let mut info = AppInfo {
        title: executable_name.clone(),
        bundle_id: String::new(),
        bundle_name: executable_name.clone(),
        version: String::new(),
        executable_name,
        arch_badge: report.badge().to_string(),
        has_arm64: report.has_arm64(),
        has_arm32: report.has_arm32(),
        encrypted,
        is_swift: swift,
        icon,
        source_path,
        bundle_rel_path: app_prefix,
    };
    info = fill_from_info(&info, &plist);
    Ok(info)
}

/// Scan a directory for apps: direct `.app` children, `.ipa` files,
/// and one level of nesting (a folder the user picked may contain
/// subfolders). Failures per-item are collected, not fatal.
pub fn scan_directory(dir: &Path) -> (Vec<AppInfo>, Vec<(PathBuf, AppError)>) {
    let mut apps = Vec::new();
    let mut errors = Vec::new();
    let mut stack: Vec<PathBuf> = vec![dir.to_path_buf()];
    let mut depth = 0usize;
    while let Some(current) = stack.pop() {
        let entries: Vec<PathBuf> = match std::fs::read_dir(&current) {
            Ok(rd) => rd.flatten().map(|e| e.path()).collect(),
            Err(_) => continue,
        };
        for path in entries {
            let is_dir = path.is_dir();
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if is_dir && ext == "app" {
                match scan_app_dir(&path) {
                    Ok(info) => apps.push(info),
                    Err(e) => errors.push((path, e)),
                }
            } else if !is_dir && ext == "ipa" {
                match scan_ipa(&path) {
                    Ok(info) => apps.push(info),
                    Err(e) => errors.push((path, e)),
                }
            } else if is_dir && depth < 2 {
                stack.push(path);
            }
        }
        depth += 1;
        if depth > 8 {
            break;
        }
    }
    apps.sort_by(|a, b| a.title.to_ascii_lowercase().cmp(&b.title.to_ascii_lowercase()));
    (apps, errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_macho(archs: &[(u32, u32)], cryptid: u32) -> Vec<u8> {
        // Fat header + thin arm64 Mach-O built by hand.
        let mut thin = Vec::new();
        let magic: u32 = 0xfeedfacf;
        thin.extend_from_slice(&magic.to_le_bytes());
        thin.extend_from_slice(&0x0100_000cu32.to_le_bytes()); // arm64
        thin.extend_from_slice(&0u32.to_le_bytes());
        thin.extend_from_slice(2u32.to_le_bytes()); // MH_EXECUTE
        thin.extend_from_slice(&[0u8; 4]); // ncmds
        thin.extend_from_slice(&[0u8; 4]); // sizeofcmds
        thin.extend_from_slice(&[0u8; 4]); // flags
        thin.extend_from_slice(&[0u8; 4]); // reserved
        if cryptid != 0 {
            // Append LC_ENCRYPTION_INFO_64 (cmd 0x2C, size 24).
            thin.extend_from_slice(&0x2cu32.to_le_bytes());
            thin.extend_from_slice(&24u32.to_le_bytes());
            thin.extend_from_slice(&0u32.to_le_bytes()); // cryptoff
            thin.extend_from_slice(&0x1000u32.to_le_bytes()); // cryptsize
            thin.extend_from_slice(&cryptid.to_le_bytes());
            thin.extend_from_slice(&0u32.to_le_bytes()); // pad
            // Patch ncmds/sizeofcmds.
            thin[16..20].copy_from_slice(&1u32.to_le_bytes());
            thin[20..24].copy_from_slice(&24u32.to_le_bytes());
        }
        if archs.len() == 1 {
            thin
        } else {
            let mut fat = Vec::new();
            fat.extend_from_slice(&0xcafebabeu32.to_be_bytes());
            fat.extend_from_slice(&(archs.len() as u32).to_be_bytes());
            let mut offset = 8 + archs.len() * 20;
            for &(cputype, cpusub) in archs {
                fat.extend_from_slice(&cputype.to_be_bytes());
                fat.extend_from_slice(&cpusub.to_be_bytes());
                fat.extend_from_slice(&(offset as u32).to_be_bytes());
                fat.extend_from_slice(&(thin.len() as u32).to_be_bytes());
                fat.extend_from_slice(&12u32.to_be_bytes()); // align 2^12
                offset += thin.len();
            }
            fat.extend_from_slice(&thin);
            fat
        }
    }

    #[test]
    fn arch_badges() {
        let arm64 = synthetic_macho(&[(0x0100_000c, 0)], 0);
        let (report, encrypted, _) = analyze_executable(&arm64).unwrap();
        assert_eq!(report.badge(), "arm64");
        assert!(report.has_arm64 && !encrypted);

        let fat = synthetic_macho(&[(0x0100_000c, 0), (12, 9)], 0);
        let (report, _, _) = analyze_executable(&fat).unwrap();
        assert_eq!(report.badge(), "arm64 + arm32");

        let enc = synthetic_macho(&[(0x0100_000c, 0)], 1);
        let (_, encrypted, _) = analyze_executable(&enc).unwrap();
        assert!(encrypted);
    }

    #[test]
    fn scan_app_dir_end_to_end() {
        let dir = std::env::temp_dir().join(format!("i2d64-test-{}", std::process::id()));
        let app = dir.join("Test.app");
        std::fs::create_dir_all(&app).unwrap();
        let plist_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>TestApp</string>
<key>CFBundleDisplayName</key><string>Test App</string>
<key>CFBundleIdentifier</key><string>com.example.test</string>
<key>CFBundleVersion</key><string>1.0</string>
</dict></plist>"#;
        std::fs::write(app.join("Info.plist"), plist_xml).unwrap();
        std::fs::write(app.join("TestApp"), synthetic_macho(&[(0x0100_000c, 0)], 0)).unwrap();
        let info = scan_app_dir(&app).unwrap();
        assert_eq!(info.title, "Test App");
        assert_eq!(info.bundle_id, "com.example.test");
        assert_eq!(info.arch_badge, "arm64");
        assert!(!info.encrypted);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
