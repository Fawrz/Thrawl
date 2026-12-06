# Development

Building Thrawl from source, running its tests, and contributing. For using it, see the [README](../README.md); for how it works, see [Architecture](architecture.md).

## Toolchain

| Tool | Version |
|------|---------|
| Rust | 1.80+ (`rust-version` in `Cargo.toml`) |
| Android NDK | r28 (`28.2.13676358` is the default in `build.sh` / `build.ps1`) |
| `cargo-ndk` | install with `cargo install cargo-ndk` |

Targets: `aarch64-linux-android` and `armv7-linux-androideabi`, platform API 30.

## Building

### Linux / macOS

```sh
./build.sh
```

### Windows

```powershell
.\build.ps1
```

Both scripts cross-compile `thrawld` for both targets with `cargo ndk`, stage scripts, props, and binaries into `build-out/`, and package everything into `build-out/thrawl-v1.1.0-{BUILD}-{SHA}-release.zip` (version from `module.prop`, `BUILD` = commit count, `SHA` = short commit hash), plus a `SHA256SUMS` file. `build.ps1` uses the .NET `ZipArchive` API to force Unix forward-slash paths — do not re-zip with `Compress-Archive`, which writes backslashes and breaks installation.

Release profile (`Cargo.toml`):

```toml
[profile.release]
lto = true
codegen-units = 1
panic = "abort"
strip = true
opt-level = "z"
```

Size-first: the release binary is under 400 KB.

## Project structure

```
thrawl/
  Cargo.toml                       # crate manifest (name = thrawld)
  build.sh / build.ps1             # build + package scripts
  customize.sh                     # Magisk installer entrypoint
  post-fs-data.sh                  # early-boot script
  service.sh                       # main boot entrypoint
  action.sh                        # Magisk action button
  uninstall.sh                     # cleanup on module remove
  module.prop                      # Magisk module metadata
  system.prop                      # default LMKD properties
  config.conf                      # user-facing configuration
  scripts/
    utils.sh                       # shared shell utilities
    install.sh                     # ABI selection + binary copy
    lmkd.sh                        # LMKD property helper
    uffd.sh                        # userfaultfd GC helper
    diagnostics.sh                 # full system dump
    logging.sh                     # persistent logcat capture
  src/
    main.rs                        # entrypoint, signal handlers, PID lock
    lib.rs                         # module declarations
    main_loop.rs                   # orchestration (include!d from main.rs)
    config.rs                      # typed KEYS table, parser, validator
    psi.rs                         # PSI backend
    legacy.rs                      # legacy (meminfo) backend with hysteresis
    swappiness.rs                  # kernel read/write + max detection
    zram.rs                        # ZRAM sysfs operations
    swap.rs                        # swap file + flag tracking
    vm_controller.rs               # idle/active state machine
    lmkd.rs / uffd.rs / logging.rs # helper-script invokers
    command.rs                     # timeout-bounded subprocess helper
    flags.rs                       # PID lock with stale recovery
  docs/                            # architecture, configuration, development, security
  target/                          # cargo output (gitignored)
  build-out/                       # packaging staging (gitignored)
```

## Testing

Run the unit test suite:

```sh
cargo test
```

Tests cover the config parser (comments, blanks, duplicates, unknown keys, type validation, integer clamping), the swappiness clamp and kernel-max detection, ZRAM auto-sizing bounds, PSI parsing, the legacy Raise/Lower/Hold state machine, the VM controller state machine, swap/ZRAM flag roundtrips, and command-runner timeouts. Two tests are gated on `/proc/pressure/memory` existing — they skip (return early) on kernels without PSI.

Before opening a pull request, also run:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

CI (`.github/workflows/build.yml`, on push/PR to `main`) runs fmt, clippy, `cargo test`, and `bash build.sh`. The release workflow (`.github/workflows/release.yml`, on tags `v*`) builds the release zip, creates the GitHub Release, and updates `update.json` on `main` for Magisk auto-update.

## Contributing

1. Fork the repository.
2. Create a topic branch: `git checkout -b fix/something`.
3. Make your change. Match the existing Rust 2021 edition style, run `cargo test`, and run `cargo clippy` as above.
4. Keep shell scripts POSIX-ish and sourceable. Use `set -e` and explicit error messages.
5. Open a pull request. Describe the problem and the fix; include a logcat excerpt if relevant.

Bug reports: use the [issue tracker](https://github.com/Fawrz/Thrawl/issues). Please include device model, Android version, kernel version, `uname -a`, and the output of the diagnostics script (`adb shell sh /data/adb/modules/thrawl/scripts/diagnostics.sh`, written to `/data/adb/thrawl/logs/diagnostics.txt`).
