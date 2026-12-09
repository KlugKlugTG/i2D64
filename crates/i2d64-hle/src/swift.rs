/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

//! Swift standard library entry points.
//!
//! Swift binaries carry the generic half of the stdlib: `Hasher`'s
//! `combine`/`finalize`, `String`'s small-string fast paths and most of
//! `Hashable` are `@inlinable` and are therefore compiled into the app
//! itself. What remains in `libswiftCore.dylib` — and therefore has to be
//! answered here, because that dylib is routed to HLE — is the handful of
//! non-inlinable entry points. For `Hasher` those are the initializers: they
//! fill in the 72-byte hasher state that the inlined code then mutates.

use i2d64_core::abi::{HostFn, Regs};
use i2d64_core::env::Environment;
use i2d64_core::mem::GuestUSize;

/// Size of `Swift.Hasher` in bytes.
///
/// `Hasher` wraps `_Core`, which is `{ _buffer: _TailBuffer, _state: _State }`
/// — one `UInt64` of tail buffer followed by the eight `UInt64` SipHash state
/// words. Neither type is resilient: the layout is frozen in the stdlib ABI
/// and has been identical from Swift 5.0 through the current 6.x sources, so
/// writing all 72 bytes cannot overrun the caller's return slot.
pub const HASHER_SIZE: GuestUSize = 72;

/// SipHash-1-3 key, exactly as `Hasher._State` initializes it.
const SIPHASH_V0: u64 = 0x736f_6d65_7073_6575;
const SIPHASH_V1: u64 = 0x646f_7261_6e64_6f6d;
const SIPHASH_V2: u64 = 0x6c79_6765_6e65_7261;
const SIPHASH_V3: u64 = 0x7465_6462_7974_6573;

/// State owned by the Swift stdlib emulation.
#[derive(Debug, Clone, Copy)]
pub struct SwiftState {
    /// `Hasher._executionSeed`: mixed into every hasher the process creates.
    pub execution_seed: (u64, u64),
}

impl SwiftState {
    pub fn new() -> SwiftState {
        SwiftState {
            execution_seed: process_seed(),
        }
    }

    /// Deterministic variant, for tests.
    pub fn with_seed(seed: (u64, u64)) -> SwiftState {
        SwiftState {
            execution_seed: seed,
        }
    }
}

/// Per-process hashing seed.
///
/// The stdlib draws this from the platform RNG, or uses zeros when
/// `SWIFT_DETERMINISTIC_HASHING=1` (the supported way to make `Hasher`
/// repeatable, e.g. for reproducible tests). We honour the same switch, so a
/// guest that sets it gets hash values that are stable across runs.
fn process_seed() -> (u64, u64) {
    if let Ok(value) = std::env::var("SWIFT_DETERMINISTIC_HASHING") {
        if value.trim() == "1" {
            return (0, 0);
        }
    }
    let mut bytes = [0u8; 16];
    if let Ok(mut rng) = std::fs::File::open("/dev/urandom") {
        use std::io::Read;
        if rng.read_exact(&mut bytes).is_ok() {
            return (
                u64::from_le_bytes(bytes[..8].try_into().unwrap_or_default()),
                u64::from_le_bytes(bytes[8..].try_into().unwrap_or_default()),
            );
        }
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    (
        nanos ^ 0xa076_1d64_78bd_642f,
        nanos.rotate_left(29) ^ 0xe703_7ed1_a0b4_28db,
    )
}

/// The eight SipHash state words a fresh hasher starts from.
///
/// `Hasher(_seed:)` XORs the caller's seed into the first execution-seed word
/// only (`_State.init(seed:)` in `SipHash.swift`); every other word comes
/// straight from the execution seed. The four reserved words stay zero.
pub fn hasher_state(execution_seed: (u64, u64), seed: Option<u64>) -> [u64; 8] {
    let (word0, word1) = match seed {
        Some(seed) => (execution_seed.0 ^ seed, execution_seed.1),
        None => execution_seed,
    };
    [
        SIPHASH_V0 ^ word0,
        SIPHASH_V1 ^ word1,
        SIPHASH_V2 ^ word0,
        SIPHASH_V3 ^ word1,
        0,
        0,
        0,
        0,
    ]
}

/// Publish a hasher state into the caller's indirect return slot.
///
/// A Swift struct this large is returned through the buffer the caller
/// passes in `x8`; a value-type initializer writes its result there and hands
/// the same address back in `x0`.
fn return_hasher(env: &mut Environment, regs: &mut Regs, state: [u64; 8]) {
    let dst = regs.x[8];
    if dst != 0 && env.memory.is_writable(dst, HASHER_SIZE) {
        unsafe {
            crate::guest_write_u64(dst, 0);
            for (index, word) in state.iter().enumerate() {
                crate::guest_write_u64(dst + 8 + index as GuestUSize * 8, *word);
            }
        }
    } else {
        i2d64_log::log_warn!(
            "[swift] Hasher initializer called with no usable return slot ({dst:#x})"
        );
        regs.x[0] = 0;
        return;
    }
    regs.x[0] = dst;
}

/// `Hasher.init()`.
pub fn s_hasher_init(env: &mut Environment, regs: &mut Regs) {
    let seed = crate::state(env).swift.execution_seed;
    return_hasher(env, regs, hasher_state(seed, None));
}

/// `Hasher.init(_seed: Int)`.
pub fn s_hasher_init_seed(env: &mut Environment, regs: &mut Regs) {
    let seed = regs.arg_int(0);
    let execution_seed = crate::state(env).swift.execution_seed;
    return_hasher(env, regs, hasher_state(execution_seed, Some(seed)));
}

/// Register the Swift stdlib entry points this HLE implements.
pub fn register(table: &mut Vec<(&'static str, HostFn)>) {
    // `(extension in Swift): Swift.Hasher.init()`.
    table.push(("$ss6HasherVABycfc", s_hasher_init));
    table.push(("$ss6HasherVABycfC", s_hasher_init));
    // `(extension in Swift): Swift.Hasher.init(_seed: Swift.Int)`.
    table.push(("$ss6HasherV5_seedABSi_tcfC", s_hasher_init_seed));
}

#[cfg(test)]
mod tests {
    use super::*;
    use i2d64_core::memory::{guest_malloc, PROT_NONE};
    use i2d64_core::settings::Settings;

    #[test]
    fn seeded_state_mixes_only_the_first_execution_seed_word() {
        let state = hasher_state((0x1111, 0x2222), Some(0x0f0f));
        assert_eq!(state[0], SIPHASH_V0 ^ 0x1111 ^ 0x0f0f);
        assert_eq!(state[1], SIPHASH_V1 ^ 0x2222);
        assert_eq!(state[2], SIPHASH_V2 ^ 0x1111 ^ 0x0f0f);
        assert_eq!(state[3], SIPHASH_V3 ^ 0x2222);
        assert_eq!(&state[4..], &[0, 0, 0, 0]);
    }

    #[test]
    fn unseeded_state_uses_the_execution_seed_verbatim() {
        assert_eq!(
            hasher_state((7, 9), None),
            [
                SIPHASH_V0 ^ 7,
                SIPHASH_V1 ^ 9,
                SIPHASH_V2 ^ 7,
                SIPHASH_V3 ^ 9,
                0,
                0,
                0,
                0
            ]
        );
    }

    #[test]
    fn initializer_writes_a_complete_hasher_into_the_return_slot() {
        let mut env = Environment::new(Settings::default());
        env.set_hle_state(crate::State::new());
        crate::state(&mut env).swift = SwiftState::with_seed((0x51, 0x52));

        let slot = guest_malloc(HASHER_SIZE as GuestUSize).to_bits();
        let mut regs = Regs::new();
        regs.x[8] = slot;
        regs.x[0] = 0xabcd;
        s_hasher_init_seed(&mut env, &mut regs);

        assert_eq!(regs.x[0], slot, "the initializer returns its return slot");
        let expected = hasher_state((0x51, 0x52), Some(0xabcd));
        unsafe {
            assert_eq!(crate::guest_read_u64(slot), 0, "_TailBuffer starts empty");
            for (index, word) in expected.iter().enumerate() {
                assert_eq!(
                    crate::guest_read_u64(slot + 8 + index as GuestUSize * 8),
                    *word
                );
            }
        }
    }

    #[test]
    fn initializer_reports_a_missing_return_slot_instead_of_faulting() {
        let mut env = Environment::new(Settings::default());
        env.set_hle_state(crate::State::new());
        // Two pages reserved but not committed: plenty of address space, no
        // backing storage, so the return slot must be rejected.
        let base = env
            .memory
            .reserve(0x1_4000_0000, 0x2000, PROT_NONE as u64, "swift-test")
            .expect("reserve scratch region");
        let mut regs = Regs::new();
        regs.x[8] = base;
        s_hasher_init(&mut env, &mut regs);
        assert_eq!(regs.x[0], 0);
    }
}
