# Security & Risks

What Thrawl can do to your device, and what to be careful about. The short version is also in the [README](../README.md).

## Root is mandatory

Thrawl writes to `/proc/sys/vm/swappiness`, creates ZRAM devices and swap files, and runs `resetprop` / `cmd device_config`. There is no unprivileged mode. It runs as `root` for its whole lifetime and protects itself from the OOM killer (`oom_score_adj = -900`).

## Kernel clamping is honored

The daemon probes the kernel's effective swappiness maximum before writing and clamps the target. It will never write a value the kernel silently rejected (and would ignore anyway).

## The swap file is plain bytes

The swap file is pre-allocated with `fallocate` (not created sparse) and then `mkswap`d, so `swapon` accepts it on ext4/f2fs. Its contents are raw memory pages. Do not point `SWAP_PATH` at a directory that holds user data; the file is truncated on creation. Only Thrawl-owned swap/ZRAM (tracked in `data/flags/swap.d/`) is ever deactivated or removed — the daemon never touches resources it did not create.

## Logcat capture is unfiltered

The `logging.sh` helper runs `logcat -v threadtime` with no tag filter, so the captured log may contain other apps' output — including tokens, notifications, or personal URLs. Treat `/data/adb/thrawl/logs/logcat.log` as potentially sensitive: do not upload raw logs publicly. Redact them before attaching to a bug report. Logging is off by default (`LOGGING_ENABLE=0`).

## Configuration reload

A `SIGHUP` re-reads `config.conf` and rewrites `data/config.effective` before reapplying the helper scripts. The snapshot is written to a temporary file and renamed into place, but the old code path removes the target before renaming, so there is a small window where a helper script can find `config.effective` missing and skip applying its settings. This is a known limitation, not a security boundary — helpers simply log "no config.effective" and move on.

## Android 14+ is not a claimed target

Thrawl is tested on Android 8–13. Android 14+ ships MGLRU by default, manages UFFD GC natively, uses a PSI-based LMKD with cgroup v2, and usually already has OEM ZRAM active from boot. Overriding those tunings from userspace can fight the platform's own heuristics. Do not assume the settings in this module are safe or effective on Android 14/15 without device-specific verification.
