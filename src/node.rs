//! Node, which the web worker runs on. The computer's own is used when it is new enough.
//! Otherwise dimroom brings one, from nodejs.org, and keeps it to itself in `~/.dimroom/node`.
use anyhow::{Context, Result, bail, ensure};
use std::path::PathBuf;
use std::process::Stdio;
use tokio::process::Command;

const VERSION: &str = "v24.22.0";
const OLDEST: u32 = 22;
/// The checksums that nodejs.org publishes for this version.
const BUILDS: [(&str, &str, &str, &str); 4] = [
    ("macos", "aarch64", "darwin-arm64", "6a9724d9b50a5f22b4816cded441b5a8d9ddae546191a5e5b7efa5a5e2ee26d5"),
    ("macos", "x86_64", "darwin-x64", "495e3f273c645f3c4677d438304cdfc701729ea5dec5728f5c8e76a2dece4b91"),
    ("linux", "aarch64", "linux-arm64", "b7e7991d5407815adfa74a2a9cd4db683552c8ce32ff4a295c22e972849c3f5d"),
    ("linux", "x86_64", "linux-x64", "28ea0a438de9a13bd7891fd758eee6c7819ee8af5442dfd8d45bd65e56d4228c"),
];

pub fn dir() -> Result<PathBuf> {
    Ok(crate::home::home()?.join("node"))
}

fn own_bin() -> Option<PathBuf> {
    Some(dir().ok()?.join(VERSION).join("bin")).filter(|b| b.join("node").is_file())
}

/// `node`, `npm` or `npx`: dimroom's own when it has one, else the computer's.
pub fn tool(name: &str) -> Command {
    let Some(bin) = own_bin() else { return Command::new(name) };
    let mut c = Command::new(bin.join(name));
    // npm and npx start "node" by name.
    let path = std::env::var_os("PATH").unwrap_or_default();
    if let Ok(path) = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&path))) {
        c.env("PATH", path);
    }
    c
}

/// What to put before a command the owner types, so that it finds dimroom's own Node.
pub fn path_hint() -> String {
    own_bin().map_or(String::new(), |b| format!("PATH={}:$PATH ", b.display()))
}

/// The version in use, and whether it is new enough.
pub async fn version() -> Option<(String, bool)> {
    let out = tool("node").arg("--version").output().await.ok().filter(|o| o.status.success())?;
    let version = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let major = version.trim_start_matches('v').split('.').next()?.parse::<u32>().ok()?;
    Some((version, major >= OLDEST))
}

pub fn own() -> bool {
    own_bin().is_some()
}

/// Makes sure there is a Node to use, and says which.
pub async fn ready() -> Result<String> {
    let old = match version().await {
        Some((v, true)) => return Ok(v),
        Some((v, false)) => format!("Node {v} is too old for dimroom"),
        None => "Node is not here".into(),
    };
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    let Some((_, _, build, sum)) = BUILDS.iter().find(|b| (b.0, b.1) == (os, arch)) else {
        bail!("{old}. Get version {OLDEST} or later from https://nodejs.org");
    };
    let dir = dir()?;
    eprintln!("{old}, so dimroom gets its own from nodejs.org (50 MB, once), in {}", dir.display());
    std::fs::create_dir_all(&dir)?;
    let (name, half) = (format!("node-{VERSION}-{build}"), dir.join("download"));
    let _ = std::fs::remove_dir_all(&half);
    std::fs::create_dir_all(&half)?;
    let file = half.join("node.tar.gz");
    let run = |c: &mut Command| c.stdin(Stdio::null()).stdout(Stdio::null()).kill_on_drop(true).status();
    let got = run(Command::new("curl").args(["-fsSL", "--proto", "=https", "--retry", "2", "-o"]).arg(&file).arg(format!("https://nodejs.org/dist/{VERSION}/{name}.tar.gz"))).await.context("curl did not start")?;
    ensure!(got.success(), "Node could not be downloaded. Check the connection, or get version {OLDEST} or later from https://nodejs.org");
    // macOS has shasum, and most Linux systems only sha256sum.
    let mut found = Command::new("shasum").args(["-a", "256"]).arg(&file).output().await;
    if found.is_err() {
        found = Command::new("sha256sum").arg(&file).output().await;
    }
    let found = String::from_utf8_lossy(&found.context("cannot check the download")?.stdout).into_owned();
    ensure!(found.split_whitespace().next() == Some(*sum), "the downloaded Node is not the published one, so it was not used");
    ensure!(run(Command::new("tar").arg("-xzf").arg(&file).arg("-C").arg(&half)).await?.success(), "the downloaded Node could not be opened");
    let _ = std::fs::remove_dir_all(dir.join(VERSION));
    std::fs::rename(half.join(name), dir.join(VERSION))?;
    let _ = std::fs::remove_dir_all(half);
    version().await.filter(|v| v.1).map(|v| v.0).context("the downloaded Node does not start")
}
