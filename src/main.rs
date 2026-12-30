mod capture;
mod explore;
mod fit;
mod home;
mod mcp;
mod node;
mod orders;
mod project;
mod serve;
mod start;
mod store;
mod usage;
mod worker;

use anyhow::Result;
use clap::{Parser, Subcommand};
use project::Project;
use std::path::PathBuf;
use std::process::ExitCode;

/// See every screen of your app on one board. AI 話搞掂？睇過先。
///
/// Run it alone in your app's folder to begin: it sets up what is missing and opens Claude Code, ready for orders.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// The app's folder [default: this folder or the nearest one above with .dimroom/]
    #[arg(long, global = true)]
    project: Option<PathBuf>,
    /// Open this Claude Code session again, in place of a new one
    #[arg(long, value_name = "SESSION")]
    resume: Option<String>,
    /// The app's folder, as in `dimroom .`
    folder: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Install the web worker, and the browser if it is missing
    Setup,
    /// Add .dimroom/ to an app
    Init,
    /// Photograph every screen
    Capture {
        /// Only this flow; repeat for more
        #[arg(long = "flow")]
        flows: Vec<String>,
        /// How many flows to play at once, each in a browser of its own
        #[arg(long, default_value_t = capture::jobs())]
        jobs: usize,
        /// The app's address, in place of baseUrl
        #[arg(long)]
        url: Option<String>,
    },
    /// Show the board, without Claude
    Serve {
        /// The first port to try. Another app's board may have it already
        #[arg(long, default_value_t = 4888)]
        port: u16,
    },
    /// Let an AI session take orders from the board. Claude Code starts this itself: see the README
    Mcp {
        /// The board's port. The next free one is used when another app has it
        #[arg(long, default_value_t = 4888)]
        port: u16,
    },
    /// Open the board in the browser as soon as it is there. `dimroom` starts this itself
    #[command(hide = true)]
    Open {
        #[arg(long)]
        session: u32,
    },
    /// List what is installed, where it is and how big it is
    Doctor,
    /// Delete all captures; they can be made again
    Clean {
        /// Also delete the web worker, and dimroom's own Node
        #[arg(long)]
        all: bool,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    match run(Cli::parse()).await {
        Ok(code) => code,
        Err(e) => {
            eprintln!("dimroom: {e:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> Result<ExitCode> {
    let here = cli.project.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(command) = cli.command else {
        start::run(&cli.folder.unwrap_or(here), cli.resume).await?;
        return Ok(ExitCode::SUCCESS);
    };
    match command {
        Cmd::Setup => worker::setup().await?,
        Cmd::Init => println!("Added {}. Now run \"dimroom\".", project::init(&here)?.display()),
        Cmd::Capture { flows, jobs, url } => {
            let r = capture::run(&Project::find(&here)?, capture::Options { flows, jobs, url, ..Default::default() }).await?;
            println!("Captured {} of {} screens in {:.1} s ({})", r.taken, r.total, r.took_ms as f64 / 1000.0, home::human(r.bytes));
            for (key, problem) in &r.failed {
                println!("  {key}: {problem}");
            }
            if !r.failed.is_empty() {
                return Ok(ExitCode::FAILURE);
            }
        }
        Cmd::Serve { port } => serve::run(&Project::find(&here)?, port).await?,
        Cmd::Mcp { port } => {
            let start = std::env::var_os("CLAUDE_PROJECT_DIR").filter(|_| cli.project.is_none()).map_or(here, PathBuf::from);
            mcp::run(Project::find(&start)?, port).await?;
        }
        Cmd::Open { session } => start::open(&Project::find(&here)?.root, session).await,
        Cmd::Doctor => doctor(&here).await?,
        Cmd::Clean { all } => clean(all)?,
    }
    Ok(ExitCode::SUCCESS)
}

async fn doctor(here: &std::path::Path) -> Result<()> {
    let row = |what: &str, value: String| println!("{what:<12}{value}");
    let folder = |p: PathBuf| format!("{}  {}", home::human(home::size_of(&p)), p.display());
    row("dimroom", format!("{}  {}", env!("CARGO_PKG_VERSION"), std::env::current_exe()?.display()));
    row("Node", match node::version().await {
        Some((v, true)) if node::own() => format!("{v}  {}  (dimroom's own)", folder(node::dir()?)),
        Some((v, true)) => v,
        _ => "none that is new enough: dimroom gets its own when it needs it".into(),
    });
    row("Captures", folder(home::captures_dir()?));
    row("Orders", folder(home::orders_dir()?));
    row("Fittings", folder(home::fittings_dir()?));
    row("Web worker", folder(home::worker_dir()?));
    if worker::installed()? {
        let b = worker::browser().await?;
        row("Chromium", if b.ok { b.version.unwrap_or_default() } else { format!("does not start: {}", b.error.unwrap_or_default()) });
        if let Some(dir) = b.browsers {
            row("", format!("{}  ({})", folder(dir.into()), if std::env::var_os("PLAYWRIGHT_BROWSERS_PATH").is_some() { "from PLAYWRIGHT_BROWSERS_PATH" } else { "Playwright's usual folder, shared with your other projects" }));
        }
    } else {
        row("", "not installed or out of date: run \"dimroom setup\"".into());
    }
    match Project::find(here) {
        Ok(p) => row("Project", format!("{}: {} flows, {} states  {}", p.config.name, p.flows.len(), p.flows.iter().map(|f| f.states.len()).sum::<usize>(), p.root.display())),
        Err(e) => row("Project", format!("{e:#}")),
    }
    Ok(())
}

/// Only ever removes folders that can be made again. Orders and fittings stay.
fn clean(all: bool) -> Result<()> {
    let mut dirs = vec![home::captures_dir()?];
    if all {
        dirs.extend([home::worker_dir()?, node::dir()?]);
    }
    for dir in dirs.into_iter().filter(|d| d.is_dir()) {
        let size = home::human(home::size_of(&dir));
        std::fs::remove_dir_all(&dir)?;
        println!("Deleted {size}  {}", dir.display());
    }
    Ok(())
}
