/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! Android JNI entry points for the i2D64 shell app.
//!
//! The app (`android/`) is a thin host: it loads this library and
//! calls into Rust. The real work (Mach-O loading, HLE execution)
//! lives in `i2d64-core` / `i2d64-hle`; this crate is only the
//! boundary. It builds as a cdylib (`libi2d64_android.so`) for
//! `aarch64-linux-android` and is packaged into the APK's
//! `jniLibs/arm64-v8a/` by CI.

use std::ffi::c_void;

/// JNI version returned by `JNI_OnLoad` (JNI_VERSION_1_6).
const JNI_VERSION_1_6: i32 = 0x0001_0006;

#[no_mangle]
pub extern "system" fn JNI_OnLoad(_vm: *mut c_void, _reserved: *mut c_void) -> i32 {
    JNI_VERSION_1_6
}

/// `org.i2d64.MainActivity.nativePing()` — proves the JNI boundary
/// and the link against i2d64-core by returning the configured
/// device model's native screen width in pixels.
#[no_mangle]
pub extern "system" fn Java_org_i2d64_MainActivity_nativePing(
    _env: *mut c_void,
    _this: *mut c_void,
) -> i32 {
    let settings = i2d64_core::settings::Settings::default();
    settings.device_model().native_pixels.0 as i32
}
