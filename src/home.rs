//! The one folder that holds everything dimroom downloads or generates.
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// `$DIMROOM_HOME`, or `~/.dimroom`.
pub fn home() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("DIMROOM_HOME").filter(|d| !d.is_empty()) {
        return Ok(std::path::absolute(dir)?);
    }
    let user = std::env::home_dir().context("no home folder; set DIMROOM_HOME")?;
    let dir = user.join(".dimroom");
    moved(&user.join(".showmei"), &dir)?;
    Ok(dir)
}

/// dimroom was called showmei up to version 0.0.3. What is still under the old name moves, once, and only where nothing has the new name.
pub fn moved(old: &Path, new: &Path) -> Result<()> {
    if !new.exists() && old.is_dir() {
        match std::fs::rename(old, new) {
            Ok(()) => eprintln!("showmei is now dimroom: moved {} to {}", old.display(), new.display()),
            // Another dimroom that started at the same moment was first.
            Err(_) if new.exists() => {}
            Err(e) => return Err(e).with_context(|| format!("cannot move {} to {}", old.display(), new.display())),
        }
    }
    Ok(())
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

/// Frozen screens and the looks tried on them. `clean` never touches it.
pub fn fittings_dir() -> Result<PathBuf> {
    Ok(home()?.join("fittings"))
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
