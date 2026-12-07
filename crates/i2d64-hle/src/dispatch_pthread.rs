/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! Grand Central Dispatch (`libdispatch.dylib`), POSIX threads
//! (`libsystem_pthread.dylib`), dyld introspection (`libdyld.dylib`),
//! Objective-C Blocks runtime, C++ ABI (`libc++abi.dylib` / `libc++.1.dylib`),
//! and Swift runtime boundary stubs.

use crate::{guest_read_u32, guest_read_u64, guest_strdup, guest_string, guest_write_u32, guest_write_u64};
use i2d64_core::abi::{self, HostFn, Regs};
use i2d64_core::dyld::lookup_symbol;
use i2d64_core::env::Environment;
use i2d64_core::mem::GuestUSize;
use i2d64_core::memory::{guest_free, guest_malloc};
use i2d64_log::log_dbg;
use std::collections::{HashMap, VecDeque};

pub struct QueuedBlock {
    pub block_or_ctx: GuestUSize,
    pub func: Option<GuestUSize>,
}

pub struct DispatchPthreadState {
    pub next_tls_key: u64,
    pub tls_values: HashMap<u64, u64>,
    pub main_queue_ptr: GuestUSize,
    pub global_queue_ptr: GuestUSize,
    pub main_queue_tasks: VecDeque<QueuedBlock>,
    pub image_name_cache: HashMap<usize, GuestUSize>,
}

impl DispatchPthreadState {
    pub fn new() -> Self {
        Self {
            next_tls_key: 1,
            tls_values: HashMap::new(),
            main_queue_ptr: 0,
            global_queue_ptr: 0,
            main_queue_tasks: VecDeque::new(),
            image_name_cache: HashMap::new(),
        }
    }
}

/// Invoke an Objective-C block at `block_ptr` (`{ isa, flags, reserved, invoke, descriptor }`).
pub fn invoke_objc_block(env: &mut Environment, block_ptr: GuestUSize) {
    if block_ptr < 0x10000 {
        return;
    }
    let invoke_fn = unsafe { guest_read_u64(block_ptr + 16) };
    if invoke_fn >= 0x10000 {
        let mut regs = Regs::new();
        regs.x[0] = block_ptr;
        let stack_top = env.threads.current_stack_top();
        let _ = abi::call_guest_function(env, invoke_fn, &mut regs, &[], stack_top);
    }
}

/// Drain any queued tasks on the main GCD queue (called on each frame tick).
pub fn drain_main_queue(env: &mut Environment) {
    for _ in 0..32 {
        let task = crate::state(env).dispatch.main_queue_tasks.pop_front();
        let Some(t) = task else {
            break;
        };
        if let Some(func) = t.func {
            if func >= 0x10000 {
                let mut regs = Regs::new();
                regs.x[0] = t.block_or_ctx;
                let stack_top = env.threads.current_stack_top();
                let _ = abi::call_guest_function(env, func, &mut regs, &[], stack_top);
            }
        } else {
            invoke_objc_block(env, t.block_or_ctx);
        }
    }
}

// ---------------------------------------------------------------------------
// GCD (libdispatch)
// ---------------------------------------------------------------------------

pub fn s_dispatch_get_main_queue(env: &mut Environment, regs: &mut Regs) {
    let q = crate::state(env).dispatch.main_queue_ptr;
    regs.set_ret_int(q);
}

pub fn s_dispatch_get_global_queue(env: &mut Environment, regs: &mut Regs) {
    let q = crate::state(env).dispatch.global_queue_ptr;
    regs.set_ret_int(q);
}

pub fn s_dispatch_queue_create(env: &mut Environment, regs: &mut Regs) {
    let q = crate::state(env).objc.alloc_object("OS_dispatch_queue");
    regs.set_ret_int(q);
}

pub fn s_dispatch_queue_attr_make_with_qos_class(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(0);
}

pub fn s_dispatch_once(env: &mut Environment, regs: &mut Regs) {
    let pred = regs.arg_int(0);
    let block = regs.arg_int(1);
    if pred == 0 {
        regs.set_ret_int(0);
        return;
    }
    let val = unsafe { guest_read_u64(pred) };
    if val == 0 {
        unsafe { guest_write_u64(pred, !0u64) };
        invoke_objc_block(env, block);
    }
    regs.set_ret_int(0);
}

pub fn s_dispatch_once_f(env: &mut Environment, regs: &mut Regs) {
    let pred = regs.arg_int(0);
    let ctx = regs.arg_int(1);
    let func = regs.arg_int(2);
    if pred == 0 {
        regs.set_ret_int(0);
        return;
    }
    let val = unsafe { guest_read_u64(pred) };
    if val == 0 {
        unsafe { guest_write_u64(pred, !0u64) };
        if func >= 0x10000 {
            let mut call_regs = Regs::new();
            call_regs.x[0] = ctx;
            let stack_top = env.threads.current_stack_top();
            let _ = abi::call_guest_function(env, func, &mut call_regs, &[], stack_top);
        }
    }
    regs.set_ret_int(0);
}

pub fn s_dispatch_sync(env: &mut Environment, regs: &mut Regs) {
    let block = regs.arg_int(1);
    invoke_objc_block(env, block);
    regs.set_ret_int(0);
}

pub fn s_dispatch_sync_f(env: &mut Environment, regs: &mut Regs) {
    let ctx = regs.arg_int(1);
    let func = regs.arg_int(2);
    if func >= 0x10000 {
        let mut call_regs = Regs::new();
        call_regs.x[0] = ctx;
        let stack_top = env.threads.current_stack_top();
        let _ = abi::call_guest_function(env, func, &mut call_regs, &[], stack_top);
    }
    regs.set_ret_int(0);
}

pub fn s_dispatch_async(env: &mut Environment, regs: &mut Regs) {
    let block = regs.arg_int(1);
    crate::state(env)
        .dispatch
        .main_queue_tasks
        .push_back(QueuedBlock {
            block_or_ctx: block,
            func: None,
        });
    regs.set_ret_int(0);
}

pub fn s_dispatch_async_f(env: &mut Environment, regs: &mut Regs) {
    let ctx = regs.arg_int(1);
    let func = regs.arg_int(2);
    crate::state(env)
        .dispatch
        .main_queue_tasks
        .push_back(QueuedBlock {
            block_or_ctx: ctx,
            func: Some(func),
        });
    regs.set_ret_int(0);
}

pub fn s_dispatch_after(env: &mut Environment, regs: &mut Regs) {
    let block = regs.arg_int(2);
    crate::state(env)
        .dispatch
        .main_queue_tasks
        .push_back(QueuedBlock {
            block_or_ctx: block,
            func: None,
        });
    regs.set_ret_int(0);
}

pub fn s_dispatch_after_f(env: &mut Environment, regs: &mut Regs) {
    let ctx = regs.arg_int(2);
    let func = regs.arg_int(3);
    crate::state(env)
        .dispatch
        .main_queue_tasks
        .push_back(QueuedBlock {
            block_or_ctx: ctx,
            func: Some(func),
        });
    regs.set_ret_int(0);
}

pub fn s_dispatch_semaphore_create(env: &mut Environment, regs: &mut Regs) {
    let s = crate::state(env).objc.alloc_object("OS_dispatch_semaphore");
    regs.set_ret_int(s);
}

pub fn s_dispatch_semaphore_wait(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(0);
}

pub fn s_dispatch_semaphore_signal(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(0);
}

pub fn s_dispatch_group_create(env: &mut Environment, regs: &mut Regs) {
    let g = crate::state(env).objc.alloc_object("OS_dispatch_group");
    regs.set_ret_int(g);
}

pub fn s_dispatch_group_async(env: &mut Environment, regs: &mut Regs) {
    let block = regs.arg_int(2);
    invoke_objc_block(env, block);
    regs.set_ret_int(0);
}

pub fn s_dispatch_group_enter(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(0);
}

pub fn s_dispatch_group_leave(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(0);
}

pub fn s_dispatch_group_notify(env: &mut Environment, regs: &mut Regs) {
    let block = regs.arg_int(2);
    crate::state(env)
        .dispatch
        .main_queue_tasks
        .push_back(QueuedBlock {
            block_or_ctx: block,
            func: None,
        });
    regs.set_ret_int(0);
}

pub fn s_dispatch_group_wait(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(0);
}

pub fn s_dispatch_time(_env: &mut Environment, regs: &mut Regs) {
    let when = regs.arg_int(0);
    let delta = regs.arg_int(1);
    regs.set_ret_int(when.wrapping_add(delta));
}

pub fn s_dispatch_source_create(env: &mut Environment, regs: &mut Regs) {
    let src = crate::state(env).objc.alloc_object("OS_dispatch_source");
    regs.set_ret_int(src);
}

pub fn s_dispatch_noop(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(0);
}

pub fn s_dispatch_retain(_env: &mut Environment, regs: &mut Regs) {
    let obj = regs.arg_int(0);
    regs.set_ret_int(obj);
}

// ---------------------------------------------------------------------------
// Objective-C Blocks
// ---------------------------------------------------------------------------

pub fn s_Block_copy(_env: &mut Environment, regs: &mut Regs) {
    let blk = regs.arg_int(0);
    if blk == 0 {
        regs.set_ret_int(0);
        return;
    }
    // Copy 64 bytes of stack block to heap so escaping blocks stay valid.
    let copy = guest_malloc(64).to_bits();
    if copy != 0 {
        unsafe {
            let bytes = crate::guest_read(blk, 64);
            crate::guest_write(copy, &bytes);
        }
        regs.set_ret_int(copy);
    } else {
        regs.set_ret_int(blk);
    }
}

pub fn s_Block_release(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(0);
}

pub fn s_Block_object_assign(_env: &mut Environment, regs: &mut Regs) {
    let dest = regs.arg_int(0);
    let src = regs.arg_int(1);
    if dest != 0 {
        unsafe { guest_write_u64(dest, src) };
    }
    regs.set_ret_int(0);
}

pub fn s_Block_object_dispose(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(0);
}

// ---------------------------------------------------------------------------
// POSIX Threads (libsystem_pthread)
// ---------------------------------------------------------------------------

pub fn s_pthread_self(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(0x7000_0001);
}

pub fn s_pthread_main_np(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(1);
}

pub fn s_pthread_equal(_env: &mut Environment, regs: &mut Regs) {
    let a = regs.arg_int(0);
    let b = regs.arg_int(1);
    regs.set_ret_int((a == b) as u64);
}

pub fn s_pthread_once(env: &mut Environment, regs: &mut Regs) {
    let once_control = regs.arg_int(0);
    let init_routine = regs.arg_int(1);
    if once_control != 0 {
        let state = unsafe { guest_read_u32(once_control) };
        if state != 0x30b1_bcba && state != 1 {
            unsafe { guest_write_u32(once_control, 1) };
            if init_routine >= 0x10000 {
                let mut call_regs = Regs::new();
                let stack_top = env.threads.current_stack_top();
                let _ = abi::call_guest_function(env, init_routine, &mut call_regs, &[], stack_top);
            }
        }
    }
    regs.set_ret_int(0);
}

pub fn s_pthread_key_create(env: &mut Environment, regs: &mut Regs) {
    let key_ptr = regs.arg_int(0);
    let st = &mut crate::state(env).dispatch;
    let key = st.next_tls_key;
    st.next_tls_key += 1;
    if key_ptr != 0 {
        unsafe { guest_write_u64(key_ptr, key) };
    }
    regs.set_ret_int(0);
}

pub fn s_pthread_key_delete(env: &mut Environment, regs: &mut Regs) {
    let key = regs.arg_int(0);
    crate::state(env).dispatch.tls_values.remove(&key);
    regs.set_ret_int(0);
}

pub fn s_pthread_setspecific(env: &mut Environment, regs: &mut Regs) {
    let key = regs.arg_int(0);
    let val = regs.arg_int(1);
    crate::state(env).dispatch.tls_values.insert(key, val);
    regs.set_ret_int(0);
}

pub fn s_pthread_getspecific(env: &mut Environment, regs: &mut Regs) {
    let key = regs.arg_int(0);
    let val = crate::state(env)
        .dispatch
        .tls_values
        .get(&key)
        .copied()
        .unwrap_or(0);
    regs.set_ret_int(val);
}

pub fn s_pthread_ok(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(0);
}

pub fn s_pthread_get_stackaddr_np(env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(env.threads.current_stack_top());
}

pub fn s_pthread_get_stacksize_np(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(8 * 1024 * 1024);
}

pub fn s_pthread_mach_thread_np(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(0x103);
}

pub fn s_pthread_create(env: &mut Environment, regs: &mut Regs) {
    let thread_out = regs.arg_int(0);
    let start_routine = regs.arg_int(2);
    let arg = regs.arg_int(3);
    if thread_out != 0 {
        unsafe { guest_write_u64(thread_out, 0x7000_0002) };
    }
    // Queue the thread entry on the main runloop queue so short worker init
    // jobs execute deterministically without racing host locks.
    if start_routine >= 0x10000 {
        crate::state(env)
            .dispatch
            .main_queue_tasks
            .push_back(QueuedBlock {
                block_or_ctx: arg,
                func: Some(start_routine),
            });
    }
    regs.set_ret_int(0);
}

// ---------------------------------------------------------------------------
// dyld & dlopen / dlsym
// ---------------------------------------------------------------------------

pub fn s_dyld_image_count(env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(env.images.len() as u64);
}

pub fn s_dyld_get_image_header(env: &mut Environment, regs: &mut Regs) {
    let idx = regs.arg_int(0) as usize;
    let addr = env
        .images
        .get(idx)
        .map(|img| img.runtime_base)
        .unwrap_or(0);
    regs.set_ret_int(addr);
}

pub fn s_dyld_get_image_vmaddr_slide(env: &mut Environment, regs: &mut Regs) {
    let idx = regs.arg_int(0) as usize;
    let slide = env.images.get(idx).map(|img| img.slide as u64).unwrap_or(0);
    regs.set_ret_int(slide);
}

pub fn s_dyld_get_image_name(env: &mut Environment, regs: &mut Regs) {
    let idx = regs.arg_int(0) as usize;
    if let Some(&cached) = crate::state(env).dispatch.image_name_cache.get(&idx) {
        regs.set_ret_int(cached);
        return;
    }
    let path = env
        .images
        .get(idx)
        .map(|img| img.path.clone())
        .unwrap_or_default();
    let ptr = guest_strdup(&path);
    crate::state(env).dispatch.image_name_cache.insert(idx, ptr);
    regs.set_ret_int(ptr);
}

pub fn s_dyld_register_func_for_add_image(env: &mut Environment, regs: &mut Regs) {
    let callback = regs.arg_int(0);
    if callback >= 0x10000 {
        let images: Vec<(GuestUSize, i64)> = env
            .images
            .iter()
            .map(|img| (img.runtime_base, img.slide))
            .collect();
        for (hdr, slide) in images {
            let mut call_regs = Regs::new();
            call_regs.x[0] = hdr;
            call_regs.x[1] = slide as u64;
            let stack_top = env.threads.current_stack_top();
            let _ = abi::call_guest_function(env, callback, &mut call_regs, &[], stack_top);
        }
    }
    regs.set_ret_int(0);
}

pub fn s_NSGetExecutablePath(env: &mut Environment, regs: &mut Regs) {
    let buf = regs.arg_int(0);
    let size_ptr = regs.arg_int(1);
    let path = env
        .images
        .iter()
        .find(|i| i.is_main)
        .map(|i| i.path.clone())
        .unwrap_or_else(|| "/App".to_string());
    let needed = (path.len() + 1) as u32;
    if size_ptr != 0 {
        let cap = unsafe { guest_read_u32(size_ptr) };
        unsafe { guest_write_u32(size_ptr, needed) };
        if buf != 0 && cap >= needed {
            unsafe { crate::guest_write_string(buf, &path) };
            regs.set_ret_int(0);
            return;
        }
    }
    regs.set_ret_i64(-1);
}

pub fn s_NSGetEnviron(env: &mut Environment, regs: &mut Regs) {
    let cell = crate::state(env).libc.environ_cell;
    regs.set_ret_int(cell);
}

pub fn s_dlopen(env: &mut Environment, regs: &mut Regs) {
    let path_ptr = regs.arg_int(0);
    let path_str = unsafe { guest_string(path_ptr) }.unwrap_or_default();
    log_dbg!("dlopen({:?})", path_str);
    // Try loading a real bundled framework/dylib if present in the app bundle.
    if !path_str.is_empty() {
        let mut candidates = vec![std::path::PathBuf::from(&path_str)];
        if let Some(bundle) = env.app_bundle.clone() {
            let rel = path_str
                .strip_prefix("@rpath/")
                .or_else(|| path_str.strip_prefix("@executable_path/"))
                .or_else(|| path_str.strip_prefix("@loader_path/"))
                .unwrap_or(&path_str);
            candidates.push(bundle.join("Frameworks").join(rel));
            candidates.push(bundle.join(rel));
        }
        for candidate in candidates {
            if candidate.is_file() {
                if let Ok(bytes) = std::fs::read(&candidate) {
                    let opts = i2d64_core::loader::LoadOptions {
                        patch_code: true,
                        app_bundle: env.app_bundle.clone(),
                    };
                    if let Ok(idx) =
                        i2d64_core::loader::load_dylib(env, &candidate, &bytes, &opts)
                    {
                        crate::objc::run_pending_objc_loads(env);
                        let inits = env
                            .images
                            .get(idx)
                            .map(|i| i.init_functions.clone())
                            .unwrap_or_default();
                        for func in inits {
                            let mut iregs = Regs::new();
                            let stack_top = env.threads.current_stack_top();
                            let _ = abi::call_guest_function(
                                env,
                                func,
                                &mut iregs,
                                &[],
                                stack_top,
                            );
                        }
                        regs.set_ret_int((0x5000_0000 + idx) as u64);
                        return;
                    }
                }
            }
        }
    }
    regs.set_ret_int(0x5000_0001);
}

pub fn s_dlsym(env: &mut Environment, regs: &mut Regs) {
    let _handle = regs.arg_int(0);
    let sym_ptr = regs.arg_int(1);
    let sym = unsafe { guest_string(sym_ptr) }.unwrap_or_default();
    if sym.is_empty() {
        regs.set_ret_int(0);
        return;
    }
    if let Some(&addr) = lookup_symbol(&env.defined_symbols, &sym) {
        regs.set_ret_int(addr);
        return;
    }
    if let Some(&addr) = lookup_symbol(&env.hle_variables, &sym) {
        regs.set_ret_int(addr);
        return;
    }
    if let Some(stub) = env.host_stub_for_symbol(&sym) {
        regs.set_ret_int(stub);
        return;
    }
    log_dbg!("dlsym: unresolved symbol {:?}", sym);
    regs.set_ret_int(0);
}

pub fn s_dladdr(env: &mut Environment, regs: &mut Regs) {
    let addr = regs.arg_int(0);
    let info_ptr = regs.arg_int(1);
    if info_ptr == 0 {
        regs.set_ret_int(0);
        return;
    }
    // Dl_info: { dli_fname: u64, dli_fbase: u64, dli_sname: u64, dli_saddr: u64 }
    let base = env
        .images
        .first()
        .map(|i| i.runtime_base)
        .unwrap_or(0x1000_0000);
    let fname = guest_strdup("/App");
    unsafe {
        guest_write_u64(info_ptr, fname);
        guest_write_u64(info_ptr + 8, base);
        guest_write_u64(info_ptr + 16, fname);
        guest_write_u64(info_ptr + 24, addr);
    }
    regs.set_ret_int(1);
}

pub fn s_dlclose(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(0);
}

pub fn s_dlerror(_env: &mut Environment, regs: &mut Regs) {
    regs.set_ret_int(0);
}

// ---------------------------------------------------------------------------
// C++ ABI (libc++ / libc++abi) & Swift runtime stubs
// ---------------------------------------------------------------------------

pub fn s_cpp_new(_env: &mut Environment, regs: &mut Regs) {
    let size = regs.arg_int(0).max(16);
    let ptr = guest_malloc(size).to_bits();
    regs.set_ret_int(ptr);
}

pub fn s_cpp_delete(_env: &mut Environment, regs: &mut Regs) {
    let ptr = regs.arg_int(0);
    if ptr != 0 {
        guest_free(i2d64_core::mem::MutVoidPtr::from_bits(ptr));
    }
    regs.set_ret_int(0);
}

pub fn s_cxa_guard_acquire(_env: &mut Environment, regs: &mut Regs) {
    let guard = regs.arg_int(0);
    if guard == 0 {
        regs.set_ret_int(0);
        return;
    }
    let initialized = unsafe { *(guard as *const u8) };
    if initialized == 0 {
        regs.set_ret_int(1);
    } else {
        regs.set_ret_int(0);
    }
}

pub fn s_cxa_guard_release(_env: &mut Environment, regs: &mut Regs) {
    let guard = regs.arg_int(0);
    if guard != 0 {
        unsafe { *(guard as *mut u8) = 1 };
    }
    regs.set_ret_int(0);
}

pub fn s_cxa_allocate_exception(_env: &mut Environment, regs: &mut Regs) {
    let size = regs.arg_int(0).max(64) + 128;
    let ptr = guest_malloc(size).to_bits();
    regs.set_ret_int(if ptr != 0 { ptr + 128 } else { 0 });
}

// ---------------------------------------------------------------------------
// Darwin ARM64 `libc++` `std::__1::basic_string<char>` (`_LIBCPP_ABI_ALTERNATE_STRING_LAYOUT`)
// ---------------------------------------------------------------------------

unsafe fn libcpp_string_read_bytes(this: GuestUSize) -> Vec<u8> {
    if this < 0x10000 {
        return Vec::new();
    }
    let tag = unsafe { *((this + 23) as *const u8) };
    if (tag & 0x80) != 0 {
        let data_ptr = unsafe { crate::guest_read_u64(this) };
        let size = unsafe { crate::guest_read_u64(this + 8) as usize }.min(16 * 1024 * 1024);
        if data_ptr >= 0x10000 && size > 0 {
            let slice = unsafe { std::slice::from_raw_parts(data_ptr as *const u8, size) };
            return slice.to_vec();
        }
        Vec::new()
    } else {
        let size = (tag & 0x7f).min(22) as usize;
        let slice = unsafe { std::slice::from_raw_parts(this as *const u8, size) };
        slice.to_vec()
    }
}

unsafe fn libcpp_string_write_bytes(this: GuestUSize, bytes: &[u8], min_cap: usize) {
    if this < 0x10000 {
        return;
    }
    let len = bytes.len();
    if len <= 22 && min_cap <= 22 {
        unsafe {
            crate::guest_zero(this, 24);
            if len > 0 {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), this as *mut u8, len);
            }
            *((this + 23) as *mut u8) = len as u8;
        }
    } else {
        let cap = (len.max(min_cap) + 16) & !15;
        let buf = guest_malloc(cap as GuestUSize).to_bits();
        if buf != 0 {
            unsafe {
                crate::guest_zero(buf, cap);
                if len > 0 {
                    std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf as *mut u8, len);
                }
                crate::guest_write_u64(this, buf);
                crate::guest_write_u64(this + 8, len as u64);
                crate::guest_write_u64(this + 16, (cap as u64) | (1u64 << 63));
            }
        }
    }
}

/// `std::__1::basic_string<char>::__init(char const*, unsigned long)`
pub fn s_libcpp_string_init_pkcm(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let s_ptr = regs.arg_int(1);
    let sz = (regs.arg_int(2) as usize).min(16 * 1024 * 1024);
    let bytes = if s_ptr >= 0x10000 && sz > 0 {
        unsafe { std::slice::from_raw_parts(s_ptr as *const u8, sz).to_vec() }
    } else {
        Vec::new()
    };
    unsafe { libcpp_string_write_bytes(this, &bytes, sz) };
    regs.set_ret_int(this);
}

/// `std::__1::basic_string<char>::__init(char const*, unsigned long, unsigned long)`
pub fn s_libcpp_string_init_pkcmm(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let s_ptr = regs.arg_int(1);
    let sz = (regs.arg_int(2) as usize).min(16 * 1024 * 1024);
    let reserve = (regs.arg_int(3) as usize).min(16 * 1024 * 1024);
    let bytes = if s_ptr >= 0x10000 && sz > 0 {
        unsafe { std::slice::from_raw_parts(s_ptr as *const u8, sz).to_vec() }
    } else {
        Vec::new()
    };
    unsafe { libcpp_string_write_bytes(this, &bytes, reserve.max(sz)) };
    regs.set_ret_int(this);
}

/// `std::__1::basic_string<char>::__init(unsigned long, char)`
pub fn s_libcpp_string_init_mc(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let n = (regs.arg_int(1) as usize).min(16 * 1024 * 1024);
    let ch = (regs.arg_int(2) & 0xff) as u8;
    let bytes = vec![ch; n];
    unsafe { libcpp_string_write_bytes(this, &bytes, n) };
    regs.set_ret_int(this);
}

/// `std::__1::basic_string<char>::basic_string(basic_string const&)` and `operator=(basic_string const&)`
pub fn s_libcpp_string_copy(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let other = regs.arg_int(1);
    let bytes = unsafe { libcpp_string_read_bytes(other) };
    unsafe { libcpp_string_write_bytes(this, &bytes, bytes.len()) };
    regs.set_ret_int(this);
}

/// `std::__1::basic_string<char>::basic_string(basic_string const&, unsigned long, unsigned long, allocator const&)`
pub fn s_libcpp_string_substr_ctor(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let other = regs.arg_int(1);
    let pos = regs.arg_int(2) as usize;
    let n = regs.arg_int(3) as usize;
    let bytes = unsafe { libcpp_string_read_bytes(other) };
    let slice = if pos < bytes.len() {
        let end = pos.saturating_add(n).min(bytes.len());
        &bytes[pos..end]
    } else {
        &[][..]
    };
    unsafe { libcpp_string_write_bytes(this, slice, slice.len()) };
    regs.set_ret_int(this);
}

/// `std::__1::basic_string<char>::~basic_string()`
pub fn s_libcpp_string_dtor(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    if this >= 0x10000 {
        unsafe { crate::guest_zero(this, 24) };
    }
    regs.set_ret_int(this);
}

/// `std::__1::basic_string<char>::assign(char const*)`
pub fn s_libcpp_string_assign_pkc(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let s_ptr = regs.arg_int(1);
    let s = unsafe { crate::guest_string(s_ptr) }.unwrap_or_default();
    unsafe { libcpp_string_write_bytes(this, s.as_bytes(), s.len()) };
    regs.set_ret_int(this);
}

/// `std::__1::basic_string<char>::assign(char const*, unsigned long)`
pub fn s_libcpp_string_assign_pkcm(env: &mut Environment, regs: &mut Regs) {
    s_libcpp_string_init_pkcm(env, regs);
}

/// `std::__1::basic_string<char>::append(char const*)`
pub fn s_libcpp_string_append_pkc(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let s_ptr = regs.arg_int(1);
    let mut bytes = unsafe { libcpp_string_read_bytes(this) };
    if let Some(s) = unsafe { crate::guest_string(s_ptr) } {
        bytes.extend_from_slice(s.as_bytes());
    }
    unsafe { libcpp_string_write_bytes(this, &bytes, bytes.len()) };
    regs.set_ret_int(this);
}

/// `std::__1::basic_string<char>::append(char const*, unsigned long)`
pub fn s_libcpp_string_append_pkcm(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let s_ptr = regs.arg_int(1);
    let sz = (regs.arg_int(2) as usize).min(16 * 1024 * 1024);
    let mut bytes = unsafe { libcpp_string_read_bytes(this) };
    if s_ptr >= 0x10000 && sz > 0 {
        let extra = unsafe { std::slice::from_raw_parts(s_ptr as *const u8, sz) };
        bytes.extend_from_slice(extra);
    }
    unsafe { libcpp_string_write_bytes(this, &bytes, bytes.len()) };
    regs.set_ret_int(this);
}

/// `std::__1::basic_string<char>::append(unsigned long, char)`
pub fn s_libcpp_string_append_mc(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let n = (regs.arg_int(1) as usize).min(16 * 1024 * 1024);
    let ch = (regs.arg_int(2) & 0xff) as u8;
    let mut bytes = unsafe { libcpp_string_read_bytes(this) };
    bytes.resize(bytes.len() + n, ch);
    unsafe { libcpp_string_write_bytes(this, &bytes, bytes.len()) };
    regs.set_ret_int(this);
}

/// `std::__1::basic_string<char>::push_back(char)`
pub fn s_libcpp_string_push_back(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let ch = (regs.arg_int(1) & 0xff) as u8;
    let mut bytes = unsafe { libcpp_string_read_bytes(this) };
    bytes.push(ch);
    unsafe { libcpp_string_write_bytes(this, &bytes, bytes.len()) };
    regs.set_ret_int(0);
}

/// `std::__1::basic_string<char>::reserve(unsigned long)`
pub fn s_libcpp_string_reserve(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let cap = (regs.arg_int(1) as usize).min(16 * 1024 * 1024);
    let bytes = unsafe { libcpp_string_read_bytes(this) };
    unsafe { libcpp_string_write_bytes(this, &bytes, cap) };
    regs.set_ret_int(0);
}

/// `std::__1::basic_string<char>::resize(unsigned long, char)`
pub fn s_libcpp_string_resize(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let n = (regs.arg_int(1) as usize).min(16 * 1024 * 1024);
    let ch = (regs.arg_int(2) & 0xff) as u8;
    let mut bytes = unsafe { libcpp_string_read_bytes(this) };
    bytes.resize(n, ch);
    unsafe { libcpp_string_write_bytes(this, &bytes, bytes.len()) };
    regs.set_ret_int(0);
}

/// `std::__1::basic_string<char>::compare(...)`
pub fn s_libcpp_string_compare_pkc(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let s_ptr = regs.arg_int(1);
    let a = unsafe { libcpp_string_read_bytes(this) };
    let b = unsafe { crate::guest_string(s_ptr) }.unwrap_or_default();
    let ord = match a.as_slice().cmp(b.as_bytes()) {
        std::cmp::Ordering::Less => -1i64 as u64,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    };
    regs.set_ret_int(ord);
}

/// `std::__1::basic_string<char>::insert(unsigned long, char const*)`
pub fn s_libcpp_string_insert_mpkc(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let pos = regs.arg_int(1) as usize;
    let s_ptr = regs.arg_int(2);
    let mut bytes = unsafe { libcpp_string_read_bytes(this) };
    if let Some(s) = unsafe { crate::guest_string(s_ptr) } {
        let idx = pos.min(bytes.len());
        bytes.splice(idx..idx, s.as_bytes().iter().copied());
        unsafe { libcpp_string_write_bytes(this, &bytes, bytes.len()) };
    }
    regs.set_ret_int(this);
}

/// `std::__1::basic_string<char>::insert(unsigned long, char const*, unsigned long)`
pub fn s_libcpp_string_insert_mpkcm(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let pos = regs.arg_int(1) as usize;
    let s_ptr = regs.arg_int(2);
    let n = (regs.arg_int(3) as usize).min(16 * 1024 * 1024);
    let mut bytes = unsafe { libcpp_string_read_bytes(this) };
    if s_ptr >= 0x1000 && n > 0 {
        let extra = unsafe { std::slice::from_raw_parts(s_ptr as *const u8, n) };
        let idx = pos.min(bytes.len());
        bytes.splice(idx..idx, extra.iter().copied());
        unsafe { libcpp_string_write_bytes(this, &bytes, bytes.len()) };
    }
    regs.set_ret_int(this);
}

/// `std::__1::basic_string<char>::insert(unsigned long, unsigned long, char)`
pub fn s_libcpp_string_insert_mmc(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let pos = regs.arg_int(1) as usize;
    let n = (regs.arg_int(2) as usize).min(16 * 1024 * 1024);
    let ch = (regs.arg_int(3) & 0xff) as u8;
    let mut bytes = unsafe { libcpp_string_read_bytes(this) };
    let idx = pos.min(bytes.len());
    bytes.splice(idx..idx, std::iter::repeat_n(ch, n));
    unsafe { libcpp_string_write_bytes(this, &bytes, bytes.len()) };
    regs.set_ret_int(this);
}

/// `std::__1::basic_string<char>::replace(unsigned long, unsigned long, char const*, unsigned long)`
pub fn s_libcpp_string_replace_mm_pkcm(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let pos = regs.arg_int(1) as usize;
    let len1 = regs.arg_int(2) as usize;
    let s_ptr = regs.arg_int(3);
    let len2 = (regs.arg_int(4) as usize).min(16 * 1024 * 1024);
    let mut bytes = unsafe { libcpp_string_read_bytes(this) };
    let start = pos.min(bytes.len());
    let end = start.saturating_add(len1).min(bytes.len());
    let repl: Vec<u8> = if s_ptr >= 0x1000 && len2 > 0 {
        unsafe { std::slice::from_raw_parts(s_ptr as *const u8, len2).to_vec() }
    } else {
        Vec::new()
    };
    bytes.splice(start..end, repl);
    unsafe { libcpp_string_write_bytes(this, &bytes, bytes.len()) };
    regs.set_ret_int(this);
}

/// `std::__1::basic_string<char>::replace(unsigned long, unsigned long, char const*)`
pub fn s_libcpp_string_replace_mm_pkc(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let pos = regs.arg_int(1) as usize;
    let len1 = regs.arg_int(2) as usize;
    let s_ptr = regs.arg_int(3);
    let mut bytes = unsafe { libcpp_string_read_bytes(this) };
    let start = pos.min(bytes.len());
    let end = start.saturating_add(len1).min(bytes.len());
    let repl = unsafe { crate::guest_string(s_ptr) }.unwrap_or_default();
    bytes.splice(start..end, repl.as_bytes().iter().copied());
    unsafe { libcpp_string_write_bytes(this, &bytes, bytes.len()) };
    regs.set_ret_int(this);
}

/// `std::__1::basic_string<char>::replace(unsigned long, unsigned long, unsigned long, char)`
pub fn s_libcpp_string_replace_mm_mc(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let pos = regs.arg_int(1) as usize;
    let len1 = regs.arg_int(2) as usize;
    let n = (regs.arg_int(3) as usize).min(16 * 1024 * 1024);
    let ch = (regs.arg_int(4) & 0xff) as u8;
    let mut bytes = unsafe { libcpp_string_read_bytes(this) };
    let start = pos.min(bytes.len());
    let end = start.saturating_add(len1).min(bytes.len());
    bytes.splice(start..end, std::iter::repeat_n(ch, n));
    unsafe { libcpp_string_write_bytes(this, &bytes, bytes.len()) };
    regs.set_ret_int(this);
}

/// `std::__1::basic_string<char>::erase(unsigned long, unsigned long)`
pub fn s_libcpp_string_erase_mm(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let pos = regs.arg_int(1) as usize;
    let n = regs.arg_int(2) as usize;
    let mut bytes = unsafe { libcpp_string_read_bytes(this) };
    if pos < bytes.len() {
        let end = pos.saturating_add(n).min(bytes.len());
        bytes.drain(pos..end);
        unsafe { libcpp_string_write_bytes(this, &bytes, bytes.len()) };
    }
    regs.set_ret_int(this);
}

/// `std::__1::basic_string<char>::find(char const*, unsigned long, unsigned long) const`
pub fn s_libcpp_string_find_pkc_mm(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let s_ptr = regs.arg_int(1);
    let pos = regs.arg_int(2) as usize;
    let n = (regs.arg_int(3) as usize).min(16 * 1024 * 1024);
    let hay = unsafe { libcpp_string_read_bytes(this) };
    if n == 0 {
        regs.set_ret_int(if pos <= hay.len() { pos as u64 } else { u64::MAX });
        return;
    }
    if s_ptr >= 0x1000 && pos < hay.len() && n <= hay.len() {
        let needle = unsafe { std::slice::from_raw_parts(s_ptr as *const u8, n) };
        if let Some(off) = hay[pos..].windows(n).position(|w| w == needle) {
            regs.set_ret_int((pos + off) as u64);
            return;
        }
    }
    regs.set_ret_int(u64::MAX);
}

/// `std::__1::basic_string<char>::find(char, unsigned long) const`
pub fn s_libcpp_string_find_c_m(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let ch = (regs.arg_int(1) & 0xff) as u8;
    let pos = regs.arg_int(2) as usize;
    let hay = unsafe { libcpp_string_read_bytes(this) };
    if pos < hay.len() {
        if let Some(off) = hay[pos..].iter().position(|&b| b == ch) {
            regs.set_ret_int((pos + off) as u64);
            return;
        }
    }
    regs.set_ret_int(u64::MAX);
}

/// `std::__1::basic_string<char>::rfind(char, unsigned long) const`
pub fn s_libcpp_string_rfind_c_m(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let ch = (regs.arg_int(1) & 0xff) as u8;
    let pos = regs.arg_int(2) as usize;
    let hay = unsafe { libcpp_string_read_bytes(this) };
    if !hay.is_empty() {
        let limit = pos.saturating_add(1).min(hay.len());
        if let Some(idx) = hay[..limit].iter().rposition(|&b| b == ch) {
            regs.set_ret_int(idx as u64);
            return;
        }
    }
    regs.set_ret_int(u64::MAX);
}

/// `std::__1::basic_string<char>::rfind(char const*, unsigned long, unsigned long) const`
pub fn s_libcpp_string_rfind_pkc_mm(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let s_ptr = regs.arg_int(1);
    let pos = regs.arg_int(2) as usize;
    let n = (regs.arg_int(3) as usize).min(16 * 1024 * 1024);
    let hay = unsafe { libcpp_string_read_bytes(this) };
    if n == 0 {
        regs.set_ret_int(pos.min(hay.len()) as u64);
        return;
    }
    if s_ptr >= 0x1000 && n <= hay.len() {
        let needle = unsafe { std::slice::from_raw_parts(s_ptr as *const u8, n) };
        let max_start = pos.min(hay.len() - n);
        for i in (0..=max_start).rev() {
            if &hay[i..i + n] == needle {
                regs.set_ret_int(i as u64);
                return;
            }
        }
    }
    regs.set_ret_int(u64::MAX);
}

/// `std::__1::basic_string<char>::at(unsigned long)`
pub fn s_libcpp_string_at(_env: &mut Environment, regs: &mut Regs) {
    let this = regs.arg_int(0);
    let pos = regs.arg_int(1) as usize;
    if this < 0x10000 {
        regs.set_ret_int(0);
        return;
    }
    let tag = unsafe { *((this + 23) as *const u8) };
    let base = if (tag & 0x80) != 0 {
        unsafe { crate::guest_read_u64(this) }
    } else {
        this
    };
    regs.set_ret_int(base.wrapping_add(pos as u64));
}

pub fn s_libcpp_chrono_now(_env: &mut Environment, regs: &mut Regs) {
    let ns = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(1_730_000_000_000_000_000);
    regs.set_ret_int(ns);
}

pub fn s_swift_allocObject(_env: &mut Environment, regs: &mut Regs) {
    let metadata = regs.arg_int(0);
    let required_size = regs.arg_int(1).max(64);
    let ptr = guest_malloc(required_size).to_bits();
    if ptr != 0 {
        unsafe {
            crate::guest_zero(ptr, required_size as usize);
            guest_write_u64(ptr, metadata);
            guest_write_u64(ptr + 8, 2); // inline refcount
        }
    }
    regs.set_ret_int(ptr);
}

pub fn s_swift_retain(_env: &mut Environment, regs: &mut Regs) {
    let obj = regs.arg_int(0);
    regs.set_ret_int(obj);
}

pub fn register(tables: &mut Vec<(&'static str, HostFn)>) {
    let entries: &[(&'static str, HostFn)] = &[
        // GCD
        ("dispatch_get_main_queue", s_dispatch_get_main_queue),
        ("dispatch_get_global_queue", s_dispatch_get_global_queue),
        ("dispatch_queue_create", s_dispatch_queue_create),
        (
            "dispatch_queue_attr_make_with_qos_class",
            s_dispatch_queue_attr_make_with_qos_class,
        ),
        ("dispatch_once", s_dispatch_once),
        ("dispatch_once_f", s_dispatch_once_f),
        ("dispatch_sync", s_dispatch_sync),
        ("dispatch_sync_f", s_dispatch_sync_f),
        ("dispatch_async", s_dispatch_async),
        ("dispatch_async_f", s_dispatch_async_f),
        ("dispatch_after", s_dispatch_after),
        ("dispatch_after_f", s_dispatch_after_f),
        ("dispatch_semaphore_create", s_dispatch_semaphore_create),
        ("dispatch_semaphore_wait", s_dispatch_semaphore_wait),
        ("dispatch_semaphore_signal", s_dispatch_semaphore_signal),
        ("dispatch_group_create", s_dispatch_group_create),
        ("dispatch_group_async", s_dispatch_group_async),
        ("dispatch_group_enter", s_dispatch_group_enter),
        ("dispatch_group_leave", s_dispatch_group_leave),
        ("dispatch_group_notify", s_dispatch_group_notify),
        ("dispatch_group_wait", s_dispatch_group_wait),
        ("dispatch_time", s_dispatch_time),
        ("dispatch_walltime", s_dispatch_time),
        ("dispatch_source_create", s_dispatch_source_create),
        ("dispatch_source_set_timer", s_dispatch_noop),
        ("dispatch_source_set_event_handler", s_dispatch_noop),
        ("dispatch_source_cancel", s_dispatch_noop),
        ("dispatch_resume", s_dispatch_noop),
        ("dispatch_suspend", s_dispatch_noop),
        ("dispatch_retain", s_dispatch_retain),
        ("dispatch_release", s_dispatch_noop),
        // Blocks
        ("_Block_copy", s_Block_copy),
        ("_Block_release", s_Block_release),
        ("_Block_object_assign", s_Block_object_assign),
        ("_Block_object_dispose", s_Block_object_dispose),
        // Pthreads & unfair locks
        ("pthread_self", s_pthread_self),
        ("pthread_main_np", s_pthread_main_np),
        ("pthread_equal", s_pthread_equal),
        ("pthread_once", s_pthread_once),
        ("pthread_key_create", s_pthread_key_create),
        ("pthread_key_delete", s_pthread_key_delete),
        ("pthread_setspecific", s_pthread_setspecific),
        ("pthread_getspecific", s_pthread_getspecific),
        ("pthread_mutex_init", s_pthread_ok),
        ("pthread_mutex_lock", s_pthread_ok),
        ("pthread_mutex_trylock", s_pthread_ok),
        ("pthread_mutex_unlock", s_pthread_ok),
        ("pthread_mutex_destroy", s_pthread_ok),
        ("pthread_mutexattr_init", s_pthread_ok),
        ("pthread_mutexattr_settype", s_pthread_ok),
        ("pthread_mutexattr_setpshared", s_pthread_ok),
        ("pthread_mutexattr_destroy", s_pthread_ok),
        ("pthread_rwlock_init", s_pthread_ok),
        ("pthread_rwlock_rdlock", s_pthread_ok),
        ("pthread_rwlock_tryrdlock", s_pthread_ok),
        ("pthread_rwlock_wrlock", s_pthread_ok),
        ("pthread_rwlock_trywrlock", s_pthread_ok),
        ("pthread_rwlock_unlock", s_pthread_ok),
        ("pthread_rwlock_destroy", s_pthread_ok),
        ("pthread_cond_init", s_pthread_ok),
        ("pthread_cond_wait", s_pthread_ok),
        ("pthread_cond_timedwait", s_pthread_ok),
        ("pthread_cond_timedwait_relative_np", s_pthread_ok),
        ("pthread_cond_signal", s_pthread_ok),
        ("pthread_cond_broadcast", s_pthread_ok),
        ("pthread_cond_destroy", s_pthread_ok),
        ("pthread_condattr_init", s_pthread_ok),
        ("pthread_condattr_destroy", s_pthread_ok),
        ("pthread_attr_init", s_pthread_ok),
        ("pthread_attr_setstacksize", s_pthread_ok),
        ("pthread_attr_getstacksize", s_pthread_ok),
        ("pthread_attr_setdetachstate", s_pthread_ok),
        ("pthread_attr_setschedparam", s_pthread_ok),
        ("pthread_attr_setschedpolicy", s_pthread_ok),
        ("pthread_attr_destroy", s_pthread_ok),
        ("pthread_get_stackaddr_np", s_pthread_get_stackaddr_np),
        ("pthread_get_stacksize_np", s_pthread_get_stacksize_np),
        ("pthread_setname_np", s_pthread_ok),
        ("pthread_getname_np", s_pthread_ok),
        ("pthread_mach_thread_np", s_pthread_mach_thread_np),
        ("pthread_create", s_pthread_create),
        ("pthread_join", s_pthread_ok),
        ("pthread_detach", s_pthread_ok),
        ("os_unfair_lock_lock", s_pthread_ok),
        ("os_unfair_lock_trylock", s_pthread_main_np),
        ("os_unfair_lock_unlock", s_pthread_ok),
        // dyld & dlfcn
        ("_dyld_image_count", s_dyld_image_count),
        ("_dyld_get_image_header", s_dyld_get_image_header),
        ("_dyld_get_image_vmaddr_slide", s_dyld_get_image_vmaddr_slide),
        ("_dyld_get_image_name", s_dyld_get_image_name),
        (
            "_dyld_register_func_for_add_image",
            s_dyld_register_func_for_add_image,
        ),
        ("_dyld_register_func_for_remove_image", s_pthread_ok),
        ("_NSGetExecutablePath", s_NSGetExecutablePath),
        ("_NSGetEnviron", s_NSGetEnviron),
        ("dlopen", s_dlopen),
        ("dlsym", s_dlsym),
        ("dladdr", s_dladdr),
        ("dlclose", s_dlclose),
        ("dlerror", s_dlerror),
        // C++ ABI
        ("__cxa_atexit", s_pthread_ok),
        ("__cxa_finalize", s_pthread_ok),
        ("__cxa_guard_acquire", s_cxa_guard_acquire),
        ("__cxa_guard_release", s_cxa_guard_release),
        ("__cxa_guard_abort", s_pthread_ok),
        ("__cxa_allocate_exception", s_cxa_allocate_exception),
        ("__cxa_free_exception", s_pthread_ok),
        ("__cxa_throw", s_pthread_ok),
        ("__cxa_begin_catch", s_swift_retain),
        ("__cxa_end_catch", s_pthread_ok),
        ("__cxa_pure_virtual", s_pthread_ok),
        ("_Znwm", s_cpp_new),
        ("_Znam", s_cpp_new),
        ("_ZnwmRKSt9nothrow_t", s_cpp_new),
        ("_ZnamRKSt9nothrow_t", s_cpp_new),
        ("_ZdlPv", s_cpp_delete),
        ("_ZdaPv", s_cpp_delete),
        ("_ZdlPvRKSt9nothrow_t", s_cpp_delete),
        ("_ZdaPvRKSt9nothrow_t", s_cpp_delete),
        ("_ZdlPvm", s_cpp_delete),
        ("_ZdaPvm", s_cpp_delete),
        ("_Unwind_Resume", s_pthread_ok),
        ("__gxx_personality_v0", s_pthread_ok),
        // Darwin libc++ std::__1::basic_string<char>
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE6__initEPKcm",
            s_libcpp_string_init_pkcm,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE6__initEPKcmm",
            s_libcpp_string_init_pkcmm,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE6__initEmc",
            s_libcpp_string_init_mc,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEEC1ERKS5_",
            s_libcpp_string_copy,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEEC2ERKS5_",
            s_libcpp_string_copy,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEEC1ERKS5_mmRKS4_",
            s_libcpp_string_substr_ctor,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEEC2ERKS5_mmRKS4_",
            s_libcpp_string_substr_ctor,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEEaSERKS5_",
            s_libcpp_string_copy,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEEaSEc",
            s_libcpp_string_push_back,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEED1Ev",
            s_libcpp_string_dtor,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEED2Ev",
            s_libcpp_string_dtor,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE6assignEPKc",
            s_libcpp_string_assign_pkc,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE6assignEPKcm",
            s_libcpp_string_assign_pkcm,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE6appendEPKc",
            s_libcpp_string_append_pkc,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE6appendEPKcm",
            s_libcpp_string_append_pkcm,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE6appendEmc",
            s_libcpp_string_append_mc,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE9push_backEc",
            s_libcpp_string_push_back,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE7reserveEm",
            s_libcpp_string_reserve,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE6resizeEmc",
            s_libcpp_string_resize,
        ),
        (
            "_ZNKSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE7compareEPKc",
            s_libcpp_string_compare_pkc,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE6insertEmPKc",
            s_libcpp_string_insert_mpkc,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE6insertEmPKcm",
            s_libcpp_string_insert_mpkcm,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE6insertEmmc",
            s_libcpp_string_insert_mmc,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE7replaceEmmPKcm",
            s_libcpp_string_replace_mm_pkcm,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE7replaceEmmPKc",
            s_libcpp_string_replace_mm_pkc,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE7replaceEmmmc",
            s_libcpp_string_replace_mm_mc,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE5eraseEmm",
            s_libcpp_string_erase_mm,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE6assignEmc",
            s_libcpp_string_init_mc,
        ),
        (
            "_ZNKSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE4findEPKcmm",
            s_libcpp_string_find_pkc_mm,
        ),
        (
            "_ZNKSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE4findEcm",
            s_libcpp_string_find_c_m,
        ),
        (
            "_ZNKSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE5rfindEPKcmm",
            s_libcpp_string_rfind_pkc_mm,
        ),
        (
            "_ZNKSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE5rfindEcm",
            s_libcpp_string_rfind_c_m,
        ),
        (
            "_ZNSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE2atEm",
            s_libcpp_string_at,
        ),
        (
            "_ZNKSt3__112basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEE2atEm",
            s_libcpp_string_at,
        ),
        (
            "_ZNSt3__16chrono12steady_clock3nowEv",
            s_libcpp_chrono_now,
        ),
        (
            "_ZNSt3__16chrono12system_clock3nowEv",
            s_libcpp_chrono_now,
        ),
        // Darwin libc++ mutex / condition_variable / ios_base / locale / thread
        ("_ZNSt3__15mutex4lockEv", s_pthread_ok),
        ("_ZNSt3__15mutex6unlockEv", s_pthread_ok),
        ("_ZNSt3__15mutex8try_lockEv", s_pthread_main_np),
        ("_ZNSt3__15mutexD1Ev", s_pthread_ok),
        ("_ZNSt3__15mutexD2Ev", s_pthread_ok),
        ("_ZNSt3__115recursive_mutexC1Ev", s_pthread_ok),
        ("_ZNSt3__115recursive_mutexC2Ev", s_pthread_ok),
        ("_ZNSt3__115recursive_mutex4lockEv", s_pthread_ok),
        ("_ZNSt3__115recursive_mutex6unlockEv", s_pthread_ok),
        ("_ZNSt3__115recursive_mutex8try_lockEv", s_pthread_main_np),
        ("_ZNSt3__115recursive_mutexD1Ev", s_pthread_ok),
        ("_ZNSt3__115recursive_mutexD2Ev", s_pthread_ok),
        ("_ZNSt3__118condition_variable4waitERNS_11unique_lockINS_5mutexEEE", s_pthread_ok),
        ("_ZNSt3__118condition_variable10notify_oneEv", s_pthread_ok),
        ("_ZNSt3__118condition_variable10notify_allEv", s_pthread_ok),
        ("_ZNSt3__118condition_variableD1Ev", s_pthread_ok),
        ("_ZNSt3__118condition_variableD2Ev", s_pthread_ok),
        ("_ZNSt3__18ios_base4initEPv", s_pthread_ok),
        ("_ZNSt3__18ios_base5clearEj", s_pthread_ok),
        ("_ZNSt3__16localeC1Ev", s_pthread_ok),
        ("_ZNSt3__16localeC2Ev", s_pthread_ok),
        ("_ZNSt3__16localeC1ERKS0_", s_pthread_ok),
        ("_ZNSt3__16localeC2ERKS0_", s_pthread_ok),
        ("_ZNSt3__16localeD1Ev", s_pthread_ok),
        ("_ZNSt3__16localeD2Ev", s_pthread_ok),
        // Swift runtime boundary
        ("swift_allocObject", s_swift_allocObject),
        ("swift_retain", s_swift_retain),
        ("swift_release", s_pthread_ok),
        ("swift_bridgeObjectRetain", s_swift_retain),
        ("swift_bridgeObjectRelease", s_pthread_ok),
        ("swift_unknownObjectRetain", s_swift_retain),
        ("swift_unknownObjectRelease", s_pthread_ok),
        ("swift_once", s_pthread_once),
        ("swift_beginAccess", s_pthread_ok),
        ("swift_endAccess", s_pthread_ok),
    ];
    tables.extend_from_slice(entries);
}

pub fn init(env: &mut Environment) {
    let main_q = crate::state(env).objc.alloc_object("OS_dispatch_queue");
    let global_q = crate::state(env).objc.alloc_object("OS_dispatch_queue");
    crate::state(env).dispatch.main_queue_ptr = main_q;
    crate::state(env).dispatch.global_queue_ptr = global_q;

    env.register_hle_variable("__dispatch_main_q", main_q);
    env.register_hle_variable("_dispatch_main_q", main_q);

    let blk_cls = crate::state(env)
        .objc
        .ensure_class("NSBlock", Some("NSObject"));
    env.register_hle_variable("__NSConcreteStackBlock", blk_cls);
    env.register_hle_variable("__NSConcreteGlobalBlock", blk_cls);
    env.register_hle_variable("__NSConcreteMallocBlock", blk_cls);
    env.register_hle_variable("_NSConcreteStackBlock", blk_cls);
    env.register_hle_variable("_NSConcreteGlobalBlock", blk_cls);
    env.register_hle_variable("_NSConcreteMallocBlock", blk_cls);
}
