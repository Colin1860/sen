//! The dashboard: past reviews, opening one again, archiving, and checking for new commits.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use super::error::{ApiError, ApiResult};
use super::{App, Current, blocking};
use crate::session;

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/reviews", get(list))
        .route("/reviews/{id}/open", post(open))
        .route("/reviews/{id}/archive", post(archive))
        .route("/reviews/{id}", delete(remove))
        .route("/reviews/{id}/fresh", get(fresh))
}

#[derive(Serialize)]
struct ReviewList {
    /// Whether reviews are kept at all this run.
    saved: bool,
    /// The review open now.
    current: Option<i64>,
    reviews: Vec<ReviewItem>,
}

#[derive(Serialize)]
struct ReviewItem {
    id: i64,
    kind: &'static str,
    title: String,
    repo: String,
    url: Option<String>,
    head: String,
    total: usize,
    read: usize,
    first_opened: i64,
    last_opened: i64,
    archived: bool,
    open_notes: usize,
}

async fn list(State(app): State<Arc<App>>) -> ApiResult<Json<ReviewList>> {
    let current = app.current().ok().and_then(|c| c.review);
    let list = blocking(move || {
        if app.store.is_none() {
            return Ok(ReviewList { saved: false, current, reviews: Vec::new() });
        }
        let reviews = app
            .store()?
            .reviews()?
            .into_iter()
            .map(|r| ReviewItem {
                id: r.id,
                kind: r.kind.as_str(),
                title: r.title,
                repo: r.repo,
                url: r.url,
                head: r.head,
                total: r.total,
                read: r.read,
                first_opened: r.first_opened,
                last_opened: r.last_opened,
                archived: r.archived,
                open_notes: r.open_notes,
            })
            .collect();
        Ok(ReviewList { saved: true, current, reviews })
    })
    .await?;
    Ok(Json(list))
}

fn stored(app: &App, id: i64) -> ApiResult<sen_store::Review> {
    app.store()?.review(id)?.ok_or_else(|| ApiError::not_found(format!("no review {id}")))
}

/// Opens a stored review again, at its latest version, and makes it the current one.
async fn open(State(app): State<Arc<App>>, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    blocking(move || {
        let row = stored(&app, id)?;
        let (repo_path, target) = session::target_of(&row)?;
        let repo = session::open_repo(&repo_path)?;
        // The analysis can take a while; the store is not locked meanwhile.
        let report = session::analyze(&repo, &target, &app.opts)?;
        let review = session::remember(&*app.store()?, &repo, &target, &report)?;
        Ok(app.set_current(Current::new(repo, &report, Some(review))?)?)
    })
    .await
    .map_err(ApiError::unprocessable)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ArchiveRequest {
    archived: bool,
}

async fn archive(
    State(app): State<Arc<App>>,
    Path(id): Path<i64>,
    Json(req): Json<ArchiveRequest>,
) -> ApiResult<StatusCode> {
    blocking(move || Ok(app.store()?.set_archived(id, req.archived)?)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes an archived review, with its marks and notes. If it is the one open now, it is
/// closed first.
async fn remove(State(app): State<Arc<App>>, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let deleted = blocking(move || {
        let store = app.store()?;
        let open = app.current().ok().and_then(|c| c.review) == Some(id);
        let archived = store.review(id)?.is_some_and(|r| r.archived);
        if !archived {
            return Ok(false);
        }
        if open {
            app.clear_current()?;
        }
        Ok(store.delete_review(id)?)
    })
    .await?;
    if !deleted {
        return Err(ApiError::bad("only archived reviews can be deleted"));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
struct Fresh {
    /// The head commit the review would have if opened now.
    head: String,
    /// Whether that differs from the version last opened.
    changed: bool,
}

/// Whether a stored review has new commits. Asks GitLab (read-only) for an MR, the local
/// repository for a range. Only on request, never in the background.
async fn fresh(State(app): State<Arc<App>>, Path(id): Path<i64>) -> ApiResult<Json<Fresh>> {
    let f = blocking(move || {
        let row = stored(&app, id)?;
        let head = session::head_now(&row)?;
        Ok(Fresh { changed: head != row.head, head })
    })
    .await
    .map_err(ApiError::unprocessable)?;
    Ok(Json(f))
}
