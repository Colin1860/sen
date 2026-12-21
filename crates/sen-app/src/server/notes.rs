//! Your notes on the review on screen, each placed on the version shown (see `crate::notes`).

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Json, Router};
use sen_store::{Anchor, NoteState, Side};
use serde::{Deserialize, Serialize};

use super::error::{ApiError, ApiResult};
use super::{App, Current, Rev, blocking, repo_relative};
use crate::notes::{AtCommit, Placement, innermost, place};

/// Longest note sen keeps.
const NOTE_LIMIT: usize = 20_000;

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new().route("/notes", get(list).post(add)).route("/notes/{id}", put(change).delete(delete))
}

impl Current {
    fn side_commit(&self, side: Side) -> &sen_repo::Oid {
        self.commit(match side {
            Side::Before => Rev::Base,
            Side::After => Rev::Head,
        })
    }

    /// The review's id in the store; notes need one.
    fn saved(&self) -> ApiResult<i64> {
        self.review.ok_or_else(|| ApiError::bad("this review is not saved, so notes cannot be kept"))
    }
}

#[derive(Serialize)]
struct NoteList {
    /// Whether notes can be kept this run (the review is in the store).
    saved: bool,
    notes: Vec<NoteItem>,
}

#[derive(Serialize)]
struct NoteItem {
    id: i64,
    body: String,
    state: &'static str,
    created: i64,
    updated: i64,
    anchor: Option<AnchorItem>,
    /// Where the note is on the version on screen; `None` for a note on the whole review.
    place: Option<Placement>,
}

#[derive(Serialize)]
struct AnchorItem {
    side: &'static str,
    path: String,
    start: usize,
    end: usize,
    text: String,
    item: Option<String>,
    kind: Option<String>,
    parent: Option<String>,
}

impl From<Anchor> for AnchorItem {
    fn from(a: Anchor) -> Self {
        AnchorItem {
            side: a.side.as_str(),
            path: a.path,
            start: a.start,
            end: a.end,
            text: a.text,
            item: a.item,
            kind: a.kind,
            parent: a.parent,
        }
    }
}

async fn list(State(app): State<Arc<App>>) -> ApiResult<Json<NoteList>> {
    let cur = app.current()?;
    let list = blocking(move || {
        let Some(review) = cur.review else { return Ok(NoteList { saved: false, notes: Vec::new() }) };
        let backend = app.opts.backend.as_deref();
        let notes = app
            .store()?
            .notes(review)?
            .into_iter()
            .map(|n| NoteItem {
                place: n
                    .anchor
                    .as_ref()
                    .map(|a| place(a, &AtCommit { repo: &cur.repo, commit: cur.side_commit(a.side), backend })),
                id: n.id,
                body: n.body,
                state: n.state.as_str(),
                created: n.created,
                updated: n.updated,
                anchor: n.anchor.map(AnchorItem::from),
            })
            .collect();
        Ok(NoteList { saved: true, notes })
    })
    .await?;
    Ok(Json(list))
}

#[derive(Deserialize)]
struct NewNote {
    body: String,
    /// Lines on one side of the review; none for a note on the whole review.
    at: Option<NoteLines>,
}

#[derive(Deserialize)]
struct NoteLines {
    side: Rev,
    path: PathBuf,
    start: usize,
    end: usize,
}

#[derive(Serialize)]
struct Created {
    id: i64,
}

fn check_body(body: &str) -> ApiResult<()> {
    if body.trim().is_empty() || body.len() > NOTE_LIMIT {
        return Err(ApiError::bad(format!("a note needs text, at most {NOTE_LIMIT} bytes")));
    }
    Ok(())
}

/// Where a new note goes: the lines' text and the innermost item around them, at the
/// version on screen.
fn anchor(app: &App, cur: &Current, at: NoteLines) -> ApiResult<Anchor> {
    let commit = cur.commit(at.side);
    let text = cur.repo.file_at(commit, &at.path)?.and_then(|b| String::from_utf8(b).ok());
    let text = text.filter(|t| !t.contains('\0')).ok_or_else(|| ApiError::bad("no such text file"))?;
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    if at.end > lines.len() {
        return Err(ApiError::bad("bad lines"));
    }
    let path = at.path.to_string_lossy().into_owned();
    let items = app.opts.backend.as_ref().map(|b| b.items(&path, &text)).unwrap_or_default();
    let item = innermost(&items, at.start, at.end).cloned();
    Ok(Anchor {
        commit: commit.clone(),
        side: match at.side {
            Rev::Base => Side::Before,
            Rev::Head => Side::After,
        },
        path,
        start: at.start,
        end: at.end,
        text: lines[at.start - 1..at.end].concat(),
        item: item.as_ref().map(|i| i.name.clone()),
        kind: item.as_ref().map(|i| i.kind.clone()),
        parent: item.and_then(|i| i.parent),
    })
}

async fn add(State(app): State<Arc<App>>, Json(req): Json<NewNote>) -> ApiResult<Json<Created>> {
    check_body(&req.body)?;
    if let Some(at) = &req.at {
        repo_relative(&at.path)?;
        if at.start == 0 || at.end < at.start {
            return Err(ApiError::bad("bad lines"));
        }
    }
    let cur = app.current()?;
    let id = blocking(move || {
        let review = cur.saved()?;
        let anchor = req.at.map(|at| anchor(&app, &cur, at)).transpose()?;
        Ok(app.store()?.add_note(review, req.body.trim_end(), anchor.as_ref())?)
    })
    .await?;
    Ok(Json(Created { id }))
}

#[derive(Deserialize)]
struct NoteChange {
    body: Option<String>,
    state: Option<String>,
}

async fn change(
    State(app): State<Arc<App>>,
    Path(id): Path<i64>,
    Json(req): Json<NoteChange>,
) -> ApiResult<StatusCode> {
    if let Some(body) = &req.body {
        check_body(body)?;
    }
    let state: Option<NoteState> =
        req.state.as_deref().map(str::parse).transpose().map_err(|_| ApiError::bad("a note is open or done"))?;
    let cur = app.current()?;
    let found = blocking(move || {
        let review = cur.saved()?;
        Ok(app.store()?.update_note(review, id, req.body.as_deref().map(str::trim_end), state)?)
    })
    .await?;
    if !found {
        return Err(ApiError::not_found("no such note in this review"));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn delete(State(app): State<Arc<App>>, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let cur = app.current()?;
    let found = blocking(move || Ok(app.store()?.delete_note(cur.saved()?, id)?)).await?;
    if !found {
        return Err(ApiError::not_found("no such note in this review"));
    }
    Ok(StatusCode::NO_CONTENT)
}
