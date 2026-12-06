use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use thrawld::config::{self, AutoValue, ConfigValue};
use thrawld::vm_controller::{VmController, VmState};

fn daemon_reload_flag() -> bool {
    RELOAD_FLAG.swap(false, Ordering::SeqCst)
}

fn daemon_shutdown_flag() -> bool {
    SHUTDOWN_FLAG.load(Ordering::SeqCst)
}

/// Report a failed helper instead of silently discarding it. Helper
/// failures used to be invisible (`let _ = ...`), which made
/// misconfiguration undiagnosable without a device in hand: the only
/// trace was the absence of a log line from the script itself.
fn log_helper_error(name: &str, result: std::io::Result<()>) {
    if let Err(e) = result {
        eprintln!("[thrawl] {} failed: {}", name, e);
    }
}

fn write_backend_flags(flags_dir: &Path, psi_available: bool) -> std::io::Result<()> {
    std::fs::write(
        flags_dir.join("psi_available"),
        if psi_available { "1" } else { "0" },
    )?;
    std::fs::write(
        flags_dir.join("swappiness_backend"),
        if psi_available { "psi" } else { "legacy" },
    )?;
    Ok(())
}

fn poll_interval(cfg: &HashMap<String, ConfigValue>, key: &str, default_ms: u64) -> Duration {
    Duration::from_millis(
        cfg.get(key)
            .and_then(|v| v.as_int())
            .unwrap_or(default_ms as i64) as u64,
    )
}

pub fn run_daemon(moddir: &Path, cfg_path: &Path, effective_path: &Path) -> std::io::Result<()> {
    let flags_dir = moddir.join("data/flags");
    let scripts_dir = moddir.join("scripts");

    std::fs::create_dir_all(&flags_dir)?;
    std::fs::create_dir_all(&scripts_dir)?;

    let mut current_cfg = resolve_config(cfg_path, effective_path)?;
    let mut backend_is_psi = thrawld::psi::is_available();
    let mut psi_handle = if backend_is_psi {
        thrawld::psi::open_psi().ok()
    } else {
        None
    };
    write_backend_flags(&flags_dir, backend_is_psi)?;
    std::fs::write(flags_dir.join("vm_controller"), b"idle")?;

    apply_helpers(&current_cfg, &scripts_dir);

    let swappiness_max = thrawld::swappiness::detect_max();
    let mut last_applied_swappiness = thrawld::swappiness::read_swappiness().ok();
    let mut config_poll = poll_interval(&current_cfg, "CONFIG_POLL_INTERVAL_MS", 5000);
    let mut psi_poll = poll_interval(&current_cfg, "PSI_POLL_TIMEOUT_MS", 5000);
    let mut legacy_poll = poll_interval(&current_cfg, "LEGACY_POLL_INTERVAL_MS", 5000);
    let mut vm_poll = poll_interval(&current_cfg, "VM_POLL_INTERVAL_MS", 5000);

    let mut last_cfg_mtime = get_mtime(cfg_path);
    let mut last_cfg_size: Option<u64> = std::fs::metadata(cfg_path).ok().map(|m| m.len());

    let mut vm = VmController::new();
    vm.restore_ownership(&flags_dir);

    loop {
        if daemon_shutdown_flag() {
            break;
        }

        let reload = daemon_reload_flag();
        let mtime = get_mtime(cfg_path);
        let size = std::fs::metadata(cfg_path).ok().map(|m| m.len());
        let changed = reload || match (&last_cfg_mtime, &mtime, &last_cfg_size, &size) {
            (Ok(a), Ok(b), Some(s1), Some(s2)) => a != b || s1 != s2,
            (Ok(a), Ok(b), _, _) => a != b,
            _ => false,
        };
        if changed {
            last_cfg_mtime = mtime;
            last_cfg_size = size;
            let next_cfg = resolve_config(cfg_path, effective_path)
                .unwrap_or_else(|_| current_cfg.clone());
            vm.reconcile(&current_cfg, &next_cfg, &flags_dir);
            apply_changed_subsystems(&current_cfg, &next_cfg, &scripts_dir);
            current_cfg = next_cfg;
            config_poll = poll_interval(&current_cfg, "CONFIG_POLL_INTERVAL_MS", 5000);
            psi_poll = poll_interval(&current_cfg, "PSI_POLL_TIMEOUT_MS", 5000);
            legacy_poll = poll_interval(&current_cfg, "LEGACY_POLL_INTERVAL_MS", 5000);
            vm_poll = poll_interval(&current_cfg, "VM_POLL_INTERVAL_MS", 5000);
        }

        let psi_available = thrawld::psi::is_available();
        if psi_available != backend_is_psi {
            backend_is_psi = psi_available;
            write_backend_flags(&flags_dir, backend_is_psi)?;
            if backend_is_psi {
                psi_handle = thrawld::psi::open_psi().ok();
            } else {
                psi_handle = None;
            }
        } else if backend_is_psi && psi_handle.is_none() {
            psi_handle = thrawld::psi::open_psi().ok();
        }

        let low = current_cfg
            .get("SWAPPINESS_LOW")
            .and_then(|v| v.as_int())
            .unwrap_or(40);
        let high = current_cfg
            .get("SWAPPINESS_HIGH")
            .and_then(|v| v.as_int())
            .unwrap_or(100);

        if backend_is_psi {
            let threshold = current_cfg
                .get("PSI_THRESHOLD")
                .and_then(|v| v.as_int())
                .unwrap_or(70) as f64;
            let pressure = thrawld::psi::read_avg60().unwrap_or(0.0);
            let target = if pressure >= threshold { high } else { low };
            let clamped = thrawld::swappiness::clamp_to_kernel(target, swappiness_max);
            if last_applied_swappiness != Some(clamped) {
                let _ = thrawld::swappiness::write_swappiness(clamped);
                last_applied_swappiness = Some(clamped);
            }

            // VM controller tick
            let vm_high = current_cfg.get("VM_SWAP_USAGE_HIGH").and_then(|v| v.as_int()).unwrap_or(80) as f64;
            let vm_low = current_cfg.get("VM_SWAP_USAGE_LOW").and_then(|v| v.as_int()).unwrap_or(40) as f64;
            let vm_idle_timeout = current_cfg.get("VM_IDLE_TIMEOUT_S").and_then(|v| v.as_int()).unwrap_or(300);
            let swap_used = thrawld::swap::read_swap_usage_pct().unwrap_or(0.0);
            let vm_state = vm.tick(pressure, swap_used, vm_high, vm_low, vm_idle_timeout, &current_cfg, &flags_dir);
            let _ = std::fs::write(flags_dir.join("vm_controller"), match vm_state {
                VmState::Idle => "idle",
                VmState::Active => "active",
                VmState::ActiveNoPressure => "active_no_pressure",
            });

            let wait = std::cmp::min(std::cmp::min(config_poll, psi_poll), vm_poll);
            if let Some(ref _handle) = psi_handle {
                #[cfg(unix)]
                {
                    use std::os::unix::io::AsRawFd;
                    let _ = thrawld::psi::wait_event(_handle.as_raw_fd(), wait);
                }
                #[cfg(not(unix))]
                {
                    std::thread::sleep(wait);
                }
            } else {
                std::thread::sleep(wait);
            }
        } else {
            let threshold = current_cfg
                .get("LEGACY_PRESSURE_THRESHOLD")
                .and_then(|v| v.as_int())
                .unwrap_or(65) as f64;
            let hysteresis = current_cfg
                .get("LEGACY_HYSTERESIS")
                .and_then(|v| v.as_int())
                .unwrap_or(10) as f64;
            use thrawld::legacy::{decide, read_meminfo, used_percent, HysteresisOp};
            let mut pressure_for_vm = 0.0;
            if let Ok(mem) = read_meminfo() {
                let used = used_percent(&mem);
                pressure_for_vm = used;
                let current_val = thrawld::swappiness::read_swappiness().unwrap_or(low);
                let op = decide(current_val, used, threshold, hysteresis, low, high);
                let target = match op {
                    HysteresisOp::Raise => high,
                    HysteresisOp::Lower => low,
                    HysteresisOp::Hold => current_val,
                };
                let clamped = thrawld::swappiness::clamp_to_kernel(target, swappiness_max);
                if last_applied_swappiness != Some(clamped) {
                    let _ = thrawld::swappiness::write_swappiness(clamped);
                    last_applied_swappiness = Some(clamped);
                }
            }

            // VM controller tick
            let vm_high = current_cfg.get("VM_SWAP_USAGE_HIGH").and_then(|v| v.as_int()).unwrap_or(80) as f64;
            let vm_low = current_cfg.get("VM_SWAP_USAGE_LOW").and_then(|v| v.as_int()).unwrap_or(40) as f64;
            let vm_idle_timeout = current_cfg.get("VM_IDLE_TIMEOUT_S").and_then(|v| v.as_int()).unwrap_or(300);
            let swap_used = thrawld::swap::read_swap_usage_pct().unwrap_or(0.0);
            let vm_state = vm.tick(pressure_for_vm, swap_used, vm_high, vm_low, vm_idle_timeout, &current_cfg, &flags_dir);
            let _ = std::fs::write(flags_dir.join("vm_controller"), match vm_state {
                VmState::Idle => "idle",
                VmState::Active => "active",
                VmState::ActiveNoPressure => "active_no_pressure",
            });

            std::thread::sleep(std::cmp::min(std::cmp::min(config_poll, legacy_poll), vm_poll));
        }
    }

    Ok(())
}

fn resolve_config(
    cfg_path: &Path,
    effective_path: &Path,
) -> std::io::Result<HashMap<String, ConfigValue>> {
    let mut current = config::defaults();
    if cfg_path.exists() {
        let body = std::fs::read_to_string(cfg_path).unwrap_or_default();
        let parsed = config::parse(&body);
        for (k, v) in parsed {
            current.insert(k, v);
        }
    }

    let psi_avail = thrawld::psi::is_available();

    if let Some(ConfigValue::Auto(ref mut av)) = current.get_mut("PSI_AVAILABLE") {
        match av {
            AutoValue::Auto => *av = AutoValue::Resolved(psi_avail),
            AutoValue::Forced(_) => {}
            AutoValue::Resolved(_) => {}
        }
    }

    if let Some(ConfigValue::Auto(ref mut av)) = current.get_mut("LMKD_USE_PSI") {
        match av {
            AutoValue::Auto => *av = AutoValue::Resolved(psi_avail),
            AutoValue::Forced(_) => {}
            AutoValue::Resolved(_) => {}
        }
    }

    let lmkd_psi = current.get("LMKD_USE_PSI")
        .and_then(|v| v.as_resolved())
        .unwrap_or(psi_avail);
    if let Some(ConfigValue::Auto(ref mut av)) = current.get_mut("LMKD_USE_MINFREE") {
        match av {
            AutoValue::Auto => *av = AutoValue::Resolved(!lmkd_psi),
            AutoValue::Forced(_) => {}
            AutoValue::Resolved(_) => {}
        }
    }

    log_helper_error(
        "write_effective",
        config::write_effective(effective_path, &current),
    );
    Ok(current)
}

fn get_mtime(path: &Path) -> std::io::Result<std::time::SystemTime> {
    std::fs::metadata(path)?.modified()
}

fn apply_helpers(cfg: &HashMap<String, ConfigValue>, scripts_dir: &Path) {
    log_helper_error("lmkd apply", thrawld::lmkd::apply(scripts_dir));

    let uffd_on = cfg
        .get("UFFD_GC_ENABLE")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if uffd_on {
        log_helper_error("uffd apply", thrawld::uffd::apply(scripts_dir));
    } else {
        log_helper_error("uffd clear", thrawld::uffd::clear(scripts_dir));
    }

    let log_on = cfg
        .get("LOGGING_ENABLE")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if log_on {
        log_helper_error("logging start", thrawld::logging::start(scripts_dir));
    } else {
        log_helper_error("logging stop", thrawld::logging::stop(scripts_dir));
    }
}

fn apply_changed_subsystems(
    old_cfg: &HashMap<String, ConfigValue>,
    new_cfg: &HashMap<String, ConfigValue>,
    scripts_dir: &Path,
) {
    log_helper_error("lmkd apply", thrawld::lmkd::apply(scripts_dir));

    let uffd_on = new_cfg
        .get("UFFD_GC_ENABLE")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if uffd_on {
        log_helper_error("uffd apply", thrawld::uffd::apply(scripts_dir));
    } else {
        log_helper_error("uffd clear", thrawld::uffd::clear(scripts_dir));
    }

    let log_old = old_cfg.get("LOGGING_ENABLE").and_then(|v| v.as_bool()).unwrap_or(false);
    let log_new = new_cfg.get("LOGGING_ENABLE").and_then(|v| v.as_bool()).unwrap_or(false);
    if log_new && !log_old {
        log_helper_error("logging start", thrawld::logging::start(scripts_dir));
    } else if !log_new && log_old {
        log_helper_error("logging stop", thrawld::logging::stop(scripts_dir));
    } else if log_new {
        log_helper_error("logging restart", thrawld::logging::restart(scripts_dir));
    }
}
