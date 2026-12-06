# Configuration

The user-facing config lives at `/data/adb/thrawl/config.conf` — a copy of the bundled `config.conf`, created on first boot. Later boots read the user copy, not the bundled one, so module updates never overwrite your settings (but new keys from an update do not appear in your file automatically — add them by hand if you need them).

Lines starting with `#` and blank lines are ignored; `#` comments after a value are also supported. Every key has a fixed type, a default, and (for integers) a range. Unknown keys are ignored, invalid values fall back to the default with a warning on the daemon's stderr, and out-of-range integers are clamped. A duplicate key wins with its last value.

## Editing and reloading

Edit the file on-device with any root editor, then either wait — the daemon checks the file's mtime/size every `CONFIG_POLL_INTERVAL_MS` — or reload immediately:

```sh
kill -HUP $(cat /data/adb/modules/thrawl/data/flags/thrawld.pid)
```

On reload the daemon writes a fresh `data/config.effective` snapshot (all 30 keys, resolved) that the helper scripts (`lmkd.sh`, `uffd.sh`) consume.

## Full key reference

Defaults below are verified against `src/config.rs` (`KEYS`) and `config.conf`.

### PSI backend (used when `/proc/pressure/memory` exists)

| Key | Type | Default | Range | Description |
|-----|------|---------|-------|-------------|
| `PSI_AVAILABLE` | auto | `auto` | `auto` \| `0` \| `1` | `auto` resolves to `1` on PSI-capable kernels, `0` otherwise. |
| `PSI_THRESHOLD` | int | `70` | 0–100 | PSI `some avg60` percentage at which swappiness rises to `SWAPPINESS_HIGH`. |
| `PSI_POLL_TIMEOUT_MS` | int | `5000` | 100–60000 | Maximum time the daemon waits between PSI samples. |

### Legacy backend (used when PSI is unavailable)

| Key | Type | Default | Range | Description |
|-----|------|---------|-------|-------------|
| `LEGACY_PRESSURE_THRESHOLD` | int | `65` | 0–100 | `MemUsed / MemTotal` percentage that triggers `Raise`. |
| `LEGACY_HYSTERESIS` | int | `10` | 0–100 | Deadband below the threshold. Within the band, swappiness is held to prevent oscillation. |
| `LEGACY_POLL_INTERVAL_MS` | int | `5000` | 100–60000 | Wait between `/proc/meminfo` reads. |

### Swappiness

| Key | Type | Default | Range | Description |
|-----|------|---------|-------|-------------|
| `SWAPPINESS_LOW` | int | `40` | 0–200 | Swappiness target when memory pressure is low. |
| `SWAPPINESS_HIGH` | int | `100` | 0–200 | Swappiness target when memory pressure is high. Clamped to the kernel's effective maximum. |

### ZRAM

| Key | Type | Default | Range | Description |
|-----|------|---------|-------|-------------|
| `ZRAM_ENABLE` | bool | `1` | `0` / `1` | Enable ZRAM scaling. |
| `ZRAM_COUNT` | int | `1` | 0–32 | Number of ZRAM devices to maintain. |
| `ZRAM_SIZE_MB` | int | `0` | 0–65536 | Per-device size in MB. `0` = auto (`MemTotal / 4`, clamped 512 MB–4 GB). |
| `ZRAM_COMP_ALGO` | string | `zstd` | kernel-supported | Compression algorithm (`zstd`, `lz4`, `lz4hc`, `deflate`, …). |

### Swap

| Key | Type | Default | Range | Description |
|-----|------|---------|-------|-------------|
| `SWAP_ENABLE` | bool | `0` | `0` / `1` | Enable the swap file. Off by default. |
| `SWAP_SIZE_MB` | int | `0` | 0–65536 | Swap file size in MB. `0` = off, not "auto". Both `SWAP_ENABLE=1` and a non-zero size are required. |
| `SWAP_PATH` | string | `/data/adb/thrawl/swap` | valid path | Directory in which the swap file lives. |

### VM controller

| Key | Type | Default | Range | Description |
|-----|------|---------|-------|-------------|
| `VM_POLL_INTERVAL_MS` | int | `5000` | 100–60000 | VM controller poll interval. |
| `VM_SWAP_USAGE_LOW` | int | `40` | 0–100 | Below this swap usage percent, deactivate. |
| `VM_SWAP_USAGE_HIGH` | int | `80` | 0–100 | Above this swap usage percent (or pressure ≥ 80), activate. |
| `VM_IDLE_TIMEOUT_S` | int | `300` | 0–86400 | Idle time before deactivation. |

### LMKD

| Key | Type | Default | Range | Description |
|-----|------|---------|-------|-------------|
| `LMKD_USE_PSI` | auto | `auto` | `auto` / `0` / `1` | `auto` follows PSI availability. |
| `LMKD_USE_MINFREE` | auto | `auto` | `auto` / `0` / `1` | `auto` is the inverse of `LMKD_USE_PSI`. |
| `LMKD_KILL_HEAVIEST_TASK` | bool | `0` | `0` / `1` | Whether LMKD kills the heaviest task. |
| `LMKD_THRASHING_LIMIT` | int | `30` | 0–100 | LMKD thrashing limit. |
| `LMKD_THRASHING_LIMIT_DECAY` | int | `80` | 0–100 | LMKD thrashing limit decay. |

### Userfaultfd GC

| Key | Type | Default | Range | Description |
|-----|------|---------|-------|-------------|
| `UFFD_GC_ENABLE` | bool | `0` | `0` / `1` | Enable UFFD GC. `0` clears any existing state. |

### Logging

| Key | Type | Default | Range | Description |
|-----|------|---------|-------|-------------|
| `LOGGING_ENABLE` | bool | `0` | `0` / `1` | Start the persistent `logcat` capture. Off by default — set to `1` if you need logs for a bug report. |
| `LOG_LEVEL` | string | `info` | any | Log level string. |
| `LOG_MAX_SIZE_KB` | int | `1024` | 64–1048576 | Rotate the logcat file when it exceeds this size. |
| `LOG_RETAIN_COUNT` | int | `3` | 0–100 | Number of rotated copies to keep. |

### Internal

| Key | Type | Default | Range | Description |
|-----|------|---------|-------|-------------|
| `CONFIG_POLL_INTERVAL_MS` | int | `5000` | 100–60000 | Main loop sleep. Also the config-file mtime check cadence. |
