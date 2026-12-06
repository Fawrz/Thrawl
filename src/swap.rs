use std::fs;
use std::io;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::command::run_timeout;

pub fn create_swap_file(path: &Path, size_mb: u32) -> io::Result<()> {
    let active = is_swap_active(path)?;
    if !swap_file_safe_to_overwrite(active) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "refusing to truncate an already-active swap file",
        ));
    }
    create_swap_file_unchecked(path, size_mb)
}

/// True only when it is safe to (re)create/truncate `path` as a fresh swap file.
/// An already kernel-active swap must never be truncated.
pub(crate) fn swap_file_safe_to_overwrite(active: bool) -> bool {
    !active
}

fn create_swap_file_unchecked(path: &Path, size_mb: u32) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(path)?;
    allocate_swap_file(&file, (size_mb as u64) * 1024 * 1024)
}

/// Allocate `size_bytes` of real backing storage for a swap file.
///
/// `swapon` rejects files with holes (EINVAL on ext4/f2fs), so a swap
/// file must never be created sparse with `set_len` (truncate) alone.
/// `fallocate` allocates the blocks without writing them, so it is fast
/// even for large files. Only filesystems that do not implement
/// fallocate (EOPNOTSUPP/ENOSYS) fall back to `set_len`; on those the
/// later `swapon` may still fail, but the old behaviour is preserved
/// instead of breaking creation outright. Other errors (e.g. ENOSPC)
/// are propagated.
fn allocate_swap_file(file: &fs::File, size_bytes: u64) -> io::Result<()> {
    if size_bytes == 0 {
        return file.set_len(0);
    }
    let ret = unsafe { libc::fallocate(file.as_raw_fd(), 0, 0, size_bytes as libc::off_t) };
    if ret == 0 {
        return Ok(());
    }
    let err = io::Error::last_os_error();
    match err.raw_os_error() {
        Some(libc::EOPNOTSUPP) | Some(libc::ENOSYS) => file.set_len(size_bytes),
        _ => Err(err),
    }
}

pub fn mkswap(path: &Path) -> io::Result<()> {
    let s = path.to_string_lossy();
    run_timeout("mkswap", &[s.as_ref()], Duration::from_secs(10))?;
    Ok(())
}

pub fn swapon(path: &Path) -> io::Result<()> {
    let s = path.to_string_lossy();
    run_timeout("swapon", &[s.as_ref()], Duration::from_secs(10))?;
    Ok(())
}

pub fn swapoff(path: &Path) -> io::Result<()> {
    let s = path.to_string_lossy();
    run_timeout("swapoff", &[s.as_ref()], Duration::from_secs(10))?;
    Ok(())
}

fn flag_name(path: &Path) -> String {
    let safe: String = path
        .to_string_lossy()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    safe
}

pub fn record(flags_dir: &Path, path: &Path) -> io::Result<()> {
    let dir = flags_dir.join("swap.d");
    fs::create_dir_all(&dir)?;
    fs::write(
        dir.join(format!("{}.swap", flag_name(path))),
        path.to_string_lossy().as_ref(),
    )
}

pub fn unrecord(flags_dir: &Path, path: &Path) -> io::Result<()> {
    let dir = flags_dir.join("swap.d");
    fs::remove_file(dir.join(format!("{}.swap", flag_name(path))))
}

pub fn record_zram(flags_dir: &Path, idx: u32) -> io::Result<()> {
    let dir = flags_dir.join("swap.d");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join(format!("zram{}.zram", idx)), idx.to_string())
}

pub fn unrecord_zram(flags_dir: &Path, idx: u32) -> io::Result<()> {
    let dir = flags_dir.join("swap.d");
    fs::remove_file(dir.join(format!("zram{}.zram", idx)))
}

pub fn list_owned_zram(flags_dir: &Path) -> io::Result<Vec<u32>> {
    let dir = flags_dir.join("swap.d");
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        if let Some(rest) = name.strip_suffix(".zram") {
            if let Some(idx_str) = rest.strip_prefix("zram") {
                if let Ok(idx) = idx_str.parse::<u32>() {
                    out.push(idx);
                }
            }
        }
    }
    out.sort_unstable();
    Ok(out)
}

pub fn list_owned_swap(flags_dir: &Path) -> io::Result<Vec<PathBuf>> {
    let dir = flags_dir.join("swap.d");
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        if name.ends_with(".swap") {
            let content = fs::read_to_string(entry.path())?.trim().to_string();
            out.push(PathBuf::from(content));
        }
    }
    Ok(out)
}

pub fn read_active_swap_paths() -> io::Result<Vec<String>> {
    let content = std::fs::read_to_string("/proc/swaps")?;
    let mut out = Vec::new();
    for line in content.lines().skip(1) {
        if let Some(p) = line.split_whitespace().next() {
            if !p.is_empty() {
                out.push(p.to_string());
            }
        }
    }
    Ok(out)
}

fn has_swap_entry(content: &str, path: &Path) -> bool {
    let target = path.to_string_lossy();
    content
        .lines()
        .any(|line| line.split_whitespace().next() == Some(target.as_ref()))
}

pub fn is_swap_active(path: &Path) -> io::Result<bool> {
    let content = std::fs::read_to_string("/proc/swaps")?;
    Ok(has_swap_entry(&content, path))
}

pub fn read_swap_usage_pct() -> Option<f64> {
    let content = std::fs::read_to_string("/proc/swaps").ok()?;
    let mut total_used: u64 = 0;
    let mut total_size: u64 = 0;
    for line in content.lines().skip(1) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 4 {
            if let (Ok(s), Ok(u)) = (parts[2].parse::<u64>(), parts[3].parse::<u64>()) {
                total_size += s;
                total_used += u;
            }
        }
    }
    if total_size == 0 {
        Some(0.0)
    } else {
        Some((total_used as f64) * 100.0 / (total_size as f64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn list(flags_dir: &Path) -> io::Result<Vec<PathBuf>> {
        let dir = flags_dir.join("swap.d");
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let mut paths = Vec::new();
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_string();
            if name.ends_with(".swap") {
                let content = fs::read_to_string(entry.path())?;
                paths.push(PathBuf::from(content.trim()));
            }
        }
        Ok(paths)
    }

    #[test]
    fn record_and_list_roundtrip() {
        let tmp = std::env::temp_dir().join("thrawl_swap_test");
        let _ = std::fs::remove_dir_all(&tmp);
        let _ = std::fs::create_dir_all(&tmp);
        let p = PathBuf::from("/data/adb/thrawl/swap/swapfile0");
        record(&tmp, &p).unwrap();
        let paths = list(&tmp).unwrap();
        assert_eq!(paths, vec![p.clone()]);
        unrecord(&tmp, &p).unwrap();
        let paths2 = list(&tmp).unwrap();
        assert!(paths2.is_empty());
    }

    #[test]
    fn detects_active_swap_entry() {
        let content = "\
Filename                                Type            Size            Used            Priority
/dev/block/zram0                        partition       4194304         1024            -2
/data/adb/thrawl/swap/swapfile0         file            1048576         0               -2
";
        assert!(has_swap_entry(content, &PathBuf::from("/dev/block/zram0")));
        assert!(has_swap_entry(
            content,
            &PathBuf::from("/data/adb/thrawl/swap/swapfile0")
        ));
        assert!(!has_swap_entry(content, &PathBuf::from("/dev/block/zram3")));
        assert!(!has_swap_entry("", &PathBuf::from("/dev/block/zram0")));
    }

    #[test]
    fn list_owned_zram_parses_flags() {
        let tmp = std::env::temp_dir().join("thrawl_list_zram_test");
        let _ = std::fs::remove_dir_all(&tmp);
        let _ = std::fs::create_dir_all(&tmp);
        record_zram(&tmp, 0).unwrap();
        record_zram(&tmp, 3).unwrap();
        let idxs = list_owned_zram(&tmp).unwrap();
        assert_eq!(idxs, vec![0, 3]);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn list_owned_swap_parses_flags() {
        let tmp = std::env::temp_dir().join("thrawl_list_swap_test");
        let _ = std::fs::remove_dir_all(&tmp);
        let _ = std::fs::create_dir_all(&tmp);
        let p = PathBuf::from("/data/adb/thrawl/swap/swapfile0");
        record(&tmp, &p).unwrap();
        let paths = list_owned_swap(&tmp).unwrap();
        assert_eq!(paths, vec![p]);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn list_owned_zram_missing_dir_is_empty() {
        let tmp = std::env::temp_dir().join("thrawl_list_zram_missing");
        let _ = std::fs::remove_dir_all(&tmp);
        let idxs = list_owned_zram(&tmp).unwrap();
        assert!(idxs.is_empty());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn create_swap_file_unchecked_creates_expected_size() {
        use std::os::unix::fs::MetadataExt;
        let tmp = std::env::temp_dir().join("thrawl_create_swap_test");
        let _ = std::fs::remove_dir_all(&tmp);
        let _ = std::fs::create_dir_all(&tmp);
        let p = tmp.join("swapfile0");
        create_swap_file_unchecked(&p, 1).unwrap();
        let meta = std::fs::metadata(&p).unwrap();
        assert_eq!(meta.len(), 1024 * 1024);
        // Regression test for the sparse-file bug: swapon rejects files
        // with holes, so the file must actually own its blocks.
        assert!(
            meta.blocks() * 512 >= 1024 * 1024,
            "swap file is sparse: {} blocks allocated for 1 MiB",
            meta.blocks()
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn create_swap_safe_to_overwrite_decision() {
        assert!(swap_file_safe_to_overwrite(false));
        assert!(!swap_file_safe_to_overwrite(true));
    }

    #[test]
    fn zram_record_roundtrip() {
        let tmp = std::env::temp_dir().join("thrawl_zram_test");
        let _ = std::fs::remove_dir_all(&tmp);
        let _ = std::fs::create_dir_all(&tmp);
        record_zram(&tmp, 0).unwrap();
        record_zram(&tmp, 3).unwrap();
        let dir = tmp.join("swap.d");
        let entries: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".zram"))
            .map(|e| fs::read_to_string(e.path()).unwrap().trim().to_string())
            .collect();
        assert!(entries.contains(&"0".to_string()));
        assert!(entries.contains(&"3".to_string()));
        unrecord_zram(&tmp, 0).unwrap();
        unrecord_zram(&tmp, 3).unwrap();
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
