# Thrawl

> Adaptive LMKD / swappiness / ZRAM / swap optimizer for rooted Android (Magisk module).

[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
[![Version](https://img.shields.io/badge/version-v1.1.0-blue.svg)](https://github.com/Fawrz/Thrawl/releases)
[![Magisk](https://img.shields.io/badge/Magisk-20.4%2B-green.svg)](https://github.com/topjohnwu/Magisk)
[![Android](https://img.shields.io/badge/Android-8%E2%80%9313-brightgreen.svg)](#requirements)
[![Arch](https://img.shields.io/badge/arch-arm64%20%7C%20armv7-orange.svg)](#requirements)
[![Rust](https://img.shields.io/badge/rust-1.80%2B-orange.svg)](https://www.rust-lang.org)

Thrawl is a Magisk module that tunes the Android memory subsystem in real time using a single, statically-linked native daemon written in Rust. It monitors memory pressure, scales swap and ZRAM on demand, and reconfigures LMKD and userfaultfd garbage collection without requiring shell glue to keep running.

**Thrawl** runs one small daemon, `thrawld`, that watches kernel memory pressure via PSI (or `/proc/meminfo` on older kernels), moves `vm.swappiness` between 40 and 100, activates ZRAM and an optional swap file only when pressure is high, and applies LMKD and UFFD GC settings at boot.

## Requirements

- Rooted Android device running **Magisk 20.4+**
- **Android 8–13** (API 26–33). Tested on Android 10 (Realme 5i).
- **Linux kernel 3.18+**, `arm64-v8a` or `armeabi-v7a`
- 256 MB+ free space for the swap file backing store

> Thrawl runs as `root` and modifies kernel VM parameters, swap devices, and LMKD properties. Back up important data before flashing. See [Security & Risks](docs/security.md).

## Installation

1. Download the latest `thrawl-v1.1.0-{BUILD}-{SHA}-release.zip` from the [Releases](https://github.com/Fawrz/Thrawl/releases) page.
2. Open **Magisk Manager → Modules → Install from storage** and pick the zip.
3. Reboot.

`customize.sh` picks the right binary (`arm64` or `arm`) automatically, and `service.sh` starts `thrawld` on boot.

## Verifying It Works

Run these as root (`adb shell su -c '...'` or in Termux):

```sh
# Daemon running?
pgrep -af thrawld

# Current swappiness (40 when idle, up to 100 under pressure)
cat /proc/sys/vm/swappiness

# Active swap / ZRAM (appears only once pressure triggers the VM controller)
cat /proc/swaps
```

A healthy install shows one `thrawld` process, a `psi` or `legacy` backend in `data/flags/swappiness_backend`, and a `zram0` or swap-file entry in `/proc/swaps` under load. A full diagnostics dump is available via `scripts/diagnostics.sh` (see [Architecture](docs/architecture.md)).

## Configuration

Edit `/data/adb/thrawl/config.conf` — a plain `KEY=VALUE` file, created on first boot from the bundled `config.conf`. Changes reload automatically (the daemon watches the file) or immediately on `SIGHUP`:

```sh
kill -HUP $(cat /data/adb/modules/thrawl/data/flags/thrawld.pid)
```

| Key | Default | Description |
|-----|---------|-------------|
| `SWAPPINESS_LOW` | `40` | Swappiness when memory pressure is normal. |
| `SWAPPINESS_HIGH` | `100` | Swappiness under high memory pressure (clamped to the kernel maximum). |
| `ZRAM_COUNT` | `1` | On-demand ZRAM devices managed by the VM controller (`MemTotal/4`, `zstd`). |
| `SWAP_ENABLE` | `0` | Enable (`1`) or disable (`0`) the on-demand swap file. Off by default. |
| `SWAP_SIZE_MB` | `0` | Swap file size in MB when `SWAP_ENABLE=1`. `0` = off, not "auto". |
| `LOGGING_ENABLE` | `0` | Enable (`1`) or disable (`0`) daemon logging. Off by default. |

All 30 keys, with ranges and the full reference, are in [Configuration](docs/configuration.md). Invalid values fall back to the default (with a warning in the daemon log); out-of-range integers are clamped.

## Troubleshooting

- **Swap file never activates:** it is off by default. Set both `SWAP_ENABLE=1` and a non-zero `SWAP_SIZE_MB` (for example `512`), then reload. Swap files are pre-allocated with `fallocate`, so `swapon` accepts them on ext4/f2fs.
- **Daemon is not running after reboot:** check `pgrep -af thrawld`, then set `LOGGING_ENABLE=1`, restart the daemon, and read `/data/adb/thrawl/logs/thrawl.log` (or `logcat -d | grep -i thrawl`).
- **No ZRAM in `/proc/swaps` right after boot:** expected. The VM controller only activates ZRAM/swap when swap usage or memory pressure reaches 80%, and tears it down after 300 s idle.
- **High CPU usage:** make sure you are running a build from `main` newer than v1.1.0 — the PSI trigger fix (which stops `poll()` busy-looping) landed after v1.1.0.

## Uninstall

Open **Magisk Manager → Modules → Thrawl → Uninstall**, then reboot. `uninstall.sh` deactivates Thrawl-owned swap/ZRAM, stops the logcat helper, removes the LMKD/UFFD properties it set, and deletes the PID files. Your config and logs under `/data/adb/thrawl/` are kept, so reinstalling preserves your settings.

## Documentation & Development

- [Architecture](docs/architecture.md) — how it works: PSI trigger, legacy fallback, VM controller, LMKD/UFFD, file layout.
- [Configuration](docs/configuration.md) — the full key reference.
- [Development](docs/development.md) — building from source, testing, contributing.
- [Security & Risks](docs/security.md) — root surface, swap files, log privacy.

## License

MIT. See [LICENSE](LICENSE).
