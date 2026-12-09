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
/// A `Hasher` the guest handed us must be a writable 72-byte block; the
/// per-thread allocator's blocks are not in the tracked region list, so this
/// goes through `is_writable`, which accepts any valid guest pointer.
fn hasher_writable(env: &Environment, hasher: GuestUSize) -> bool {
    hasher != 0 && env.memory.is_writable(hasher, HASHER_SIZE)
}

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

/// Why `combine` lives here even though it is `@inlinable`.
///
/// Apps compiled against a newer stdlib still call the out-of-line copy when
/// they were built with `-enable-library-evolution` or when the optimizer
/// declined to inline it; both Firebase and Unity ship callers that reach
/// `libswiftCore.dylib` for it. The inlined and out-of-line forms share one
/// byte layout, so the same 72-byte block is updated either way — which also
/// means this code has to follow `SipHash.swift` exactly, because the guest
/// mixes inlined and HLE `combine` calls on the same hasher.
///
/// One SipHash-1-3 compression round (`_State._round()`).
#[inline]
fn sip_round(state: &mut [u64; 8]) {
    state[0] = state[0].wrapping_add(state[1]);
    state[1] = state[1].rotate_left(13);
    state[1] ^= state[0];
    state[0] = state[0].rotate_left(32);
    state[2] = state[2].wrapping_add(state[3]);
    state[3] = state[3].rotate_left(16);
    state[3] ^= state[2];
    state[0] = state[0].wrapping_add(state[3]);
    state[3] = state[3].rotate_left(21);
    state[3] ^= state[0];
    state[2] = state[2].wrapping_add(state[1]);
    state[1] = state[1].rotate_left(17);
    state[1] ^= state[2];
    state[2] = state[2].rotate_left(32);
}

/// `_State.compress(_:)`: XOR the message word into the state, run one round,
/// then fold it into `v0`.
#[inline]
fn compress(state: &mut [u64; 8], word: u64) {
    state[3] ^= word;
    sip_round(state);
    state[0] ^= word;
}

/// `_TailBuffer.append(_ bytes:)` for a whole word.
///
/// The buffer word keeps the running byte count in its top byte and up to
/// seven un-compressed tail bytes below it. Swift's 64-bit `append` always
/// returns a chunk to compress: for an empty tail that is the incoming word,
/// and for a partial tail it is the tail joined with the head of the new
/// word, with the spill-over bytes becoming the new tail.
#[inline]
fn tail_buffer_append(buffer: u64, bytes: u64) -> (u64, u64) {
    let buffered = (buffer >> 56) & 7;
    if buffered == 0 {
        return (buffer.wrapping_add(8u64 << 56), bytes);
    }
    let shift = buffered * 8;
    let tail = buffer & 0x00ff_ffff_ffff_ffff;
    let chunk = tail | (bytes << shift);
    let high = (((buffer >> 56).wrapping_add(8)) & 0xFF) << 56;
    let low = bytes >> (64 - shift);
    (high | low, chunk)
}

/// `Hasher.combine(_ value: UInt)` (mutating, so `self` arrives as a pointer).
pub fn s_hasher_combine(env: &mut Environment, regs: &mut Regs) {
    let hasher = regs.x[0];
    let value = regs.arg_int(1);
    if !hasher_writable(env, hasher) {
        i2d64_log::log_warn!(
            "[swift] Hasher.combine called without a writable hasher ({hasher:#x})"
        );
        return;
    }
    let mut state = [0u64; 8];
    for (index, word) in state.iter_mut().enumerate() {
        *word = unsafe { crate::guest_read_u64(hasher + 8 + index as GuestUSize * 8) };
    }
    let buffer = unsafe { crate::guest_read_u64(hasher) };
    let (buffer, chunk) = tail_buffer_append(buffer, value);
    compress(&mut state, chunk);
    unsafe {
        crate::guest_write_u64(hasher, buffer);
        for (index, word) in state.iter().enumerate() {
            crate::guest_write_u64(hasher + 8 + index as GuestUSize * 8, *word);
        }
    }
}

/// `Swift.Hasher.finalize() -> Int`.
///
/// finalize is just as frozen as `combine`: the buffered tail and the total
/// byte count are compressed one last time, the domain-separation byte is
/// folded in, three more rounds run, and the four state words are xored.
pub fn s_hasher_finalize(env: &mut Environment, regs: &mut Regs) {
    let hasher = regs.x[0];
    if !hasher_writable(env, hasher) {
        i2d64_log::log_warn!(
            "[swift] Hasher.finalize called without a readable hasher ({hasher:#x})"
        );
        regs.set_ret_int(0);
        return;
    }
    let mut state = [0u64; 8];
    for (index, word) in state.iter_mut().enumerate() {
        *word = unsafe { crate::guest_read_u64(hasher + 8 + index as GuestUSize * 8) };
    }
    let buffer = unsafe { crate::guest_read_u64(hasher) };
    compress(&mut state, buffer);
    state[2] ^= 0xff;
    for _ in 0..3 {
        sip_round(&mut state);
    }
    let hash = state[0] ^ state[1] ^ state[2] ^ state[3];
    regs.set_ret_int(hash);
}

/// Register the Swift stdlib entry points this HLE implements.
pub fn register(table: &mut Vec<(&'static str, HostFn)>) {
    // `(extension in Swift): Swift.Hasher.init()`.
    table.push(("$ss6HasherVABycfc", s_hasher_init));
    table.push(("$ss6HasherVABycfC", s_hasher_init));
    // `(extension in Swift): Swift.Hasher.init(_seed: Swift.Int)`.
    table.push(("$ss6HasherV5_seedABSi_tcfC", s_hasher_init_seed));
    // `(extension in Swift): Swift.Hasher.combine(Swift.UInt) -> ()`.
    table.push(("$ss6HasherV8_combineyySuF", s_hasher_combine));
    table.push(("$ss6HasherV9_finalizeSiyF", s_hasher_finalize));
}

#[cfg(test)]
mod tests {
    use super::*;
    use i2d64_core::memory::{guest_malloc, PROT_NONE};
    use i2d64_core::settings::Settings;

    /// Reference values from an independent SipHash-1-3 implementation
    /// (`compress` the tail-and-count word, `v2 ^= 0xff`, three final rounds).
    #[test]
    fn finalize_of_a_fresh_hasher_matches_siphash_1_3() {
        let mut env = Environment::new(Settings::default());
        env.set_hle_state(crate::State::new());
        crate::state(&mut env).swift.execution_seed = (3, 4);
        let hasher = guest_malloc(HASHER_SIZE).to_bits();
        for (index, word) in hasher_state((3, 4), None).iter().enumerate() {
            unsafe { crate::guest_write_u64(hasher + 8 + index as GuestUSize * 8, *word) };
        }
        let mut regs = Regs::new();
        regs.x[0] = hasher;
        s_hasher_finalize(&mut env, &mut regs);
        assert_eq!(regs.x[0], 0xe26d_4708_ece5_8da5);
    }

    #[test]
    fn finalize_after_one_combined_word_matches_siphash_1_3() {
        let mut env = Environment::new(Settings::default());
        env.set_hle_state(crate::State::new());
        crate::state(&mut env).swift.execution_seed = (3, 4);
        let hasher = guest_malloc(HASHER_SIZE).to_bits();
        for (index, word) in hasher_state((3, 4), None).iter().enumerate() {
            unsafe { crate::guest_write_u64(hasher + 8 + index as GuestUSize * 8, *word) };
        }
        let mut regs = Regs::new();
        regs.x[0] = hasher;
        regs.x[1] = 1;
        s_hasher_combine(&mut env, &mut regs);
        regs.x[0] = hasher;
        s_hasher_finalize(&mut env, &mut regs);
        assert_eq!(regs.x[0], 0xd0b1_0525_aa5e_7773);
    }

    #[test]
    fn finalize_of_a_null_hasher_returns_zero() {
        let mut env = Environment::new(Settings::default());
        env.set_hle_state(crate::State::new());
        let mut regs = Regs::new();
        regs.x[0] = 0;
        s_hasher_finalize(&mut env, &mut regs);
        assert_eq!(regs.x[0], 0);
    }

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

    fn combine_into(state: &mut [u64; 8], buffer: &mut u64, value: u64) {
        let (next, chunk) = tail_buffer_append(*buffer, value);
        compress(state, chunk);
        *buffer = next;
    }

    #[test]
    fn a_whole_word_is_compressed_and_counted() {
        let mut state = hasher_state((3, 4), None);
        let mut buffer = 0u64;
        combine_into(&mut state, &mut buffer, 0x1122_3344_5566_7788);
        assert_eq!(buffer, 8u64 << 56, "one word buffered");
    }

    #[test]
    fn a_partial_tail_is_joined_and_compressed() {
        let (buffer, chunk) = tail_buffer_append(0, 0xAB);
        assert_eq!(buffer, 8u64 << 56);
        assert_eq!(chunk, 0xAB);

        // A byte-level combine leaves one tail byte behind (`count & 7 == 1`):
        let partial = (1u64 << 56) | 0xAB;
        let (buffer, chunk) = tail_buffer_append(partial, 0xCD);
        assert_eq!(chunk, 0xCDAB, "tail is joined below the new word");
        assert_eq!(buffer >> 56, 9, "eight more bytes accounted for");
        assert_eq!(buffer & 0xFF, 0, "no spill-over from a one-byte shift");
    }

    #[test]
    fn combine_follows_the_swift_tail_buffer_schedule() {
        let mut env = Environment::new(Settings::default());
        env.set_hle_state(crate::State::new());
        crate::state(&mut env).swift = SwiftState::with_seed((0x10, 0x20));

        let hasher = guest_malloc(HASHER_SIZE as GuestUSize).to_bits();
        let mut regs = Regs::new();
        regs.x[8] = hasher;
        s_hasher_init(&mut env, &mut regs);

        let mut expected_state = hasher_state((0x10, 0x20), None);
        let mut expected_buffer = 0u64;
        for value in [1u64, 2, 3, 4, 5, 6, 7, 8, 9] {
            regs.x[0] = hasher;
            regs.x[1] = value;
            s_hasher_combine(&mut env, &mut regs);
            combine_into(&mut expected_state, &mut expected_buffer, value);
        }

        unsafe {
            assert_eq!(crate::guest_read_u64(hasher), expected_buffer);
            assert_eq!(expected_buffer >> 56, 72, "nine words, one spilled byte");
            for (index, word) in expected_state.iter().enumerate() {
                assert_eq!(
                    crate::guest_read_u64(hasher + 8 + index as GuestUSize * 8),
                    *word
                );
            }
        }
    }

    #[test]
    fn combine_ignores_a_null_hasher() {
        let mut env = Environment::new(Settings::default());
        env.set_hle_state(crate::State::new());
        let mut regs = Regs::new();
        regs.x[0] = 0;
        regs.x[1] = 1;
        s_hasher_combine(&mut env, &mut regs);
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
