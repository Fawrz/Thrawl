# Architecture

How Thrawl works under the hood. For installing and using it, see the [README](../README.md); for every config key, see [Configuration](configuration.md).

## Boot sequence

```
Android boot
  -> Magisk loads module
    -> post-fs-data.sh : validates / creates system.prop defaults
      -> service.sh    : copies config.conf to /data/adb/thrawl/ (first boot only)
        -> exec thrawld <MODDIR>
          -> detects PSI availability, writes data/flags/psi_available
          -> writes data/flags/swappiness_backend = "psi" | "legacy"
          -> restores ownership of ZRAM/swap resources left from a previous boot
          -> applies LMKD + UFFD + logging helpers
          -> main loop: read pressure -> pick swappiness -> write to kernel
                        -> VM controller tick: activate/deactivate ZRAM & swap file
          -> polls config mtime, watches config.conf for hot-reload
```

## Daemon structure

`thrawld` is a single process with one main thread (no worker threads). The only dependency is `libc`. Helper subsystems (LMKD, UFFD, logging) run as synchronous shell subprocesses with a timeout.

| Module | Role |
|--------|------|
| `main.rs` | Entrypoint: parses `<MODDIR>`, installs signal handlers, protects itself from the OOM killer (`oom_score_adj = -900`), takes the PID lock, calls `run_daemon`. |
| `main_loop.rs` | The only orchestrator: resolves config, detects the backend, runs the read-pressure → swappiness → VM-tick loop, detects config changes. |
| `config.rs` | Typed `KEYS` table (30 keys: type, default, range), `KEY=VALUE` parser, `config.effective` writer. |
| `psi.rs` | `/proc/pressure/memory` reader and `poll()` wait. |
| `legacy.rs` | `/proc/meminfo` pressure + hysteresis state machine. |
| `swappiness.rs` | Read/write `/proc/sys/vm/swappiness`, kernel-max detection, clamping. |
| `zram.rs` | `hot_add`/`hot_remove`, `disksize`, `comp_algorithm`, auto-size. |
| `swap.rs` | Swap file creation (`fallocate`), `mkswap`/`swapon`/`swapoff`, flag tracking. |
| `vm_controller.rs` | Idle/Active/ActiveNoPressure state machine for ZRAM and the swap file. |
| `lmkd.rs` / `uffd.rs` / `logging.rs` | Thin wrappers that run `scripts/<name>.sh` with a 5 s timeout. |
| `flags.rs` | PID lock with stale-PID recovery, OOM protection. |
| `command.rs` | `run_timeout()`: spawn a subprocess, poll `try_wait` every 50 ms, kill on timeout. |

One quirk: `main_loop.rs` is not declared as a module — it is `include!`d textually from `main.rs`, so `run_daemon` shares the `RELOAD_FLAG`/`SHUTDOWN_FLAG` statics in `main.rs`.

## Pressure backends

The backend is chosen automatically at startup and re-checked every loop iteration; if PSI availability changes, the daemon switches backend and rewrites the flags.

### PSI backend (kernel 4.20+ / `CONFIG_PSI`)

Reads `some avg60=` from `/proc/pressure/memory`. Two states, no hysteresis: `avg60 >= PSI_THRESHOLD` (default 70%) → `SWAPPINESS_HIGH`, otherwise `SWAPPINESS_LOW`.

The wait between samples is a real `poll()` on the PSI file, not a sleep. That only works because a PSI trigger is registered on the fd: `open_psi()` opens `/proc/pressure/memory` with `O_RDWR | O_NONBLOCK` and writes the trigger `some 150000 1000000\n` once — wake the daemon when `some` stalls at least 150 ms inside a 1 s window. Two details matter and both are verified against the kernel:

- The trigger string **must end with a newline**; without it the kernel rejects the write with `EINVAL`.
- A trigger may only be registered **once per fd**; a second write fails with `EBUSY`, so it must never be re-written before each `poll()`.

Without a trigger, `poll(POLLPRI)` on this file returns immediately (`POLLPRI|POLLERR`, ~0 ms) and the main loop spins at 100% CPU. If trigger registration fails (for example kernel < 5.2 or PSI triggers disabled), `open_psi()` returns an error and the daemon falls back to sleeping instead of polling.

### Legacy backend (kernel 3.18–4.19, or no PSI)

Reads `MemTotal` and `MemAvailable` from `/proc/meminfo`; `used% = (total - avail) / total`. A hysteresis state machine prevents oscillation: `used% >= threshold` (default 65%) → Raise, `used% <= threshold - hysteresis` (65 − 10) → Lower, in between → Hold (keep the current value).

## Swappiness

- The target is clamped to the kernel's effective maximum, detected once at startup (`detect_max`): the daemon tries candidates `[200, 180, 150, 120, 100, 60, 10, 0]` and keeps the highest value the kernel actually accepted, then restores the original value.
- Writes are skipped when the target equals the last applied value.

## VM controller — ZRAM & swap file on demand

State machine: `Idle` → `Active` → `ActiveNoPressure` → `Idle`. This is the active core of ZRAM/swap handling, not a scaffold.

- **Activation** when `swap_used% >= VM_SWAP_USAGE_HIGH` (80) **or** memory pressure `>= 80`.
  - ZRAM: `hot_add` one device per tick (max `ZRAM_COUNT`), set `disksize` + `comp_algorithm`, then `mkswap` + `swapon` on `/dev/block/zram<N>`. On failure it rolls back (`swapoff` + `hot_remove`). Auto-size is `MemTotal/4`, clamped to 512 MB–4 GB.
  - Swap file: created at `<SWAP_PATH>/swapfile0` (default `/data/adb/thrawl/swap/swapfile0`), `mkswap` + `swapon`. Only when `SWAP_SIZE_MB > 0` — the default is `0`, so this path is off until the user enables it.
- **Deactivation** when swap usage **and** pressure are both `<= VM_SWAP_USAGE_LOW` (40): enters `ActiveNoPressure` and starts the idle timer; after `VM_IDLE_TIMEOUT_S` (300 s) without pressure it runs `swapoff`, deletes the swap file, `hot_remove`s the oldest ZRAM device, and returns to `Idle`.
- **Ownership recovery at startup** (`restore_ownership`): ZRAM/swap devices recorded in `data/flags/swap.d/` **and** still active in `/proc/swaps` are adopted, so a restarted daemon does not lose resources left by the old process. Resources with no flag are never touched — Thrawl never takes over ZRAM owned by the system/ROM.
- Every active resource is recorded in `data/flags/swap.d/*.swap` and `*.zram` as proof of ownership.

## LMKD & userfaultfd GC (via shell helpers)

The Rust daemon does not write Android properties itself — it calls scripts with a 5 s timeout:

- **LMKD** (`scripts/lmkd.sh`, reads `data/config.effective`): sets `ro.lmk.use_psi` / `ro.lmk.use_minfree_levels` (`auto` resolves to PSI if PSI is available, minfree otherwise), plus `ro.lmk.kill_heaviest_task`, `ro.lmk.thrashing_limit`, `ro.lmk.thrashing_limit_decay`; then triggers `lmkd.reinit` via `resetprop lmkd.reinit`.
- **UFFD GC** (`scripts/uffd.sh`): SDK ≥ 33 → v2 via `cmd device_config put runtime_native_boot enable_uffd_gc_2 true` and removes the v1 property; SDK 31–32 → v1 via `ro.dalvik.vm.enable_uffd_gc=true` and removes v2; other SDKs → unsupported. v1 and v2 are never active together.
- **Logging** (`scripts/logging.sh`): persistent `logcat -v threadtime` to `/data/adb/thrawl/logs/logcat.log`, rotated natively by logcat itself (`-f` file, `-r` KB, `-n` count) using the `LOG_MAX_SIZE_KB` / `LOG_RETAIN_COUNT` limits from `config.effective` (defaults 1 MB, 3 copies).

## Signal protocol

| Signal | Effect |
|--------|--------|
| `SIGHUP` | Re-read `config.conf`, write `config.effective`, re-apply LMKD/UFFD/logging, continue loop. |
| `SIGTERM` | Set shutdown flag, exit loop, remove PID file. |
| `SIGPIPE` | Ignored. |

- PID lock in `data/flags/thrawld.pid` with stale-PID recovery (checks `kill(pid, 0)`; a dead PID lets the lock be taken over).
- Hot-reload also happens automatically when `config.conf`'s mtime or size changes (checked every iteration, `CONFIG_POLL_INTERVAL_MS` = 5 s).
- `action.sh` (Magisk action button): `kill -TERM` the old daemon, `sleep 1`, then runs `service.sh` in the background.

## File layout at runtime

```
/data/adb/modules/thrawl/        # Magisk module dir
  customize.sh, service.sh, post-fs-data.sh, uninstall.sh, action.sh
  module.prop, system.prop, config.conf     # bundled config (first-boot source)
  scripts/                        # helper shell scripts
  system/bin/thrawld              # active binary (copied from aarch64/ or arm/ at install)
  data/
    config.effective              # resolved config snapshot, read by helper scripts
    flags/thrawld.pid             # daemon PID
    flags/psi_available           # "1" / "0"
    flags/swappiness_backend      # "psi" / "legacy"
    flags/vm_controller           # "idle" / "active" / "active_no_pressure"
    flags/logcat.pid
    flags/swap.d/*.swap | *.zram  # ownership proof for active resources

/data/adb/thrawl/                 # user state (survives uninstall)
  config.conf                     # first-boot copy; this is the file users edit
  logs/thrawl.log                 # daemon & script activity
  logs/logcat.log                 # persistent logcat capture
  swap/                           # swap file backing directory
```

## Diagnostics

`scripts/diagnostics.sh` writes a full dump to `/data/adb/thrawl/logs/diagnostics.txt` (PSI, meminfo, swappiness, ZRAM, swaps, LMKD/UFFD properties, flags, VM controller status):

```sh
adb shell sh /data/adb/modules/thrawl/scripts/diagnostics.sh
```
