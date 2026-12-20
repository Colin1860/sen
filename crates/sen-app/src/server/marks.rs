//! Read marks on the changes of the review on screen.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use super::error::{ApiError, ApiResult};
use super::{App, blocking};

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new().route("/marks", get(list).post(set))
}

#[derive(Serialize)]
struct Marks {
    /// Whether marks are kept across runs.
    saved: bool,
    /// Read changes of this version.
    read: Vec<String>,
}

async fn list(State(app): State<Arc<App>>) -> ApiResult<Json<Marks>> {
    let cur = app.current()?;
    let marks = blocking(move || {
        let Some(review) = cur.review else { return Ok(Marks { saved: false, read: Vec::new() }) };
        let read = app.store()?.marks(review)?.into_iter().filter(|id| cur.changes.contains_key(id)).collect();
        Ok(Marks { saved: true, read })
    })
    .await?;
    Ok(Json(marks))
}

#[derive(Deserialize)]
struct MarkRequest {
    id: String,
    read: bool,
}

async fn set(State(app): State<Arc<App>>, Json(req): Json<MarkRequest>) -> ApiResult<StatusCode> {
    let cur = app.current()?;
    if !cur.changes.contains_key(&req.id) {
        return Err(ApiError::bad("no such change in this review"));
    }
    blocking(move || {
        // Unsaved review: the mark lives in the page only.
        let Some(review) = cur.review else { return Ok(()) };
        let store = app.store()?;
        store.set_mark(review, &req.id, req.read)?;
        let read = store.marks(review)?.iter().filter(|id| cur.changes.contains_key(*id)).count();
        Ok(store.set_progress(review, read)?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
