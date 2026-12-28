//! `dimroom` on its own: gets everything ready, then becomes the owner's Claude Code session in this terminal.
//! Claude Code still asks for every permission itself. Nothing here allows a tool in advance.
use crate::project::{self, Project};
use crate::{serve, worker};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// What a session is told to begin with.
pub const BEGIN: &str = "開工 · Start work";

pub async fn run(here: &Path, resume: Option<String>) -> Result<()> {
    // The tools first, so that a missing one leaves nothing behind in the app.
    let claude = Command::new("claude").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status();
    ensure!(claude.is_ok_and(|s| s.success()), "Claude Code is missing. Get it from https://claude.com/claude-code");
    worker::setup().await?;
    // Resolves "." and links, so one app is always the same project.
    let here = here.canonicalize().with_context(|| format!("there is no folder {}", here.display()))?;
    // Finding it also moves a project from before the new name.
    if Project::find(&here).is_err() && !here.ancestors().any(|d| d.join(".dimroom/dimroom.json").is_file()) {
        ensure!(std::env::home_dir().is_none_or(|h| h != here), "this is your home folder. Go to your app's folder first");
        println!("Added {}", project::init(&here)?.display());
    }
    let project = Project::find(&here)?;
    if let Some((port, _)) = serve::find(&project.root, 4888).await {
        println!("Board: http://localhost:{port}");
    }
    // The board only appears with the session, so another process waits for it.
    let _ = Command::new(std::env::current_exe()?).arg("--project").arg(&project.root).args(["open", "--session", &std::process::id().to_string()]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    let mut claude = Command::new("claude");
    claude.current_dir(&project.root);
    if let Some(id) = resume {
        claude.args(["--resume", &id]);
    }
    // The words come first: --mcp-config takes every plain argument after it.
    claude.arg(BEGIN);
    if !connected(&project.root) {
        // Given for this session only, so the app needs no .mcp.json. The timeout lets Claude wait for hours.
        let server = json!({ "mcpServers": { "dimroom": { "command": std::env::current_exe()?, "args": ["--project", project.root, "mcp"], "timeout": 100_000_000 } } });
        claude.args(["--mcp-config", &server.to_string()]);
    }
    Err(claude.exec()).context("Claude Code did not start")
}

/// Waits for the board, for as long as the session that started this is there.
/// The session is named, because it may already be gone when this starts.
pub async fn open(root: &Path, session: u32) {
    while std::os::unix::process::parent_id() == session {
        if let Some((port, true)) = serve::find(root, 4888).await {
            let program = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
            let _ = Command::new(program).arg(format!("http://localhost:{port}")).status();
            return;
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
}

/// The app's own .mcp.json already has dimroom.
fn connected(root: &Path) -> bool {
    std::fs::read(root.join(".mcp.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).is_some_and(|v| v["mcpServers"]["dimroom"].is_object())
}

/// What to type in a terminal to start dimroom: its name, or its path when it is not installed.
pub fn command() -> String {
    let on_path = std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("dimroom").is_file()));
    if on_path {
        return "dimroom".into();
    }
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("dimroom"));
    format!("'{}'", exe.display().to_string().replace('\'', r"'\''"))
}
