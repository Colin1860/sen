//! The review on screen: its report, both versions' files, search, and your checkout.

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use super::error::{ApiError, ApiResult};
use super::{App, Rev, blocking, repo_relative};

/// Most results a search returns.
const SEARCH_LIMIT: usize = 500;

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/report", get(report))
        .route("/file", get(file))
        .route("/files", get(files))
        .route("/search", get(search))
        .route("/checkout", get(checkout))
}

async fn report(State(app): State<Arc<App>>) -> ApiResult<Response> {
    let cur = app.current()?;
    Ok(([(header::CONTENT_TYPE, "application/json")], cur.report.clone()).into_response())
}

#[derive(Deserialize)]
struct FileQuery {
    rev: Rev,
    path: PathBuf,
}

/// A file's text at one version; 415 for a binary file.
async fn file(State(app): State<Arc<App>>, Query(q): Query<FileQuery>) -> ApiResult<Response> {
    repo_relative(&q.path)?;
    let cur = app.current()?;
    let bytes = blocking(move || Ok(cur.repo.file_at(cur.commit(q.rev), &q.path)?))
        .await?
        .ok_or_else(|| ApiError::not_found("no such file at that commit"))?;
    match String::from_utf8(bytes) {
        Ok(text) if !text.contains('\0') => {
            Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], text).into_response())
        }
        _ => Ok((axum::http::StatusCode::UNSUPPORTED_MEDIA_TYPE, "binary file").into_response()),
    }
}

#[derive(Deserialize)]
struct RevQuery {
    rev: Rev,
}

async fn files(State(app): State<Arc<App>>, Query(q): Query<RevQuery>) -> ApiResult<Json<Vec<String>>> {
    let cur = app.current()?;
    let paths = blocking(move || Ok(cur.repo.files_at(cur.commit(q.rev))?)).await?;
    Ok(Json(paths.iter().map(|p| p.to_string_lossy().into_owned()).collect()))
}

#[derive(Deserialize)]
struct SearchQuery {
    rev: Rev,
    q: String,
}

#[derive(Serialize)]
struct SearchResult {
    hits: Vec<Hit>,
    truncated: bool,
}

#[derive(Serialize)]
struct Hit {
    path: String,
    line: usize,
    text: String,
}

async fn search(State(app): State<Arc<App>>, Query(q): Query<SearchQuery>) -> ApiResult<Json<SearchResult>> {
    if q.q.is_empty() || q.q.len() > 200 {
        return Err(ApiError::bad("search text must be 1 to 200 bytes"));
    }
    let cur = app.current()?;
    let g = blocking(move || Ok(cur.repo.grep_at(cur.commit(q.rev), &q.q, SEARCH_LIMIT)?)).await?;
    Ok(Json(SearchResult {
        truncated: g.truncated,
        hits: g
            .hits
            .into_iter()
            .map(|h| Hit { path: h.path.to_string_lossy().into_owned(), line: h.line, text: h.text })
            .collect(),
    }))
}

#[derive(Serialize)]
struct Checkout {
    /// The commit your checkout is at.
    head: Option<String>,
    /// Whether that is the commit under review, so that line numbers match.
    at_review_head: bool,
    /// Tracked files with uncommitted changes.
    uncommitted: Vec<String>,
}

async fn checkout(State(app): State<Arc<App>>) -> ApiResult<Json<Checkout>> {
    let cur = app.current()?;
    let c = blocking(move || {
        let head = cur.repo.checkout_head()?;
        let uncommitted = cur.repo.uncommitted()?.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        Ok(Checkout { at_review_head: head.as_deref() == Some(cur.head.as_str()), head, uncommitted })
    })
    .await?;
    Ok(Json(c))
}
