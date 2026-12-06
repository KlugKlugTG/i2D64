# Known limitations

This file is referenced by the structured logs (e.g. the auto-stub
report) so humans and AI agents can tell an honest "not yet" apart
from a bug. Everything listed here returns a real error or logs
clearly — nothing silently fakes success (unless the opt-in
`auto_stub` setting is enabled, in which case every fake is logged).

## HLE coverage

- Only `libSystem`'s libc surface is implemented so far
  (`crates/i2d64-hle/src/libc.rs`). Frameworks (Foundation, UIKit,
  CoreGraphics, ...) land per-milestone; until then their symbols
  route to the unimplemented/auto-stub path.
- `pthread` functions are not yet registered (the pthread module
  lands with threading support). Guest code calling them hits the
  unimplemented path.

## Processes & signals

- Single-process model: `fork` returns ENOSYS, `execve` returns
  ENOEXEC, `wait4` returns ECHILD, `popen` is unimplemented.
- Signals are not delivered asynchronously. `kill`/`raise` to self
  with a guest handler installed log a warning and drop the signal;
  default-action fatal signals terminate the guest with
  `128 + signo` (SIGABRT writes a crash report instead).
- Byte-range record locking (`F_GETLK`/`F_SETLK`) returns ENOSYS.
- `sigsuspend` returns EINTR immediately (no signal can wake it).

## C++ runtime

- `__cxa_atexit` is not yet hooked up; static destructors do not
  run at exit. Plain C `atexit` works.

## Environment

- The guest `environ` is seeded from the host process environment
  at startup. The Android shell should narrow this down before
  guest code runs.

## aarch64 test-mode unwind

- In test/desktop mode (`panic_on_stop`), a guest `exit()` or
  unimplemented-symbol stop unwinds through the host-side dispatch
  path. Unwinding through the hand-written assembly trampolines is
  not possible (no CFI), so real guest runs terminate the guest
  process instead (correct on Android, where the guest has its own
  process). Tests that call dispatch host-side are unaffected.
