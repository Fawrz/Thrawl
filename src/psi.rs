use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::Duration;

pub const PSI_MEMORY: &str = "/proc/pressure/memory";

/// PSI trigger registered on the poll fd: wake when `some` stalls at least
/// 150 ms inside a 1 s window. This is an early-wake threshold, deliberately
/// lower than `PSI_THRESHOLD` (avg60, default 70%): the loop re-reads avg60
/// after every wake and only raises swappiness when avg60 itself is high,
/// so an early wake costs one cheap re-read instead of a late reaction.
pub const PSI_TRIGGER_STALL_US: u64 = 150_000;
pub const PSI_TRIGGER_WINDOW_US: u64 = 1_000_000;
pub const PSI_TRIGGER: &str = "some 150000 1000000\n";

pub fn is_available() -> bool {
    Path::new(PSI_MEMORY).exists()
}

pub fn read_avg60() -> std::io::Result<f64> {
    let mut s = String::new();
    File::open(PSI_MEMORY)?.read_to_string(&mut s)?;
    for line in s.lines() {
        if let Some(rest) = line.strip_prefix("some ") {
            for part in rest.split_whitespace() {
                if let Some(v) = part.strip_prefix("avg60=") {
                    return v
                        .parse::<f64>()
                        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e));
                }
            }
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "no avg60 found in PSI output",
    ))
}

/// Register the PSI trigger on an already-opened PSI fd.
///
/// The trigger string MUST end with a newline: without it the kernel
/// rejects the write with EINVAL. A trigger may only be registered once
/// per fd; a second write fails with EBUSY, so callers must write it once
/// (see `open_psi`) and never re-write it before each `poll()`.
pub fn write_trigger(file: &mut File) -> std::io::Result<()> {
    file.write_all(PSI_TRIGGER.as_bytes())?;
    file.flush()
}

#[cfg(unix)]
pub fn wait_event(fd: i32, timeout: Duration) -> std::io::Result<bool> {
    // NOTE: this only sleeps if a PSI trigger was registered on `fd`
    // (via `open_psi`). Without a trigger, poll() on
    // /proc/pressure/memory returns immediately with POLLPRI|POLLERR
    // and the daemon's main loop spins at 100% CPU. Do not "fix" a
    // busy loop here by re-writing the trigger before each poll: the
    // kernel rejects a second trigger write with EBUSY.
    let mut pfd = libc::pollfd {
        fd,
        events: libc::POLLPRI,
        revents: 0,
    };
    let ms = timeout.as_millis().min(i32::MAX as u128) as i32;
    let n = unsafe { libc::poll(&mut pfd, 1, ms) };
    if n < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(n > 0 && (pfd.revents & libc::POLLPRI) != 0)
}

#[cfg(not(unix))]
pub fn wait_event(_fd: i32, _timeout: Duration) -> std::io::Result<bool> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "PSI wait_event is not supported on this platform",
    ))
}

/// Open /proc/pressure/memory for polling, registering the PSI trigger.
///
/// The fd is opened O_RDWR (writing the trigger requires write access;
/// O_RDONLY can never register one) and O_NONBLOCK. If registering the
/// trigger fails (e.g. kernel < 5.2 or PSI triggers disabled), this
/// returns Err and the caller must fall back to sleeping instead of
/// polling — polling an untriggered fd would busy-loop.
pub fn open_psi() -> std::io::Result<File> {
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(PSI_MEMORY)?;
    write_trigger(&mut file)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::io::AsRawFd;

    #[test]
    fn available_check_does_not_panic() {
        let _ = is_available();
    }

    #[test]
    fn read_avg60_when_present() {
        if !Path::new(PSI_MEMORY).exists() {
            return;
        }
        let v = read_avg60();
        assert!(v.is_ok());
    }

    #[test]
    fn path_constant() {
        assert_eq!(PSI_MEMORY, "/proc/pressure/memory");
    }

    #[test]
    fn trigger_without_newline_is_rejected() {
        if !Path::new(PSI_MEMORY).exists() {
            return;
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(PSI_MEMORY)
            .unwrap();
        // No trailing newline: the kernel must reject this with EINVAL.
        assert!(file.write_all(b"some 150000 1000000").is_err());
    }

    #[test]
    fn open_psi_poll_blocks_without_pressure() {
        if !Path::new(PSI_MEMORY).exists() {
            return;
        }
        let file = match open_psi() {
            Ok(f) => f,
            Err(_) => return, // PSI triggers unsupported on this kernel: skip.
        };
        // Regression test for the busy-loop: without a registered
        // trigger, poll() returned in ~0 ms. With one, it must sleep
        // for (almost) the full timeout while the system is idle. If a
        // genuine pressure event fires mid-test, wait_event returns
        // true early, which is correct behaviour, so accept that too.
        let start = std::time::Instant::now();
        let event = wait_event(file.as_raw_fd(), Duration::from_millis(500)).unwrap();
        let elapsed = start.elapsed();
        assert!(
            event || elapsed >= Duration::from_millis(400),
            "poll() returned in {:?} with no event: trigger not registered?",
            elapsed
        );
    }
}
