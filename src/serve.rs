//! The board: a page and a small JSON address, on this computer only.
use crate::project::Project;
use crate::store;
use anyhow::{Context, Result};
use axum::extract::{Path as UrlPath, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

type Root = Arc<PathBuf>;

/// Only answers to this computer's own names, so a web page elsewhere cannot read the board through a borrowed address.
async fn local_only(request: Request, next: Next) -> Response {
    let host = request.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or_default();
    let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
    if matches!(name, "localhost" | "127.0.0.1") { next.run(request).await } else { StatusCode::FORBIDDEN.into_response() }
}

async fn board(State(root): State<Root>) -> Response {
    // Read again each time, so edited flows and new captures appear without a restart.
    let answer = Project::open(&root).and_then(|p| {
        let captures = p.captures()?;
        Ok(serde_json::json!({ "config": public(&p), "flows": p.flows, "capture": store::load(&captures) }))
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

async fn shot(State(root): State<Root>, UrlPath(file): UrlPath<String>) -> Response {
    let path = Path::new(&file);
    if !path.components().all(|c| matches!(c, Component::Normal(_))) || path.extension().is_none_or(|x| x != "webp") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(captures) = Project::open(&root).and_then(|p| p.captures()) else { return StatusCode::NOT_FOUND.into_response() };
    match tokio::fs::read(captures.join(path)).await {
        // Each run has its own address, so a picture never changes.
        Ok(bytes) => ([(header::CONTENT_TYPE, "image/webp"), (header::CACHE_CONTROL, "private, max-age=31536000, immutable")], bytes).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

pub fn router(root: PathBuf) -> Router {
    Router::new()
        .route("/", get(|| async { Html(include_str!("../board/index.html")) }))
        .route("/api/board", get(board))
        .route("/shots/{*file}", get(shot))
        .layer(middleware::from_fn(local_only))
        .with_state(Arc::new(root))
}

pub async fn run(project: &Project, port: u16) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.with_context(|| format!("port {port} is not free. Choose another with --port"))?;
    println!("{} is on the board at http://localhost:{port}  (Ctrl+C stops it)", project.config.name);
    axum::serve(listener, router(project.root.clone())).with_graceful_shutdown(async { let _ = tokio::signal::ctrl_c().await; }).await?;
    Ok(())
}
