//! Installs and starts the web worker. Its files are part of this program; its packages go in `~/.showmei/worker`.
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use std::path::PathBuf;
use std::process::Stdio;
use crate::node::tool;

const FILES: [(&str, &str); 3] = [
    ("web.mjs", include_str!("../worker/web.mjs")),
    ("package.json", include_str!("../worker/package.json")),
    ("package-lock.json", include_str!("../worker/package-lock.json")),
];

#[derive(Deserialize)]
pub struct Browser {
    pub ok: bool,
    pub version: Option<String>,
    pub browsers: Option<String>,
    pub error: Option<String>,
}

fn current(dir: &std::path::Path) -> bool {
    FILES.iter().all(|(name, text)| std::fs::read_to_string(dir.join(name)).is_ok_and(|t| t == *text)) && dir.join("node_modules/playwright").is_dir()
}

pub fn installed() -> Result<bool> {
    Ok(current(&crate::home::worker_dir()?))
}

/// Writes the worker's files, and installs its packages when they are missing or changed.
pub async fn install() -> Result<PathBuf> {
    crate::node::ready().await?;
    let dir = crate::home::worker_dir()?;
    if current(&dir) {
        return Ok(dir);
    }
    std::fs::create_dir_all(&dir)?;
    let lock_same = std::fs::read_to_string(dir.join("package-lock.json")).is_ok_and(|t| t == FILES[2].1);
    for (name, text) in FILES {
        std::fs::write(dir.join(name), text)?;
    }
    if !(lock_same && dir.join("node_modules/playwright").is_dir()) {
        // On standard error: under `showmei mcp`, standard output belongs to the protocol.
        eprintln!("Installing the web worker in {}", dir.display());
        let status = tool("npm").args(["ci", "--ignore-scripts", "--no-audit", "--no-fund", "--loglevel=error"]).current_dir(&dir).stdout(Stdio::null()).status().await;
        ensure!(status.context("npm did not start")?.success(), "npm could not install the web worker");
    }
    Ok(dir)
}

pub async fn browser() -> Result<Browser> {
    let out = tool("node").args(["web.mjs", "--check"]).current_dir(crate::home::worker_dir()?).output().await.context("node did not start")?;
    serde_json::from_slice(&out.stdout).with_context(|| format!("the web worker did not start: {}", String::from_utf8_lossy(&out.stderr).trim()))
}

/// Installs the worker, and the browser it needs unless Playwright already has it.
pub async fn setup() -> Result<()> {
    let version = crate::node::ready().await?;
    let dir = install().await?;
    let mut found = browser().await?;
    if !found.ok {
        println!("Downloading Playwright's Chromium to {}. This happens once", found.browsers.as_deref().unwrap_or("its usual folder"));
        let status = tool("npx").args(["playwright", "install", "chromium-headless-shell"]).current_dir(&dir).status().await?;
        ensure!(status.success(), "Playwright could not install its browser");
        found = browser().await?;
    }
    match found {
        Browser { ok: true, version: chromium, browsers, .. } => println!("Ready: Node {version}, Chromium {} in {}", chromium.unwrap_or_default(), browsers.unwrap_or_default()),
        Browser { .. } if cfg!(target_os = "linux") => bail!("Chromium is here but does not start. This Linux probably lacks libraries it needs. Install them once (it asks for your password), then run showmei again:\n  cd {} && {}npx playwright install-deps chromium-headless-shell", dir.display(), crate::node::path_hint()),
        Browser { error, .. } => bail!("Chromium does not start: {}", error.unwrap_or_default()),
    }
    Ok(())
}
