//! The one folder that holds everything showmei downloads or generates.
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// `$SHOWMEI_HOME`, or `~/.showmei`.
pub fn home() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("SHOWMEI_HOME").filter(|d| !d.is_empty()) {
        return Ok(std::path::absolute(dir)?);
    }
    Ok(std::env::home_dir().context("no home folder; set SHOWMEI_HOME")?.join(".showmei"))
}

pub fn worker_dir() -> Result<PathBuf> {
    Ok(home()?.join("worker"))
}

pub fn captures_dir() -> Result<PathBuf> {
    Ok(home()?.join("captures"))
}

/// What the owner wrote. `clean` never touches it.
pub fn orders_dir() -> Result<PathBuf> {
    Ok(home()?.join("orders"))
}

pub fn size_of(path: &Path) -> u64 {
    let Ok(meta) = path.symlink_metadata() else { return 0 };
    if !meta.is_dir() {
        // Space really used on disk, as `du` counts it.
        return std::os::unix::fs::MetadataExt::blocks(&meta) * 512;
    }
    std::fs::read_dir(path).map_or(0, |entries| entries.flatten().map(|e| size_of(&e.path())).sum())
}

pub fn human(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{:.0} KB", bytes as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}
