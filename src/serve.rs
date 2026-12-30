//! The board: a page and a small JSON address, on this computer only.
use crate::project::Project;
use crate::fit::Room;
use crate::orders::{Desk, Swap, Target};
use crate::store;
use anyhow::{Context, Result};
use axum::extract::{DefaultBodyLimit, Path as UrlPath, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Everything the board says, in each of its languages.
const WORDS: &str = include_str!("../board/words.json");

const MANIFEST: &str = r##"{ "name": "dimroom", "short_name": "dimroom", "start_url": "/", "display": "standalone", "background_color": "#1c1c1c", "theme_color": "#272727", "icons": [{ "src": "/icon.png", "sizes": "512x512", "type": "image/png" }, { "src": "/icon.svg", "sizes": "any", "type": "image/svg+xml" }] }"##;

type Root = Arc<PathBuf>;

/// Only answers to this computer's own names, so a web page elsewhere cannot read the board through a borrowed address.
async fn local_only(request: Request, next: Next) -> Response {
    let host = request.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or_default();
    let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
    // A browser names the page that sends a change. Only the board itself may.
    let own = request.headers().get(header::ORIGIN).is_none_or(|o| o.to_str().is_ok_and(|o| o == format!("http://{host}")));
    if matches!(name, "localhost" | "127.0.0.1") && own { next.run(request).await } else { StatusCode::FORBIDDEN.into_response() }
}

async fn board(State(root): State<Root>) -> Response {
    // Read again each time, so edited flows and new captures appear without a restart.
    let answer = Project::open(&root).and_then(|p| {
        let captures = p.captures()?;
        let desk = Desk::open(&p)?;
        Ok(serde_json::json!({ "config": public(&p), "root": p.root, "start": crate::start::command(), "flows": p.flows, "capture": store::load(&captures), "orders": desk.list()?, "fittings": Room::open(&p)?.list()?, "sessions": desk.sessions() }))
    });
    match answer {
        Ok(json) => ([(header::CACHE_CONTROL, "no-store")], Json(json)).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response(),
    }
}

/// The settings the page needs. Session commands stay out of it.
fn public(p: &Project) -> serde_json::Value {
    let variants: Vec<_> = p.config.variants.iter().map(|v| serde_json::json!({ "id": v.id, "name": v.name })).collect();
    serde_json::json!({ "name": p.config.name, "baseUrl": p.config.base_url, "sizes": p.config.sizes, "variants": variants })
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
enum Act {
    Add { target: Target, text: String, picture: Option<String> },
    Map { text: String, session: Option<String>, #[serde(default)] tidy: bool, language: Option<String> },
    Edit { id: u32, text: String },
    Send { id: u32, session: Option<String> },
    Accept { id: u32 },
    Redo { id: u32, text: String },
    /// `text` is how the board says it, in the owner's language.
    Undo { id: u32, text: Option<String> },
    Delete { id: u32 },
}

async fn act(State(root): State<Root>, Json(act): Json<Act>) -> Response {
    let work = || -> Result<Option<u32>> {
        let desk = Desk::open(&Project::open(&root)?)?;
        match act {
            Act::Add { target, text, picture } => {
                use base64::Engine;
                let bytes = picture.map(|p| base64::engine::general_purpose::STANDARD.decode(p)).transpose()?;
                return Ok(Some(desk.add(target, &text, bytes.as_deref())?));
            }
            Act::Map { text, session, tidy, language } => return Ok(Some(desk.map(&text, session, tidy, language)?)),
            Act::Edit { id, text } => desk.edit(id, &text)?,
            Act::Send { id, session } => desk.send(id, session)?,
            Act::Accept { id } => desk.accept(id)?,
            Act::Redo { id, text } => desk.redo(id, &text)?,
            Act::Undo { id, text } => desk.undo(id, text.as_deref())?,
            Act::Delete { id } => desk.delete(id)?,
        }
        Ok(None)
    };
    match work() {
        Ok(id) => Json(serde_json::json!({ "id": id })).into_response(),
        Err(e) => (StatusCode::CONFLICT, format!("{e:#}")).into_response(),
    }
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
enum Try {
    /// Freezes screens, as `flow/state/variant/size`.
    Make { screens: Vec<String> },
    Keep { id: u32, parent: Option<u32>, colours: BTreeMap<String, String> },
    Delete { id: u32 },
    /// `pages` are the frozen screens as the board coloured them, by key.
    Wear { id: u32, look: u32, text: String, session: Option<String>, swaps: Vec<Swap>, pages: BTreeMap<String, String> },
}

async fn fitting(State(root): State<Root>, Json(what): Json<Try>) -> Response {
    let work = async {
        let project = Project::open(&root)?;
        let room = Room::open(&project)?;
        Ok::<_, anyhow::Error>(Some(match what {
            Try::Make { screens } => room.make(&project, screens).await?,
            Try::Keep { id, parent, colours } => room.keep(id, parent, colours)?,
            Try::Wear { id, look, text, session, swaps, pages } => room.wear(&project, id, look, &text, session, swaps, pages).await?,
            Try::Delete { id } => {
                room.delete(id)?;
                return Ok(None);
            }
        }))
    };
    match work.await {
        Ok(id) => Json(serde_json::json!({ "id": id })).into_response(),
        Err(e) => (StatusCode::CONFLICT, format!("{e:#}")).into_response(),
    }
}

/// A frozen page goes out as plain text. It comes from the app, and must never run at the board's own address, where it could give orders.
async fn frozen(State(root): State<Root>, UrlPath((id, file)): UrlPath<(u32, String)>) -> Response {
    let Ok(room) = Project::open(&root).and_then(|p| Room::open(&p)) else { return StatusCode::NOT_FOUND.into_response() };
    if !file.ends_with(".html") {
        return picture(&room.folder(id), &file).await;
    }
    if file.contains('/') || file.contains('\\') || file.starts_with('.') {
        return StatusCode::NOT_FOUND.into_response();
    }
    match tokio::fs::read(room.folder(id).join(file)).await {
        Ok(bytes) => ([(header::CONTENT_TYPE, "text/plain; charset=utf-8"), (header::X_CONTENT_TYPE_OPTIONS, "nosniff"), (header::CONTENT_SECURITY_POLICY, "sandbox; default-src 'none'"), (header::CACHE_CONTROL, "no-store")], bytes).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn wanted(State(root): State<Root>, UrlPath((id, file)): UrlPath<(u32, String)>) -> Response {
    match Project::open(&root).and_then(|p| Desk::open(&p)) {
        Ok(desk) => picture(&desk.wanted(id), &file).await,
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn before(State(root): State<Root>, UrlPath((id, file)): UrlPath<(u32, String)>) -> Response {
    match Project::open(&root).and_then(|p| Desk::open(&p)) {
        Ok(desk) => picture(&desk.before(id), &file).await,
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn shot(State(root): State<Root>, UrlPath(file): UrlPath<String>) -> Response {
    match Project::open(&root).and_then(|p| p.captures()) {
        Ok(captures) => picture(&captures, &file).await,
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// A picture, or the list of what is in it.
async fn picture(dir: &Path, file: &str) -> Response {
    let path = Path::new(file);
    let kind = match path.extension().and_then(|x| x.to_str()) {
        Some("webp") => "image/webp",
        Some("json") => "application/json",
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    if !path.components().all(|c| matches!(c, Component::Normal(_))) {
        return StatusCode::NOT_FOUND.into_response();
    }
    match tokio::fs::read(dir.join(path)).await {
        // Each run has its own address, so a picture never changes.
        Ok(bytes) => ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, "private, max-age=31536000, immutable")], bytes).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Where this app's board is, or can be: the port, and whether it is there already.
/// Each app has a board of its own, so another app's board means trying the next port.
pub async fn find(root: &Path, first: u16) -> Option<(u16, bool)> {
    if first == 0 {
        return Some((0, false));
    }
    let mut free = None;
    for port in first..=first.saturating_add(19) {
        let Ok(stream) = tokio::net::TcpStream::connect(("127.0.0.1", port)).await else {
            free = free.or(Some((port, false)));
            continue;
        };
        if tokio::time::timeout(Duration::from_millis(400), whose(stream, port)).await.is_ok_and(|r| r.is_ok_and(|r| Path::new(&r) == root)) {
            return Some((port, true));
        }
    }
    free
}

async fn whose(mut stream: tokio::net::TcpStream, port: u16) -> std::io::Result<String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    stream.write_all(format!("GET /api/root HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n").as_bytes()).await?;
    let mut answer = Vec::new();
    stream.take(16 << 10).read_to_end(&mut answer).await?;
    let text = String::from_utf8_lossy(&answer);
    Ok(text.split_once("\r\n\r\n").filter(|(head, _)| head.starts_with("HTTP/1.1 200")).map(|(_, body)| body.to_string()).unwrap_or_default())
}

pub fn router(root: PathBuf) -> Router {
    Router::new()
        .route("/", get(|| async { Html(include_str!("../board/index.html")) }))
        .route("/words.json", get(|| async { ([(header::CONTENT_TYPE, "application/json"), (header::CACHE_CONTROL, "no-store")], WORDS) }))
        // With these a browser can install the board as an app, with a window and a Dock icon of its own.
        .route("/manifest.json", get(|| async { ([(header::CONTENT_TYPE, "application/manifest+json")], MANIFEST) }))
        .route("/icon.svg", get(|| async { ([(header::CONTENT_TYPE, "image/svg+xml")], include_str!("../assets/app-icon.svg")) }))
        .route("/icon.png", get(|| async { ([(header::CONTENT_TYPE, "image/png")], include_bytes!("../assets/app-icon.png").as_slice()) }))
        .route("/api/board", get(board))
        .route("/api/root", get(|State(root): State<Root>| async move { root.display().to_string() }))
        .route("/api/orders", post(act).layer(DefaultBodyLimit::max(32 << 20)))
        .route("/look.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript"), (header::CACHE_CONTROL, "no-store")], include_str!("../board/look.js")) }))
        .route("/api/fittings", post(fitting).layer(DefaultBodyLimit::max(128 << 20)))
        .route("/fitting/{id}/{file}", get(frozen))
        .route("/wanted/{id}/{file}", get(wanted))
        .route("/shots/{*file}", get(shot))
        .route("/before/{id}/{*file}", get(before))
        .layer(middleware::from_fn(local_only))
        .with_state(Arc::new(root))
}

/// Shows the board until the program ends.
pub async fn on(listener: tokio::net::TcpListener, root: PathBuf) -> Result<()> {
    Ok(axum::serve(listener, router(root)).await?)
}

pub async fn run(project: &Project, port: u16) -> Result<()> {
    let port = match find(&project.root, port).await.context("no free port. Choose another with --port")? {
        (port, true) => {
            println!("{} is already on the board at http://localhost:{port}", project.config.name);
            return Ok(());
        }
        (port, false) => port,
    };
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.with_context(|| format!("port {port} is not free. Choose another with --port"))?;
    let port = listener.local_addr()?.port();
    println!("{} is on the board at http://localhost:{port}  (Ctrl+C stops it)", project.config.name);
    axum::serve(listener, router(project.root.clone())).with_graceful_shutdown(async { let _ = tokio::signal::ctrl_c().await; }).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    /// A language that lacks a sentence, or a number inside one, would only show it to the people who read that language.
    #[test]
    fn every_language_says_everything() {
        let all: BTreeMap<String, BTreeMap<String, String>> = serde_json::from_str(super::WORDS).unwrap();
        assert_eq!(all.keys().collect::<Vec<_>>(), ["en", "yue", "zh"]);
        let blanks = |s: &str| s.split('{').skip(1).filter_map(|p| Some(p.split_once('}')?.0.to_string())).collect::<BTreeSet<_>>();
        for (language, words) in &all {
            assert_eq!(words.keys().collect::<Vec<_>>(), all["en"].keys().collect::<Vec<_>>(), "{language}");
            for (key, text) in words {
                assert!(!text.trim().is_empty() && blanks(text) == blanks(&all["en"][key]), "{language} {key}: {text}");
            }
        }
        // Every sentence the page asks for is there.
        let page = concat!(include_str!("../board/index.html"), include_str!("../board/look.js"));
        for start in ["t(\"", "data-t=\"", "data-label=\"", "data-title=\"", "data-hint=\""] {
            for (at, _) in page.match_indices(start) {
                let before = page[..at].chars().last().unwrap_or(' ');
                if start == "t(\"" && (before.is_alphanumeric() || before == '.' || before == '_') {
                    continue;
                }
                let key = page[at + start.len()..].split('"').next().unwrap();
                assert!(key.ends_with('.') || all["en"].contains_key(key), "the page asks for \"{key}\"");
            }
        }
    }
}
