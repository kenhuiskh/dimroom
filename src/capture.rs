//! Runs the web worker over a project's flows and files what it returns.
use crate::project::{Project, Variant};
use crate::store::{self, Manifest, Shot};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::io::{IsTerminal, Write};
use std::process::Stdio;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

#[derive(Default)]
pub struct Options {
    pub flows: Vec<String>,
    pub jobs: usize,
    pub url: Option<String>,
    /// Selectors of waits that dimroom guessed. Those that do not hold everywhere come back in the report.
    pub guessed: Vec<String>,
}

#[derive(Default, Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub cookies: Vec<Item>,
    pub local_storage: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Item {
    name: String,
    value: String,
}

#[derive(Deserialize)]
struct Event {
    event: String,
    #[serde(default)]
    flow: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    variant: String,
    #[serde(default)]
    size: String,
    file: Option<String>,
    height: Option<u32>,
    #[serde(default)]
    below: bool,
    problem: Option<String>,
    selector: Option<String>,
    /// What a frozen page could not take along.
    #[serde(default)]
    lost: Vec<String>,
    #[serde(default)]
    bytes: u64,
}

/// Reads what a session command printed. Never puts a value in an error: values are secrets.
fn parse_session(text: &str) -> Result<Session> {
    let mut session = Session::default();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (list, pair) = match line.strip_prefix("localStorage:") {
            Some(rest) => (&mut session.local_storage, rest),
            None => (&mut session.cookies, line.split(';').next().unwrap_or_default()),
        };
        let (name, value) = pair.split_once('=').filter(|(n, _)| !n.trim().is_empty()).context("a session command must print name=value or localStorage:name=value on each line")?;
        list.push(Item { name: name.trim().into(), value: value.trim().into() });
    }
    Ok(session)
}

pub async fn sign_in(project: &Project, variant: &Variant, url: &str) -> Result<Session> {
    let Some(command) = &variant.session else { return Ok(Session::default()) };
    let out = Command::new("sh").arg("-c").arg(command).current_dir(&project.root).env("DIMROOM_BASE_URL", url).stdin(Stdio::null()).output().await?;
    ensure!(out.status.success(), "the session command of \"{}\" failed: {}", variant.id, String::from_utf8_lossy(&out.stderr).trim());
    let session = parse_session(&String::from_utf8_lossy(&out.stdout)).with_context(|| format!("variant \"{}\"", variant.id))?;
    ensure!(session != Session::default(), "the session command of \"{}\" printed nothing", variant.id);
    Ok(session)
}

/// The app's commit, with `+` when it has uncommitted changes.
pub async fn commit(project: &Project) -> Option<String> {
    let git = |args: &'static [&'static str]| Command::new("git").arg("-C").arg(&project.root).args(args).stderr(Stdio::null()).output();
    let head = git(&["rev-parse", "--short", "HEAD"]).await.ok().filter(|o| o.status.success())?;
    let dirty = git(&["status", "--porcelain", "--", ".", ":(exclude).dimroom"]).await.is_ok_and(|o| !o.stdout.is_empty());
    Some(format!("{}{}", String::from_utf8_lossy(&head.stdout).trim(), if dirty { "+" } else { "" }))
}

pub struct Report {
    pub taken: usize,
    pub total: usize,
    pub took_ms: u64,
    pub bytes: u64,
    /// Key and problem of each state that could not be captured.
    pub failed: Vec<(String, String)>,
    pub dropped: Vec<String>,
}

/// How many flows to play at once, unless the owner says otherwise.
pub fn jobs() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 8))
}

/// Prints nothing but live progress on a terminal: `dimroom mcp` also uses it.
pub async fn run(project: &Project, options: Options) -> Result<Report> {
    let captures = project.captures()?;
    let _turn = store::turn(&captures).await?;
    let started = Instant::now();
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
    let url = options.url.as_deref().unwrap_or(&project.config.base_url);
    for id in &options.flows {
        ensure!(project.flows.iter().any(|f| f.id == *id), "there is no flow \"{id}\"");
    }
    let wanted: Vec<_> = project.flows.iter().filter(|f| options.flows.is_empty() || options.flows.contains(&f.id)).collect();
    ensure!(!wanted.is_empty(), "the map is empty. Run \"dimroom\" and press \"Start exploring\" on the board, or write a flow in .dimroom/flows");
    let worker = crate::worker::install().await?;

    let mut sessions: HashMap<&str, Session> = HashMap::new();
    for v in &project.config.variants {
        if wanted.iter().any(|f| project.variants_of(f).any(|x| x.id == v.id)) {
            sessions.insert(&v.id, sign_in(project, v, url).await?);
        }
    }
    let mut plays = Vec::new();
    let mut total = 0;
    for f in &wanted {
        for size in project.sizes_of(f) {
            for v in project.variants_of(f) {
                let s = &sessions[v.id.as_str()];
                total += f.states.len();
                plays.push(serde_json::json!({ "flow": f, "size": size, "variant": { "id": v.id, "cookies": s.cookies, "localStorage": s.local_storage } }));
            }
        }
    }

    let run = format!("run-{}", now.as_millis());
    let dir = captures.join(&run);
    std::fs::create_dir_all(&dir)?;
    let commit = commit(project).await;
    let job = serde_json::json!({ "baseUrl": url, "outDir": dir, "jobs": options.jobs.max(1), "stepTimeoutMs": project.config.step_timeout_ms, "hide": project.config.hide, "block": project.config.block, "guessed": options.guessed, "plays": plays });

    let result = drive(&worker, &job, total, now.as_secs(), commit).await;
    let Done { shots, bytes, dropped, .. } = match result {
        Ok(done) => done,
        Err(e) => {
            // The last good capture stays; only this unfinished one goes.
            let _ = std::fs::remove_dir_all(&dir);
            return Err(e);
        }
    };

    let failed: Vec<_> = shots.iter().filter_map(|(k, s)| Some((k.clone(), s.problem.clone()?))).collect();
    let taken = shots.len() - failed.len();
    let mut all = BTreeMap::new();
    if !options.flows.is_empty() && let Some(old) = store::load(&captures) {
        for (key, shot) in old.shots {
            let flow = key.split('/').next().unwrap_or_default();
            if options.flows.iter().any(|f| f == flow) || !project.flows.iter().any(|f| f.id == flow) {
                continue;
            }
            if let Some(file) = &shot.file {
                store::carry(captures.join(&old.run).join(file), dir.join(file)).with_context(|| format!("cannot keep {file}"))?;
            }
            all.insert(key, shot);
        }
    }
    all.extend(shots);
    let took_ms = started.elapsed().as_millis() as u64;
    store::publish(&captures, &Manifest { run, finished: now.as_secs() + took_ms / 1000, took_ms, shots: all })?;

    Ok(Report { taken, total, took_ms, bytes, failed, dropped })
}

/// What the worker did.
#[derive(Default)]
pub struct Done {
    pub shots: BTreeMap<String, Shot>,
    pub bytes: u64,
    pub dropped: Vec<String>,
    /// By key: what each frozen page could not take along.
    pub lost: BTreeMap<String, Vec<String>>,
}

pub async fn drive(worker: &std::path::Path, job: &serde_json::Value, total: usize, at: u64, commit: Option<String>) -> Result<Done> {
    let mut child = crate::node::tool("node").arg("web.mjs").current_dir(worker).stdin(Stdio::piped()).stdout(Stdio::piped()).kill_on_drop(true).spawn().context("node did not start")?;
    let mut stdin = child.stdin.take().context("no worker input")?;
    stdin.write_all(&serde_json::to_vec(job)?).await?;
    drop(stdin);
    let mut lines = BufReader::new(child.stdout.take().context("no worker output")?).lines();
    let (mut all, mut done) = (Done::default(), false);
    let live = total > 0 && std::io::stdout().is_terminal();
    while let Some(line) = lines.next_line().await? {
        let e: Event = serde_json::from_str(&line).with_context(|| format!("the web worker said something unexpected: {line}"))?;
        match e.event.as_str() {
            "shot" | "failed" => {
                all.bytes += e.bytes;
                let key = format!("{}/{}/{}/{}", e.flow, e.state, e.variant, e.size);
                if !e.lost.is_empty() {
                    all.lost.insert(key.clone(), e.lost);
                }
                all.shots.insert(key, Shot { file: e.file, height: e.height, below: e.below, problem: e.problem, at, commit: commit.clone() });
                if live {
                    print!("\r{}/{total}", all.shots.len());
                    std::io::stdout().flush()?;
                }
            }
            "drop" => all.dropped.extend(e.selector),
            "fatal" => bail!(e.problem.unwrap_or_default()),
            _ => done = true,
        }
    }
    if live {
        print!("\r");
    }
    ensure!(child.wait().await?.success() && done, "the web worker stopped early");
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_cookies_and_local_storage() {
        let s = parse_session("sid=a=b; Path=/\n\nlocalStorage:token={\"x\":\"1;2\"}\n").unwrap();
        assert_eq!(s.cookies, [Item { name: "sid".into(), value: "a=b".into() }]);
        assert_eq!(s.local_storage, [Item { name: "token".into(), value: "{\"x\":\"1;2\"}".into() }]);
    }

    #[test]
    fn a_bad_session_line_does_not_leak_it() {
        let error = format!("{:#}", parse_session("secret-without-equals").unwrap_err());
        assert!(!error.contains("secret"));
    }
}
