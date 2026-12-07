/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! CoreFoundation (`CoreFoundation.framework`) and Foundation
//! (`Foundation.framework`) high-level emulation.

use crate::objc::{msg_send_1, MethodImp};
use crate::{guest_read_u64, guest_strdup, guest_string, guest_write_u64, guest_write_u32};
use i2d64_core::abi::{HostFn, Regs};
use i2d64_core::env::Environment;
use i2d64_core::mem::GuestUSize;
use i2d64_core::memory::guest_malloc;
use i2d64_log::log_info;
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct RegisteredTimer {
    pub timer_obj: GuestUSize,
    pub target: GuestUSize,
    pub selector: String,
    pub interval: f64,
    pub repeats: bool,
}

pub struct FoundationState {
    pub main_bundle: GuestUSize,
    pub file_manager: GuestUSize,
    pub user_defaults: GuestUSize,
    pub notification_center: GuestUSize,
    pub main_run_loop: GuestUSize,
    pub process_info: GuestUSize,
    pub main_thread: GuestUSize,
    pub bundle_path: String,
    pub sandbox_home: String,
    pub bundle_id: String,
    pub bundle_version: String,
    pub executable_name: String,
    pub defaults_kv: HashMap<String, GuestUSize>,
    pub timers: Vec<RegisteredTimer>,
    pub cstr_cache: HashMap<String, GuestUSize>,
}

impl FoundationState {
    pub fn new() -> Self {
        Self {
            main_bundle: 0,
            file_manager: 0,
            user_defaults: 0,
            notification_center: 0,
            main_run_loop: 0,
            process_info: 0,
            main_thread: 0,
            bundle_path: "/App.app".to_string(),
            sandbox_home: "/tmp".to_string(),
            bundle_id: "org.i2d64.guest".to_string(),
            bundle_version: "1.0".to_string(),
            executable_name: "App".to_string(),
            defaults_kv: HashMap::new(),
            timers: Vec::new(),
            cstr_cache: HashMap::new(),
        }
    }

    pub fn intern_cstr(&mut self, s: &str) -> GuestUSize {
        if let Some(&p) = self.cstr_cache.get(s) {
            return p;
        }
        let p = guest_strdup(s);
        self.cstr_cache.insert(s.to_string(), p);
        p
    }
}

/// Configure bundle & sandbox paths before running `main`.
pub fn configure_bundle(
    env: &mut Environment,
    bundle_dir: &str,
    sandbox_home: &str,
    bundle_id: &str,
    version: &str,
    exec_name: &str,
) {
    let f = &mut crate::state(env).foundation;
    f.bundle_path = bundle_dir.to_string();
    f.sandbox_home = sandbox_home.to_string();
    if !bundle_id.is_empty() {
        f.bundle_id = bundle_id.to_string();
    }
    if !version.is_empty() {
        f.bundle_version = version.to_string();
    }
    if !exec_name.is_empty() {
        f.executable_name = exec_name.to_string();
    }
}

/// Tick any active `NSTimer`s on the main runloop.
pub fn tick_timers(env: &mut Environment) {
    let timers: Vec<(GuestUSize, GuestUSize, String, bool)> = crate::state(env)
        .foundation
        .timers
        .iter()
        .map(|t| (t.timer_obj, t.target, t.selector.clone(), t.repeats))
        .collect();
    crate::state(env).foundation.timers.retain(|t| t.repeats);
    for (timer_obj, target, sel, _) in timers {
        if target != 0 && !sel.is_empty() {
            let _ = msg_send_1(env, target, &sel, timer_obj);
        }
    }
}

// ---------------------------------------------------------------------------
// NSString / NSMutableString / CFString
// ---------------------------------------------------------------------------

fn hm_nsstring_with_utf8(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let cstr = regs.x[2];
    let text = unsafe { guest_string(cstr) }.unwrap_or_default();
    let ns = crate::state(env).objc.alloc_nsstring(&text);
    regs.set_ret_int(ns);
}

fn hm_nsstring_empty(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let ns = crate::state(env).objc.alloc_nsstring("");
    regs.set_ret_int(ns);
}

fn hm_nsstring_with_format(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let fmt_ptr = regs.x[2];
    let fmt = crate::state(env)
        .objc
        .read_nsstring(fmt_ptr)
        .unwrap_or_default();
    let ns = crate::state(env).objc.alloc_nsstring(&fmt);
    regs.set_ret_int(ns);
}

fn hm_nsstring_utf8(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let text = crate::state(env)
        .objc
        .read_nsstring(recv)
        .unwrap_or_default();
    let cstr = crate::state(env).foundation.intern_cstr(&text);
    regs.set_ret_int(cstr);
}

fn hm_nsstring_length(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let len = crate::state(env)
        .objc
        .read_nsstring(recv)
        .map(|s| s.encode_utf16().count())
        .unwrap_or(0);
    regs.set_ret_int(len as u64);
}

fn hm_nsstring_is_equal(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let other = regs.x[2];
    if recv == other {
        regs.set_ret_int(1);
        return;
    }
    let a = crate::state(env).objc.read_nsstring(recv);
    let b = crate::state(env).objc.read_nsstring(other);
    regs.set_ret_int((a.is_some() && a == b) as u64);
}

fn hm_nsstring_append(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let other = regs.x[2];
    let a = crate::state(env)
        .objc
        .read_nsstring(recv)
        .unwrap_or_default();
    let b = crate::state(env)
        .objc
        .read_nsstring(other)
        .unwrap_or_default();
    let ns = crate::state(env).objc.alloc_nsstring(&format!("{a}{b}"));
    regs.set_ret_int(ns);
}

fn hm_nsstring_append_path(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let other = regs.x[2];
    let a = crate::state(env)
        .objc
        .read_nsstring(recv)
        .unwrap_or_default();
    let b = crate::state(env)
        .objc
        .read_nsstring(other)
        .unwrap_or_default();
    let joined = if a.ends_with('/') || a.is_empty() {
        format!("{a}{b}")
    } else {
        format!("{a}/{b}")
    };
    let ns = crate::state(env).objc.alloc_nsstring(&joined);
    regs.set_ret_int(ns);
}

fn hm_nsstring_delete_last_path(
    env: &mut Environment,
    regs: &mut Regs,
    recv: GuestUSize,
    _sel: &str,
) {
    let a = crate::state(env)
        .objc
        .read_nsstring(recv)
        .unwrap_or_default();
    let parent = std::path::Path::new(&a)
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let ns = crate::state(env).objc.alloc_nsstring(&parent);
    regs.set_ret_int(ns);
}

fn hm_nsstring_last_path(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let a = crate::state(env)
        .objc
        .read_nsstring(recv)
        .unwrap_or_default();
    let name = std::path::Path::new(&a)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let ns = crate::state(env).objc.alloc_nsstring(&name);
    regs.set_ret_int(ns);
}

fn hm_nsstring_data_using_encoding(
    env: &mut Environment,
    regs: &mut Regs,
    recv: GuestUSize,
    _sel: &str,
) {
    let text = crate::state(env)
        .objc
        .read_nsstring(recv)
        .unwrap_or_default();
    let data_obj = alloc_nsdata(env, text.as_bytes());
    regs.set_ret_int(data_obj);
}

// ---------------------------------------------------------------------------
// NSData / NSMutableData
// ---------------------------------------------------------------------------

pub fn alloc_nsdata(env: &mut Environment, bytes: &[u8]) -> GuestUSize {
    let obj = crate::state(env).objc.alloc_object("NSData");
    let buf = guest_malloc(bytes.len().max(1) as GuestUSize).to_bits();
    if buf != 0 && !bytes.is_empty() {
        unsafe { crate::guest_write(buf, bytes) };
    }
    if let Some(entry) = crate::state(env).objc.objects.get_mut(&obj) {
        entry.props.insert("bytes_ptr".to_string(), buf);
        entry.props.insert("length".to_string(), bytes.len() as u64);
        entry.bytes_val = bytes.to_vec();
    }
    obj
}

fn hm_nsdata_with_bytes(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let ptr = regs.x[2];
    let len = regs.x[3] as usize;
    let bytes = if ptr != 0 && len > 0 && len <= 256 * 1024 * 1024 {
        unsafe { crate::guest_read(ptr, len) }
    } else {
        Vec::new()
    };
    let obj = alloc_nsdata(env, &bytes);
    regs.set_ret_int(obj);
}

fn hm_nsdata_with_file(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let path_ns = regs.x[2];
    let path = crate::state(env)
        .objc
        .read_nsstring(path_ns)
        .unwrap_or_default();
    if let Ok(bytes) = std::fs::read(&path) {
        let obj = alloc_nsdata(env, &bytes);
        regs.set_ret_int(obj);
    } else {
        regs.set_ret_int(0);
    }
}

fn hm_nsdata_bytes(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let ptr = crate::state(env)
        .objc
        .objects
        .get(&recv)
        .and_then(|o| o.props.get("bytes_ptr").copied())
        .unwrap_or(0);
    regs.set_ret_int(ptr);
}

fn hm_nsdata_length(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let len = crate::state(env)
        .objc
        .objects
        .get(&recv)
        .and_then(|o| o.props.get("length").copied())
        .unwrap_or(0);
    regs.set_ret_int(len);
}

// ---------------------------------------------------------------------------
// NSArray / NSMutableArray & NSDictionary / NSMutableDictionary
// ---------------------------------------------------------------------------

fn hm_nsarray_new(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let arr = crate::state(env).objc.alloc_object("NSMutableArray");
    regs.set_ret_int(arr);
}

fn hm_nsarray_with_object(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let item = regs.x[2];
    let arr = crate::state(env).objc.alloc_object("NSMutableArray");
    if item != 0 {
        if let Some(o) = crate::state(env).objc.objects.get_mut(&arr) {
            o.array_val.push(item);
        }
    }
    regs.set_ret_int(arr);
}

fn hm_nsarray_with_objects_count(
    env: &mut Environment,
    regs: &mut Regs,
    _recv: GuestUSize,
    _sel: &str,
) {
    let ptr = regs.x[2];
    let count = (regs.x[3] as usize).min(4096);
    let arr = crate::state(env).objc.alloc_object("NSMutableArray");
    let mut items = Vec::with_capacity(count);
    if ptr != 0 {
        for i in 0..count {
            let v = unsafe { guest_read_u64(ptr + (i as GuestUSize) * 8) };
            items.push(v);
        }
    }
    if let Some(o) = crate::state(env).objc.objects.get_mut(&arr) {
        o.array_val = items;
    }
    regs.set_ret_int(arr);
}

fn hm_nsarray_count(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let c = crate::state(env)
        .objc
        .objects
        .get(&recv)
        .map(|o| o.array_val.len())
        .unwrap_or(0);
    regs.set_ret_int(c as u64);
}

fn hm_nsarray_object_at(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let idx = regs.x[2] as usize;
    let val = crate::state(env)
        .objc
        .objects
        .get(&recv)
        .and_then(|o| o.array_val.get(idx).copied())
        .unwrap_or(0);
    regs.set_ret_int(val);
}

fn hm_nsarray_add(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let item = regs.x[2];
    if item != 0 {
        if let Some(o) = crate::state(env).objc.objects.get_mut(&recv) {
            o.array_val.push(item);
        }
    }
    regs.set_ret_int(0);
}

fn hm_nsdict_new(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let d = crate::state(env).objc.alloc_object("NSMutableDictionary");
    regs.set_ret_int(d);
}

fn hm_nsdict_object_for_key(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let key_ptr = regs.x[2];
    let key = crate::state(env)
        .objc
        .read_nsstring(key_ptr)
        .unwrap_or_else(|| format!("{:#x}", key_ptr));
    let val = crate::state(env)
        .objc
        .objects
        .get(&recv)
        .and_then(|o| o.dict_val.get(&key).copied())
        .unwrap_or(0);
    regs.set_ret_int(val);
}

fn hm_nsdict_set_object(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let val = regs.x[2];
    let key_ptr = regs.x[3];
    let key = crate::state(env)
        .objc
        .read_nsstring(key_ptr)
        .unwrap_or_else(|| format!("{:#x}", key_ptr));
    if let Some(o) = crate::state(env).objc.objects.get_mut(&recv) {
        o.dict_val.insert(key, val);
    }
    regs.set_ret_int(0);
}

// ---------------------------------------------------------------------------
// NSNumber
// ---------------------------------------------------------------------------

fn hm_nsnumber_int(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let val = regs.x[2];
    let n = crate::state(env).objc.alloc_object("NSNumber");
    if let Some(o) = crate::state(env).objc.objects.get_mut(&n) {
        o.props.insert("int".to_string(), val);
        o.props
            .insert("double".to_string(), (val as i64 as f64).to_bits());
    }
    regs.set_ret_int(n);
}

fn hm_nsnumber_float(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let f = f32::from_bits(regs.v[0][0] as u32) as f64;
    let n = crate::state(env).objc.alloc_object("NSNumber");
    if let Some(o) = crate::state(env).objc.objects.get_mut(&n) {
        o.props.insert("int".to_string(), f as i64 as u64);
        o.props.insert("double".to_string(), f.to_bits());
    }
    regs.set_ret_int(n);
}

fn hm_nsnumber_double(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let d = f64::from_bits(regs.v[0][0]);
    let n = crate::state(env).objc.alloc_object("NSNumber");
    if let Some(o) = crate::state(env).objc.objects.get_mut(&n) {
        o.props.insert("int".to_string(), d as i64 as u64);
        o.props.insert("double".to_string(), d.to_bits());
    }
    regs.set_ret_int(n);
}

fn hm_nsnumber_get_int(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let v = crate::state(env)
        .objc
        .objects
        .get(&recv)
        .and_then(|o| o.props.get("int").copied())
        .unwrap_or(0);
    regs.set_ret_int(v);
}

fn hm_nsnumber_get_float(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let bits = crate::state(env)
        .objc
        .objects
        .get(&recv)
        .and_then(|o| o.props.get("double").copied())
        .unwrap_or(0);
    let f = f64::from_bits(bits) as f32;
    regs.set_ret_f32(f);
}

fn hm_nsnumber_get_double(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let bits = crate::state(env)
        .objc
        .objects
        .get(&recv)
        .and_then(|o| o.props.get("double").copied())
        .unwrap_or(0);
    regs.set_ret_f64(f64::from_bits(bits));
}

// ---------------------------------------------------------------------------
// NSBundle & NSFileManager & NSUserDefaults
// ---------------------------------------------------------------------------

fn hm_nsbundle_main(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let b = crate::state(env).foundation.main_bundle;
    regs.set_ret_int(b);
}

fn hm_nsbundle_with_path(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, sel: &str) {
    let path_ns = regs.x[2];
    let path = crate::state(env)
        .objc
        .read_nsstring(path_ns)
        .unwrap_or_default();
    let b = if sel.starts_with("init") && recv != 0 {
        recv
    } else {
        crate::state(env).objc.alloc_object("NSBundle")
    };
    if let Some(o) = crate::state(env).objc.objects.get_mut(&b) {
        o.str_val = Some(path);
    }
    regs.set_ret_int(b);
}

fn hm_nsbundle_load(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let bpath = crate::state(env)
        .objc
        .objects
        .get(&recv)
        .and_then(|o| o.str_val.clone())
        .unwrap_or_else(|| crate::state(env).foundation.bundle_path.clone());
    let dir = std::path::Path::new(&bpath);
    if dir.is_dir() {
        let stem = dir
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let candidate = dir.join(&stem);
        if candidate.is_file() {
            if let Ok(bytes) = std::fs::read(&candidate) {
                let opts = i2d64_core::loader::LoadOptions {
                    patch_code: true,
                    app_bundle: env.app_bundle.clone().or_else(|| Some(dir.to_path_buf())),
                };
                if let Ok(idx) = i2d64_core::loader::load_dylib(env, &candidate, &bytes, &opts) {
                    crate::objc::run_pending_objc_loads(env);
                    let inits = env
                        .images
                        .get(idx)
                        .map(|i| i.init_functions.clone())
                        .unwrap_or_default();
                    for func in inits {
                        let mut iregs = Regs::new();
                        let stack_top = env.threads.current_stack_top();
                        let _ = i2d64_core::abi::call_guest_function(
                            env,
                            func,
                            &mut iregs,
                            &[],
                            stack_top,
                        );
                    }
                }
            }
        }
    }
    regs.set_ret_int(1);
}

fn hm_nsbundle_principal_class(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let bpath = crate::state(env)
        .objc
        .objects
        .get(&recv)
        .and_then(|o| o.str_val.clone())
        .unwrap_or_default();
    let stem = std::path::Path::new(&bpath)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "NSObject".to_string());
    let cls = crate::state(env).objc.ensure_class(&stem, Some("NSObject"));
    regs.set_ret_int(cls);
}

fn hm_nsbundle_class_named(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let name_ns = regs.x[2];
    let name = crate::state(env)
        .objc
        .read_nsstring(name_ns)
        .unwrap_or_else(|| "NSObject".to_string());
    let cls = crate::state(env).objc.ensure_class(&name, Some("NSObject"));
    regs.set_ret_int(cls);
}

fn hm_nsbundle_path(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let p = crate::state(env)
        .objc
        .objects
        .get(&recv)
        .and_then(|o| o.str_val.clone())
        .unwrap_or_else(|| crate::state(env).foundation.bundle_path.clone());
    let ns = crate::state(env).objc.alloc_nsstring(&p);
    regs.set_ret_int(ns);
}

fn hm_nsbundle_id(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let id = crate::state(env).foundation.bundle_id.clone();
    let ns = crate::state(env).objc.alloc_nsstring(&id);
    regs.set_ret_int(ns);
}

fn hm_nsbundle_exec_path(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let p = {
        let f = &crate::state(env).foundation;
        format!("{}/{}", f.bundle_path, f.executable_name)
    };
    let ns = crate::state(env).objc.alloc_nsstring(&p);
    regs.set_ret_int(ns);
}

fn hm_nsbundle_path_for_resource(
    env: &mut Environment,
    regs: &mut Regs,
    _recv: GuestUSize,
    sel: &str,
) {
    let name_ns = regs.x[2];
    let ext_ns = regs.x[3];
    let subdir_ns = if sel.contains("inDirectory:") { regs.x[4] } else { 0 };
    let name = crate::state(env)
        .objc
        .read_nsstring(name_ns)
        .unwrap_or_default();
    let ext = crate::state(env)
        .objc
        .read_nsstring(ext_ns)
        .unwrap_or_default();
    let subdir = if subdir_ns != 0 {
        crate::state(env).objc.read_nsstring(subdir_ns).unwrap_or_default()
    } else {
        String::new()
    };
    let bundle = crate::state(env).foundation.bundle_path.clone();
    let filename = if ext.is_empty() {
        name.clone()
    } else {
        format!("{name}.{ext}")
    };
    let base_dir = if subdir.is_empty() {
        bundle.clone()
    } else {
        format!("{bundle}/{subdir}")
    };
    let full = format!("{base_dir}/{filename}");
    if std::path::Path::new(&bundle).is_dir() {
        let candidates = [
            full.clone(),
            format!("{base_dir}/{name}@2x.{ext}"),
            format!("{base_dir}/{name}@3x.{ext}"),
            format!("{bundle}/Base.lproj/{filename}"),
            format!("{bundle}/en.lproj/{filename}"),
        ];
        for cand in &candidates {
            if std::path::Path::new(cand).exists() {
                let ns = crate::state(env).objc.alloc_nsstring(cand);
                regs.set_ret_int(ns);
                return;
            }
        }
    }
    let ns = crate::state(env).objc.alloc_nsstring(&full);
    regs.set_ret_int(ns);
}

fn hm_nsbundle_info_key(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let key_ns = regs.x[2];
    let key = crate::state(env).objc.read_nsstring(key_ns).unwrap_or_default();
    hm_nsbundle_info_dict(env, regs, recv, "infoDictionary");
    let dict = regs.x[0];
    let val = crate::state(env)
        .objc
        .objects
        .get(&dict)
        .and_then(|o| o.dict_val.get(&key).copied())
        .unwrap_or(0);
    regs.set_ret_int(val);
}

fn hm_nsbundle_url_for_resource(
    env: &mut Environment,
    regs: &mut Regs,
    recv: GuestUSize,
    sel: &str,
) {
    hm_nsbundle_path_for_resource(env, regs, recv, sel);
    let path_ns = regs.x[0];
    let url = crate::state(env).objc.alloc_object("NSURL");
    if let Some(o) = crate::state(env).objc.objects.get_mut(&url) {
        o.props.insert("path".to_string(), path_ns);
    }
    regs.set_ret_int(url);
}

fn hm_nsbundle_info_dict(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let d = crate::state(env).objc.alloc_object("NSMutableDictionary");
    let id = crate::state(env).foundation.bundle_id.clone();
    let ver = crate::state(env).foundation.bundle_version.clone();
    let exec = crate::state(env).foundation.executable_name.clone();
    let id_ns = crate::state(env).objc.alloc_nsstring(&id);
    let ver_ns = crate::state(env).objc.alloc_nsstring(&ver);
    let exec_ns = crate::state(env).objc.alloc_nsstring(&exec);
    if let Some(o) = crate::state(env).objc.objects.get_mut(&d) {
        o.dict_val
            .insert("CFBundleIdentifier".to_string(), id_ns);
        o.dict_val
            .insert("CFBundleShortVersionString".to_string(), ver_ns);
        o.dict_val.insert("CFBundleVersion".to_string(), ver_ns);
        o.dict_val
            .insert("CFBundleExecutable".to_string(), exec_ns);
    }
    regs.set_ret_int(d);
}

fn hm_nsfilemanager_default(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let fm = crate::state(env).foundation.file_manager;
    regs.set_ret_int(fm);
}

fn hm_nsfilemanager_exists(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let path_ns = regs.x[2];
    let is_dir_out = regs.x[3];
    let path = crate::state(env)
        .objc
        .read_nsstring(path_ns)
        .unwrap_or_default();
    let meta = std::fs::metadata(&path);
    if let Ok(m) = meta {
        if is_dir_out != 0 {
            unsafe { *(is_dir_out as *mut u8) = m.is_dir() as u8 };
        }
        regs.set_ret_int(1);
    } else {
        regs.set_ret_int(0);
    }
}

fn hm_nsfilemanager_create_dir(
    env: &mut Environment,
    regs: &mut Regs,
    _recv: GuestUSize,
    _sel: &str,
) {
    let path_ns = regs.x[2];
    if let Some(p) = crate::state(env).objc.read_nsstring(path_ns) {
        let _ = std::fs::create_dir_all(&p);
    }
    regs.set_ret_int(1);
}

fn hm_nsuserdefaults_standard(
    env: &mut Environment,
    regs: &mut Regs,
    _recv: GuestUSize,
    _sel: &str,
) {
    let ud = crate::state(env).foundation.user_defaults;
    regs.set_ret_int(ud);
}

fn hm_nsuserdefaults_get(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let key_ns = regs.x[2];
    let key = crate::state(env)
        .objc
        .read_nsstring(key_ns)
        .unwrap_or_default();
    let val = crate::state(env)
        .foundation
        .defaults_kv
        .get(&key)
        .copied()
        .unwrap_or(0);
    regs.set_ret_int(val);
}

fn hm_nsuserdefaults_set(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let val = regs.x[2];
    let key_ns = regs.x[3];
    let key = crate::state(env)
        .objc
        .read_nsstring(key_ns)
        .unwrap_or_default();
    crate::state(env).foundation.defaults_kv.insert(key, val);
    regs.set_ret_int(0);
}

fn hm_nsuserdefaults_sync(_env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    regs.set_ret_int(1);
}

fn hm_nsnotif_default(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let nc = crate::state(env).foundation.notification_center;
    regs.set_ret_int(nc);
}

fn hm_nsrunloop_main(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let rl = crate::state(env).foundation.main_run_loop;
    regs.set_ret_int(rl);
}

fn hm_nstimer_scheduled(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let interval = f64::from_bits(regs.v[0][0]);
    let target = regs.x[2];
    let sel_ptr = regs.x[3];
    let repeats = regs.x[5] != 0;
    let sel_name = crate::state(env).objc.sel_name(sel_ptr);
    let timer = crate::state(env).objc.alloc_object("NSTimer");
    crate::state(env).foundation.timers.push(RegisteredTimer {
        timer_obj: timer,
        target,
        selector: sel_name,
        interval,
        repeats,
    });
    regs.set_ret_int(timer);
}

fn hm_nsthread_main(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let t = crate::state(env).foundation.main_thread;
    regs.set_ret_int(t);
}

fn hm_nsthread_is_main(_env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    regs.set_ret_int(1);
}

fn hm_nsprocessinfo_shared(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let pi = crate::state(env).foundation.process_info;
    regs.set_ret_int(pi);
}

fn hm_nsprocessinfo_osver(_env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    // NSOperatingSystemVersion: { NSInteger major=17, minor=0, patch=0 } in x0, x1, x2
    regs.x[0] = 17;
    regs.x[1] = 0;
    regs.x[2] = 0;
}

fn hm_nsprocessinfo_cores(_env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    regs.set_ret_int(6);
}

fn hm_nsprocessinfo_mem(_env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    regs.set_ret_int(6 * 1024 * 1024 * 1024);
}

fn hm_nsurl_file(env: &mut Environment, regs: &mut Regs, _recv: GuestUSize, _sel: &str) {
    let path_ns = regs.x[2];
    let url = crate::state(env).objc.alloc_object("NSURL");
    if let Some(o) = crate::state(env).objc.objects.get_mut(&url) {
        o.props.insert("path".to_string(), path_ns);
    }
    regs.set_ret_int(url);
}

fn hm_nsurl_path(env: &mut Environment, regs: &mut Regs, recv: GuestUSize, _sel: &str) {
    let p = crate::state(env)
        .objc
        .objects
        .get(&recv)
        .and_then(|o| o.props.get("path").copied())
        .unwrap_or_else(|| {
            let b = crate::state(env).foundation.bundle_path.clone();
            crate::state(env).objc.alloc_nsstring(&b)
        });
    regs.set_ret_int(p);
}

// ---------------------------------------------------------------------------
// CoreFoundation & Foundation C functions
// ---------------------------------------------------------------------------

pub fn s_NSLog(env: &mut Environment, regs: &mut Regs) {
    let fmt_ptr = regs.arg_int(0);
    let msg = crate::state(env)
        .objc
        .read_nsstring(fmt_ptr)
        .unwrap_or_else(|| "<NSLog>".to_string());
    log_info!("[NSLog] {}", msg);
    regs.set_ret_int(0);
}

pub fn s_NSSearchPathForDirectoriesInDomains(env: &mut Environment, regs: &mut Regs) {
    let directory = regs.arg_int(0);
    let home = crate::state(env).foundation.sandbox_home.clone();
    let sub = match directory {
        1 => "Documents",
        5 => "Library",
        13 => "Library/Caches",
        14 => "Library/Application Support",
        _ => "Documents",
    };
    let full = format!("{home}/{sub}");
    let _ = std::fs::create_dir_all(&full);
    let path_ns = crate::state(env).objc.alloc_nsstring(&full);
    let arr = crate::state(env).objc.alloc_object("NSMutableArray");
    if let Some(o) = crate::state(env).objc.objects.get_mut(&arr) {
        o.array_val.push(path_ns);
    }
    regs.set_ret_int(arr);
}

pub fn s_NSHomeDirectory(env: &mut Environment, regs: &mut Regs) {
    let home = crate::state(env).foundation.sandbox_home.clone();
    let ns = crate::state(env).objc.alloc_nsstring(&home);
    regs.set_ret_int(ns);
}

pub fn s_NSTemporaryDirectory(env: &mut Environment, regs: &mut Regs) {
    let tmp = format!("{}/tmp/", crate::state(env).foundation.sandbox_home);
    let _ = std::fs::create_dir_all(&tmp);
    let ns = crate::state(env).objc.alloc_nsstring(&tmp);
    regs.set_ret_int(ns);
}

pub fn s_CFAbsoluteTimeGetCurrent(_env: &mut Environment, regs: &mut Regs) {
    // Seconds between 1970-01-01 and 2001-01-01 = 978307200.0
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() - 978_307_200.0)
        .unwrap_or(750_000_000.0);
    regs.set_ret_f64(secs);
}

pub fn s_CFStringCreateWithCString(env: &mut Environment, regs: &mut Regs) {
    let cstr = regs.arg_int(1);
    let text = unsafe { guest_string(cstr) }.unwrap_or_default();
    let ns = crate::state(env).objc.alloc_nsstring(&text);
    regs.set_ret_int(ns);
}

pub fn s_CFStringGetCString(env: &mut Environment, regs: &mut Regs) {
    let cfstr = regs.arg_int(0);
    let buf = regs.arg_int(1);
    let buf_size = regs.arg_int(2) as usize;
    let text = crate::state(env)
        .objc
        .read_nsstring(cfstr)
        .unwrap_or_default();
    if buf != 0 && buf_size > text.len() {
        unsafe { crate::guest_write_string(buf, &text) };
        regs.set_ret_int(1);
    } else {
        regs.set_ret_int(0);
    }
}

pub fn s_CFStringGetCStringPtr(env: &mut Environment, regs: &mut Regs) {
    let cfstr = regs.arg_int(0);
    let text = crate::state(env)
        .objc
        .read_nsstring(cfstr)
        .unwrap_or_default();
    let ptr = crate::state(env).foundation.intern_cstr(&text);
    regs.set_ret_int(ptr);
}

pub fn s_CFStringGetLength(env: &mut Environment, regs: &mut Regs) {
    let cfstr = regs.arg_int(0);
    hm_nsstring_length(env, regs, cfstr, "length");
}

pub fn s_CFBundleGetMainBundle(env: &mut Environment, regs: &mut Regs) {
    let b = crate::state(env).foundation.main_bundle;
    regs.set_ret_int(b);
}

pub fn s_CFBundleCopyBundleURL(env: &mut Environment, regs: &mut Regs) {
    let p = crate::state(env).foundation.bundle_path.clone();
    let path_ns = crate::state(env).objc.alloc_nsstring(&p);
    let url = crate::state(env).objc.alloc_object("NSURL");
    if let Some(o) = crate::state(env).objc.objects.get_mut(&url) {
        o.props.insert("path".to_string(), path_ns);
    }
    regs.set_ret_int(url);
}

pub fn s_CFURLGetFileSystemRepresentation(env: &mut Environment, regs: &mut Regs) {
    let url = regs.arg_int(0);
    let buf = regs.arg_int(2);
    let max_len = regs.arg_int(3) as usize;
    let path_ns = crate::state(env)
        .objc
        .objects
        .get(&url)
        .and_then(|o| o.props.get("path").copied())
        .unwrap_or(0);
    let path = crate::state(env)
        .objc
        .read_nsstring(path_ns)
        .unwrap_or_else(|| crate::state(env).foundation.bundle_path.clone());
    if buf != 0 && max_len > path.len() {
        unsafe { crate::guest_write_string(buf, &path) };
        regs.set_ret_int(1);
    } else {
        regs.set_ret_int(0);
    }
}

pub fn s_CFRetain(_env: &mut Environment, regs: &mut Regs) {
    let cf = regs.arg_int(0);
    regs.set_ret_int(cf);
}

pub fn s_CFRelease(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(0);
}

pub fn s_CFRunLoopGetMain(env: &mut Environment, regs: &mut Regs) {
    let rl = crate::state(env).foundation.main_run_loop;
    regs.set_ret_int(rl);
}

pub fn s_CFRunLoopRunInMode(_env: &mut Environment, regs: &mut Regs) {
    // kCFRunLoopRunHandledSource = 4
    regs.set_ret_int(4);
}

pub fn register(tables: &mut Vec<(&'static str, HostFn)>) {
    let entries: &[(&'static str, HostFn)] = &[
        ("NSLog", s_NSLog),
        (
            "NSSearchPathForDirectoriesInDomains",
            s_NSSearchPathForDirectoriesInDomains,
        ),
        ("NSHomeDirectory", s_NSHomeDirectory),
        ("NSTemporaryDirectory", s_NSTemporaryDirectory),
        ("CFAbsoluteTimeGetCurrent", s_CFAbsoluteTimeGetCurrent),
        ("CFStringCreateWithCString", s_CFStringCreateWithCString),
        (
            "CFStringCreateWithCStringNoCopy",
            s_CFStringCreateWithCString,
        ),
        ("CFStringGetCString", s_CFStringGetCString),
        ("CFStringGetCStringPtr", s_CFStringGetCStringPtr),
        ("CFStringGetLength", s_CFStringGetLength),
        ("CFBundleGetMainBundle", s_CFBundleGetMainBundle),
        ("CFBundleCopyBundleURL", s_CFBundleCopyBundleURL),
        ("CFBundleCopyResourcesDirectoryURL", s_CFBundleCopyBundleURL),
        ("CFBundleCopyResourceURL", s_CFBundleCopyBundleURL),
        (
            "CFURLGetFileSystemRepresentation",
            s_CFURLGetFileSystemRepresentation,
        ),
        ("CFRetain", s_CFRetain),
        ("CFRelease", s_CFRelease),
        ("CFAutorelease", s_CFRetain),
        ("CFRunLoopGetMain", s_CFRunLoopGetMain),
        ("CFRunLoopGetCurrent", s_CFRunLoopGetMain),
        ("CFRunLoopRunInMode", s_CFRunLoopRunInMode),
    ];
    tables.extend_from_slice(entries);
}

pub fn init(env: &mut Environment) {
    let classes = [
        "NSString",
        "NSMutableString",
        "NSArray",
        "NSMutableArray",
        "NSDictionary",
        "NSMutableDictionary",
        "NSSet",
        "NSMutableSet",
        "NSData",
        "NSMutableData",
        "NSNumber",
        "NSValue",
        "NSBundle",
        "NSFileManager",
        "NSUserDefaults",
        "NSNotificationCenter",
        "NSRunLoop",
        "NSTimer",
        "NSThread",
        "NSProcessInfo",
        "NSDate",
        "NSURL",
        "NSUUID",
        "NSLocale",
        "NSTimeZone",
        "NSError",
        "NSAutoreleasePool",
    ];
    for c in classes {
        let cls = crate::state(env).objc.ensure_class(c, Some("NSObject"));
        let meta = crate::state(env).objc.classes.get(c).unwrap().metaclass_ptr;
        env.register_hle_variable(&format!("_OBJC_CLASS_$_{c}"), cls);
        env.register_hle_variable(&format!("_OBJC_METACLASS_$_{c}"), meta);
    }

    // __CFConstantStringClassReference points to NSString's class record.
    let nsstr_cls = crate::state(env).objc.ensure_class("NSString", Some("NSObject"));
    env.register_hle_variable("___CFConstantStringClassReference", nsstr_cls);
    env.register_hle_variable("__CFConstantStringClassReference", nsstr_cls);

    // CoreFoundation constants
    let k_true = guest_malloc(16).to_bits();
    let k_false = guest_malloc(16).to_bits();
    let k_default_mode = crate::state(env)
        .objc
        .alloc_nsstring("kCFRunLoopDefaultMode");
    unsafe {
        guest_write_u32(k_true, 1);
        guest_write_u32(k_false, 0);
    }
    env.register_hle_variable("_kCFBooleanTrue", k_true);
    env.register_hle_variable("_kCFBooleanFalse", k_false);
    env.register_hle_variable("_kCFAllocatorDefault", 0);
    env.register_hle_variable("_kCFRunLoopDefaultMode", k_default_mode);
    env.register_hle_variable("_NSDefaultRunLoopMode", k_default_mode);
    env.register_hle_variable("_NSRunLoopCommonModes", k_default_mode);

    // Register NSString methods
    let objc = &mut crate::state(env).objc;
    for cls in ["NSString", "NSMutableString"] {
        objc.add_class_method(
            cls,
            "stringWithUTF8String:",
            MethodImp::Host(hm_nsstring_with_utf8),
        );
        objc.add_class_method(cls, "string", MethodImp::Host(hm_nsstring_empty));
        objc.add_class_method(
            cls,
            "stringWithFormat:",
            MethodImp::Host(hm_nsstring_with_format),
        );
        objc.add_instance_method(
            cls,
            "initWithUTF8String:",
            MethodImp::Host(hm_nsstring_with_utf8),
        );
        objc.add_instance_method(cls, "UTF8String", MethodImp::Host(hm_nsstring_utf8));
        objc.add_instance_method(
            cls,
            "cStringUsingEncoding:",
            MethodImp::Host(hm_nsstring_utf8),
        );
        objc.add_instance_method(cls, "length", MethodImp::Host(hm_nsstring_length));
        objc.add_instance_method(
            cls,
            "isEqualToString:",
            MethodImp::Host(hm_nsstring_is_equal),
        );
        objc.add_instance_method(
            cls,
            "stringByAppendingString:",
            MethodImp::Host(hm_nsstring_append),
        );
        objc.add_instance_method(
            cls,
            "stringByAppendingPathComponent:",
            MethodImp::Host(hm_nsstring_append_path),
        );
        objc.add_instance_method(
            cls,
            "stringByDeletingLastPathComponent",
            MethodImp::Host(hm_nsstring_delete_last_path),
        );
        objc.add_instance_method(
            cls,
            "lastPathComponent",
            MethodImp::Host(hm_nsstring_last_path),
        );
        objc.add_instance_method(
            cls,
            "dataUsingEncoding:",
            MethodImp::Host(hm_nsstring_data_using_encoding),
        );
    }

    // NSData
    for cls in ["NSData", "NSMutableData"] {
        objc.add_class_method(
            cls,
            "dataWithBytes:length:",
            MethodImp::Host(hm_nsdata_with_bytes),
        );
        objc.add_class_method(
            cls,
            "dataWithContentsOfFile:",
            MethodImp::Host(hm_nsdata_with_file),
        );
        objc.add_class_method(
            cls,
            "dataWithContentsOfFile:options:error:",
            MethodImp::Host(hm_nsdata_with_file),
        );
        objc.add_instance_method(cls, "bytes", MethodImp::Host(hm_nsdata_bytes));
        objc.add_instance_method(cls, "mutableBytes", MethodImp::Host(hm_nsdata_bytes));
        objc.add_instance_method(cls, "length", MethodImp::Host(hm_nsdata_length));
    }

    // NSArray
    for cls in ["NSArray", "NSMutableArray"] {
        objc.add_class_method(cls, "array", MethodImp::Host(hm_nsarray_new));
        objc.add_class_method(
            cls,
            "arrayWithObject:",
            MethodImp::Host(hm_nsarray_with_object),
        );
        objc.add_class_method(
            cls,
            "arrayWithObjects:count:",
            MethodImp::Host(hm_nsarray_with_objects_count),
        );
        objc.add_instance_method(cls, "count", MethodImp::Host(hm_nsarray_count));
        objc.add_instance_method(
            cls,
            "objectAtIndex:",
            MethodImp::Host(hm_nsarray_object_at),
        );
        objc.add_instance_method(
            cls,
            "objectAtIndexedSubscript:",
            MethodImp::Host(hm_nsarray_object_at),
        );
        objc.add_instance_method(cls, "addObject:", MethodImp::Host(hm_nsarray_add));
    }

    // NSDictionary
    for cls in ["NSDictionary", "NSMutableDictionary"] {
        objc.add_class_method(cls, "dictionary", MethodImp::Host(hm_nsdict_new));
        objc.add_instance_method(
            cls,
            "objectForKey:",
            MethodImp::Host(hm_nsdict_object_for_key),
        );
        objc.add_instance_method(
            cls,
            "objectForKeyedSubscript:",
            MethodImp::Host(hm_nsdict_object_for_key),
        );
        objc.add_instance_method(
            cls,
            "valueForKey:",
            MethodImp::Host(hm_nsdict_object_for_key),
        );
        objc.add_instance_method(
            cls,
            "setObject:forKey:",
            MethodImp::Host(hm_nsdict_set_object),
        );
        objc.add_instance_method(
            cls,
            "setObject:forKeyedSubscript:",
            MethodImp::Host(hm_nsdict_set_object),
        );
    }

    // NSNumber
    for sel in [
        "numberWithBool:",
        "numberWithInt:",
        "numberWithInteger:",
        "numberWithUnsignedInt:",
        "numberWithUnsignedInteger:",
        "numberWithLong:",
        "numberWithLongLong:",
    ] {
        objc.add_class_method("NSNumber", sel, MethodImp::Host(hm_nsnumber_int));
    }
    objc.add_class_method(
        "NSNumber",
        "numberWithFloat:",
        MethodImp::Host(hm_nsnumber_float),
    );
    objc.add_class_method(
        "NSNumber",
        "numberWithDouble:",
        MethodImp::Host(hm_nsnumber_double),
    );
    for sel in [
        "boolValue",
        "intValue",
        "integerValue",
        "unsignedIntValue",
        "unsignedIntegerValue",
        "longLongValue",
    ] {
        objc.add_instance_method("NSNumber", sel, MethodImp::Host(hm_nsnumber_get_int));
    }
    objc.add_instance_method(
        "NSNumber",
        "floatValue",
        MethodImp::Host(hm_nsnumber_get_float),
    );
    objc.add_instance_method(
        "NSNumber",
        "doubleValue",
        MethodImp::Host(hm_nsnumber_get_double),
    );

    // NSBundle
    objc.add_class_method("NSBundle", "mainBundle", MethodImp::Host(hm_nsbundle_main));
    objc.add_class_method(
        "NSBundle",
        "bundleForClass:",
        MethodImp::Host(hm_nsbundle_main),
    );
    objc.add_class_method(
        "NSBundle",
        "bundleWithPath:",
        MethodImp::Host(hm_nsbundle_with_path),
    );
    objc.add_instance_method(
        "NSBundle",
        "initWithPath:",
        MethodImp::Host(hm_nsbundle_with_path),
    );
    objc.add_class_method(
        "NSBundle",
        "bundleWithURL:",
        MethodImp::Host(hm_nsbundle_with_path),
    );
    objc.add_instance_method(
        "NSBundle",
        "initWithURL:",
        MethodImp::Host(hm_nsbundle_with_path),
    );
    objc.add_instance_method("NSBundle", "load", MethodImp::Host(hm_nsbundle_load));
    objc.add_instance_method(
        "NSBundle",
        "loadAndReturnError:",
        MethodImp::Host(hm_nsbundle_load),
    );
    objc.add_instance_method("NSBundle", "isLoaded", MethodImp::Host(hm_nsbundle_load));
    objc.add_instance_method(
        "NSBundle",
        "principalClass",
        MethodImp::Host(hm_nsbundle_principal_class),
    );
    objc.add_instance_method(
        "NSBundle",
        "classNamed:",
        MethodImp::Host(hm_nsbundle_class_named),
    );
    objc.add_instance_method("NSBundle", "bundlePath", MethodImp::Host(hm_nsbundle_path));
    objc.add_instance_method(
        "NSBundle",
        "resourcePath",
        MethodImp::Host(hm_nsbundle_path),
    );
    objc.add_instance_method(
        "NSBundle",
        "executablePath",
        MethodImp::Host(hm_nsbundle_exec_path),
    );
    objc.add_instance_method(
        "NSBundle",
        "bundleIdentifier",
        MethodImp::Host(hm_nsbundle_id),
    );
    objc.add_instance_method(
        "NSBundle",
        "infoDictionary",
        MethodImp::Host(hm_nsbundle_info_dict),
    );
    objc.add_instance_method(
        "NSBundle",
        "localizedInfoDictionary",
        MethodImp::Host(hm_nsbundle_info_dict),
    );
    objc.add_instance_method(
        "NSBundle",
        "objectForInfoDictionaryKey:",
        MethodImp::Host(hm_nsbundle_info_key),
    );
    objc.add_instance_method(
        "NSBundle",
        "pathForResource:ofType:",
        MethodImp::Host(hm_nsbundle_path_for_resource),
    );
    objc.add_instance_method(
        "NSBundle",
        "pathForResource:ofType:inDirectory:",
        MethodImp::Host(hm_nsbundle_path_for_resource),
    );
    objc.add_instance_method(
        "NSBundle",
        "URLForResource:withExtension:",
        MethodImp::Host(hm_nsbundle_url_for_resource),
    );

    // NSFileManager
    objc.add_class_method(
        "NSFileManager",
        "defaultManager",
        MethodImp::Host(hm_nsfilemanager_default),
    );
    objc.add_instance_method(
        "NSFileManager",
        "fileExistsAtPath:",
        MethodImp::Host(hm_nsfilemanager_exists),
    );
    objc.add_instance_method(
        "NSFileManager",
        "fileExistsAtPath:isDirectory:",
        MethodImp::Host(hm_nsfilemanager_exists),
    );
    objc.add_instance_method(
        "NSFileManager",
        "createDirectoryAtPath:withIntermediateDirectories:attributes:error:",
        MethodImp::Host(hm_nsfilemanager_create_dir),
    );

    // NSUserDefaults
    objc.add_class_method(
        "NSUserDefaults",
        "standardUserDefaults",
        MethodImp::Host(hm_nsuserdefaults_standard),
    );
    for sel in [
        "objectForKey:",
        "stringForKey:",
        "integerForKey:",
        "boolForKey:",
    ] {
        objc.add_instance_method("NSUserDefaults", sel, MethodImp::Host(hm_nsuserdefaults_get));
    }
    for sel in [
        "setObject:forKey:",
        "setInteger:forKey:",
        "setBool:forKey:",
        "setFloat:forKey:",
        "setDouble:forKey:",
    ] {
        objc.add_instance_method("NSUserDefaults", sel, MethodImp::Host(hm_nsuserdefaults_set));
    }
    objc.add_instance_method(
        "NSUserDefaults",
        "synchronize",
        MethodImp::Host(hm_nsuserdefaults_sync),
    );

    // NSNotificationCenter / NSRunLoop / NSTimer / NSThread / NSProcessInfo / NSURL
    objc.add_class_method(
        "NSNotificationCenter",
        "defaultCenter",
        MethodImp::Host(hm_nsnotif_default),
    );
    objc.add_class_method("NSRunLoop", "mainRunLoop", MethodImp::Host(hm_nsrunloop_main));
    objc.add_class_method(
        "NSRunLoop",
        "currentRunLoop",
        MethodImp::Host(hm_nsrunloop_main),
    );
    objc.add_class_method(
        "NSTimer",
        "scheduledTimerWithTimeInterval:target:selector:userInfo:repeats:",
        MethodImp::Host(hm_nstimer_scheduled),
    );
    objc.add_class_method("NSThread", "mainThread", MethodImp::Host(hm_nsthread_main));
    objc.add_class_method(
        "NSThread",
        "currentThread",
        MethodImp::Host(hm_nsthread_main),
    );
    objc.add_class_method(
        "NSThread",
        "isMainThread",
        MethodImp::Host(hm_nsthread_is_main),
    );
    objc.add_class_method(
        "NSProcessInfo",
        "processInfo",
        MethodImp::Host(hm_nsprocessinfo_shared),
    );
    objc.add_instance_method(
        "NSProcessInfo",
        "operatingSystemVersion",
        MethodImp::Host(hm_nsprocessinfo_osver),
    );
    objc.add_instance_method(
        "NSProcessInfo",
        "processorCount",
        MethodImp::Host(hm_nsprocessinfo_cores),
    );
    objc.add_instance_method(
        "NSProcessInfo",
        "activeProcessorCount",
        MethodImp::Host(hm_nsprocessinfo_cores),
    );
    objc.add_instance_method(
        "NSProcessInfo",
        "physicalMemory",
        MethodImp::Host(hm_nsprocessinfo_mem),
    );
    objc.add_class_method(
        "NSURL",
        "fileURLWithPath:",
        MethodImp::Host(hm_nsurl_file),
    );
    objc.add_instance_method("NSURL", "path", MethodImp::Host(hm_nsurl_path));

    let mb = crate::state(env).objc.alloc_object("NSBundle");
    let fm = crate::state(env).objc.alloc_object("NSFileManager");
    let ud = crate::state(env).objc.alloc_object("NSUserDefaults");
    let nc = crate::state(env).objc.alloc_object("NSNotificationCenter");
    let rl = crate::state(env).objc.alloc_object("NSRunLoop");
    let pi = crate::state(env).objc.alloc_object("NSProcessInfo");
    let mt = crate::state(env).objc.alloc_object("NSThread");
    let f = &mut crate::state(env).foundation;
    f.main_bundle = mb;
    f.file_manager = fm;
    f.user_defaults = ud;
    f.notification_center = nc;
    f.main_run_loop = rl;
    f.process_info = pi;
    f.main_thread = mt;
}
