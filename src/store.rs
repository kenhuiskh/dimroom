//! Pictures on disk. Only the newest capture is kept: everything here can be made again.
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// In CSS pixels, for a page longer than the window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// The page goes on below the picture.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub below: bool,
    /// Seconds since 1970.
    pub at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub run: String,
    pub finished: u64,
    pub took_ms: u64,
    /// Key: `flow/state/variant/size`.
    pub shots: BTreeMap<String, Shot>,
}

pub fn load(captures: &Path) -> Option<Manifest> {
    serde_json::from_slice(&std::fs::read(captures.join("current.json")).ok()?).ok()
}

/// One capture at a time for each project, because a new one removes the older runs. Waits for its turn.
pub async fn turn(captures: &Path) -> Result<std::fs::File> {
    let path = captures.with_extension("turn");
    Ok(tokio::task::spawn_blocking(move || lock(&path)).await??)
}

/// Keeps the current pictures in place while they are read or replaced. Only for short work.
pub fn hold(captures: &Path) -> std::io::Result<std::fs::File> {
    lock(&captures.with_extension("hold"))
}

/// Beside the project's folder, not in it. Free again when the file is dropped, or its program ends.
fn lock(path: &Path) -> std::io::Result<std::fs::File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let file = std::fs::File::create(path)?;
    if file.try_lock().is_err() {
        if path.extension().is_some_and(|x| x == "turn") {
            eprintln!("Waiting for another capture of this app to finish");
        }
        file.lock()?;
    }
    Ok(file)
}

/// Writes the list of pictures. The caller holds them.
pub fn save(captures: &Path, m: &Manifest) -> Result<()> {
    let temp = captures.join("current.json.new");
    std::fs::write(&temp, serde_json::to_vec_pretty(m)?)?;
    std::fs::rename(&temp, captures.join("current.json")).context("cannot save the capture")
}

/// Makes `next` the current capture, then removes older runs.
pub fn publish(captures: &Path, next: &Manifest) -> Result<()> {
    let _still = hold(captures)?;
    save(captures, next)?;
    for entry in std::fs::read_dir(captures)?.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with("run-") && *name != *next.run {
            std::fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

/// Carries a picture from the current run into the next one without storing it twice.
pub fn carry(from: PathBuf, to: PathBuf) -> std::io::Result<()> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let link = |from: &Path, to: &Path| std::fs::hard_link(from, to).or_else(|_| std::fs::copy(from, to).map(|_| ()));
    // The list of what is in the picture goes with it. Older captures have none.
    let list = |p: &Path| p.with_extension("json");
    if list(&from).is_file() {
        link(&list(&from), &list(&to))?;
    }
    link(&from, &to)
}
