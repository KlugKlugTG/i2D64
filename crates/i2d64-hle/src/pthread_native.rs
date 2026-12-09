//! Android's POSIX synchronization objects for guest pthreads.
//! Darwin and Bionic use different object layouts, so keep the native
//! objects beside the guest state and use guest addresses as keys.

use super::{pthread_handle, DEFAULT_PRIORITY};
use crate::{guest_read_u64, guest_write_u64};
use i2d64_core::{
    abi::{HostFn, Regs},
    env::{Environment, GuestSession},
};
use std::{cell::UnsafeCell, collections::HashMap, ptr, sync::Arc, thread::JoinHandle};

type Worker = JoinHandle<Result<u64, String>>;

#[derive(Default)]
pub(super) struct Pthreads {
    workers: HashMap<u64, Worker>,
    mutexes: HashMap<u64, Arc<NativeMutex>>,
    conditions: HashMap<u64, Arc<NativeCond>>,
}

struct NativeMutex(UnsafeCell<libc::pthread_mutex_t>);
struct NativeCond(UnsafeCell<libc::pthread_cond_t>);

// SAFETY: Bionic owns the synchronization state inside these cells.
unsafe impl Send for NativeMutex {}
unsafe impl Sync for NativeMutex {}
unsafe impl Send for NativeCond {}
unsafe impl Sync for NativeCond {}

impl Drop for NativeMutex {
    fn drop(&mut self) {
        unsafe { libc::pthread_mutex_destroy(self.0.get()) };
    }
}

impl Drop for NativeCond {
    fn drop(&mut self) {
        unsafe { libc::pthread_cond_destroy(self.0.get()) };
    }
}

fn native(env: &mut Environment) -> &mut Pthreads {
    &mut crate::state(env).dispatch.native
}

fn result(regs: &mut Regs, errno: i32) {
    regs.set_ret_i32(if errno == 0 {
        0
    } else {
        i2d64_core::memory::translate_errno(errno)
    });
}

pub(super) fn create(
    env: &mut Environment,
    regs: &mut Regs,
    session: Arc<GuestSession>,
    handle: u64,
) {
    let (output, entry, argument) = (regs.x[0], regs.x[2], regs.x[3]);
    if output == 0 || entry == 0 {
        result(regs, libc::EINVAL);
        return;
    }
    match std::thread::Builder::new()
        .name("ios-worker".to_string())
        .spawn(move || {
            let result = session.run_worker(entry, argument, handle);
            if let Err(err) = &result {
                i2d64_log::log_error!("pthread worker {handle:#x} failed: {err}");
            }
            result
        }) {
        Ok(worker) => {
            let state = &mut crate::state(env).dispatch;
            state.thread_priorities.insert(handle, DEFAULT_PRIORITY);
            state.native.workers.insert(handle, worker);
            unsafe { guest_write_u64(output, handle) };
            result(regs, 0);
        }
        Err(_) => result(regs, libc::EAGAIN),
    }
}

fn join(env: &mut Environment, regs: &mut Regs) {
    let (handle, output) = (regs.x[0], regs.x[1]);
    if handle == pthread_handle(env) {
        result(regs, libc::EDEADLK);
        return;
    }
    let Some(worker) = native(env).workers.remove(&handle) else {
        result(regs, libc::ESRCH);
        return;
    };
    let lock = env.lock.clone();
    let depth = lock.release_all();
    let returned = worker.join();
    lock.reacquire(depth);
    match returned {
        Ok(Ok(value)) => {
            if output != 0 {
                unsafe { guest_write_u64(output, value) };
            }
            result(regs, 0);
        }
        _ => result(regs, libc::EINVAL),
    }
}

fn detach(env: &mut Environment, regs: &mut Regs) {
    let removed = native(env).workers.remove(&regs.x[0]);
    result(regs, if removed.is_some() { 0 } else { libc::ESRCH });
}

fn mutex(env: &mut Environment, address: u64) -> Arc<NativeMutex> {
    native(env)
        .mutexes
        .entry(address)
        .or_insert_with(|| {
            let lock = Arc::new(NativeMutex(UnsafeCell::new(unsafe { std::mem::zeroed() })));
            unsafe { libc::pthread_mutex_init(lock.0.get(), ptr::null()) };
            lock
        })
        .clone()
}

fn condition(env: &mut Environment, address: u64) -> Arc<NativeCond> {
    native(env)
        .conditions
        .entry(address)
        .or_insert_with(|| {
            let condition = Arc::new(NativeCond(UnsafeCell::new(unsafe { std::mem::zeroed() })));
            unsafe { libc::pthread_cond_init(condition.0.get(), ptr::null()) };
            condition
        })
        .clone()
}

fn mutex_init(env: &mut Environment, regs: &mut Regs) {
    native(env).mutexes.remove(&regs.x[0]);
    mutex(env, regs.x[0]);
    result(regs, 0);
}

fn mutex_destroy(env: &mut Environment, regs: &mut Regs) {
    native(env).mutexes.remove(&regs.x[0]);
    result(regs, 0);
}

fn mutex_lock(env: &mut Environment, regs: &mut Regs) {
    let mutex = mutex(env, regs.x[0]);
    let lock = env.lock.clone();
    let depth = lock.release_all();
    let code = unsafe { libc::pthread_mutex_lock(mutex.0.get()) };
    lock.reacquire(depth);
    result(regs, code);
}

fn mutex_trylock(env: &mut Environment, regs: &mut Regs) {
    let mutex = mutex(env, regs.x[0]);
    result(regs, unsafe { libc::pthread_mutex_trylock(mutex.0.get()) });
}

fn mutex_unlock(env: &mut Environment, regs: &mut Regs) {
    let mutex = mutex(env, regs.x[0]);
    result(regs, unsafe { libc::pthread_mutex_unlock(mutex.0.get()) });
}

fn cpp_mutex_trylock(env: &mut Environment, regs: &mut Regs) {
    mutex_trylock(env, regs);
    regs.set_ret_bool(regs.x[0] == 0);
}

fn cond_init(env: &mut Environment, regs: &mut Regs) {
    native(env).conditions.remove(&regs.x[0]);
    condition(env, regs.x[0]);
    result(regs, 0);
}

fn cond_destroy(env: &mut Environment, regs: &mut Regs) {
    native(env).conditions.remove(&regs.x[0]);
    result(regs, 0);
}

fn cond_signal(env: &mut Environment, regs: &mut Regs) {
    let cond = condition(env, regs.x[0]);
    result(regs, unsafe { libc::pthread_cond_signal(cond.0.get()) });
}

fn cond_broadcast(env: &mut Environment, regs: &mut Regs) {
    let cond = condition(env, regs.x[0]);
    result(regs, unsafe { libc::pthread_cond_broadcast(cond.0.get()) });
}

fn wait(
    env: &mut Environment,
    regs: &mut Regs,
    mutex_address: u64,
    deadline: Option<libc::timespec>,
) {
    if mutex_address == 0 {
        result(regs, libc::EINVAL);
        return;
    }
    let mutex = mutex(env, mutex_address);
    let cond = condition(env, regs.x[0]);
    let lock = env.lock.clone();
    let depth = lock.release_all();
    let code = unsafe {
        match deadline.as_ref() {
            Some(deadline) => libc::pthread_cond_timedwait(cond.0.get(), mutex.0.get(), deadline),
            None => libc::pthread_cond_wait(cond.0.get(), mutex.0.get()),
        }
    };
    lock.reacquire(depth);
    result(regs, code);
}

fn cond_wait(env: &mut Environment, regs: &mut Regs) {
    wait(env, regs, regs.x[1], None);
}

fn cond_timedwait(env: &mut Environment, regs: &mut Regs) {
    let address = regs.x[2];
    if address == 0 {
        result(regs, libc::EINVAL);
        return;
    }
    let deadline = libc::timespec {
        tv_sec: unsafe { guest_read_u64(address) } as libc::time_t,
        tv_nsec: unsafe { guest_read_u64(address + 8) } as libc::c_long,
    };
    wait(env, regs, regs.x[1], Some(deadline));
}

fn cpp_wait(env: &mut Environment, regs: &mut Regs) {
    let mutex = unsafe { guest_read_u64(regs.x[1]) };
    wait(env, regs, mutex, None);
}

fn cpp_timedwait(env: &mut Environment, regs: &mut Regs) {
    let mutex = unsafe { guest_read_u64(regs.x[1]) };
    let ns = regs
        .arg_i64(2)
        .saturating_sub(crate::libc::virtual_time_offset_ns() as i64)
        .max(0);
    let deadline = libc::timespec {
        tv_sec: (ns / 1_000_000_000) as libc::time_t,
        tv_nsec: (ns % 1_000_000_000) as libc::c_long,
    };
    wait(env, regs, mutex, Some(deadline));
}

pub(crate) fn register(table: &mut [(&str, HostFn)]) {
    let hooks: &[(&str, HostFn)] = &[
        ("pthread_join", join),
        ("pthread_detach", detach),
        ("pthread_mutex_init", mutex_init),
        ("pthread_mutex_destroy", mutex_destroy),
        ("pthread_mutex_lock", mutex_lock),
        ("pthread_mutex_trylock", mutex_trylock),
        ("pthread_mutex_unlock", mutex_unlock),
        ("pthread_cond_init", cond_init),
        ("pthread_cond_destroy", cond_destroy),
        ("pthread_cond_signal", cond_signal),
        ("pthread_cond_broadcast", cond_broadcast),
        ("pthread_cond_wait", cond_wait),
        ("pthread_cond_timedwait", cond_timedwait),
        ("_ZNSt3__15mutex4lockEv", mutex_lock),
        ("_ZNSt3__15mutex6unlockEv", mutex_unlock),
        ("_ZNSt3__15mutex8try_lockEv", cpp_mutex_trylock),
        ("_ZNSt3__15mutexD1Ev", mutex_destroy),
        ("_ZNSt3__15mutexD2Ev", mutex_destroy),
        ("_ZNSt3__118condition_variable4waitERNS_11unique_lockINS_5mutexEEE", cpp_wait),
        ("_ZNSt3__118condition_variable15__do_timed_waitERNS_11unique_lockINS_5mutexEEENS_6chrono10time_pointINS5_12system_clockENS5_8durationIxNS_5ratioILl1ELl1000000000EEEEEEE", cpp_timedwait),
        ("_ZNSt3__118condition_variable10notify_oneEv", cond_signal),
        ("_ZNSt3__118condition_variable10notify_allEv", cond_broadcast),
        ("_ZNSt3__118condition_variableD1Ev", cond_destroy),
        ("_ZNSt3__118condition_variableD2Ev", cond_destroy),
    ];
    for (name, handler) in table {
        if let Some((_, hook)) = hooks.iter().find(|(symbol, _)| symbol == name) {
            *handler = *hook;
        }
    }
}
