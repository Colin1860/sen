//! Callers, reach and churn of a change's item, and go to definition. Each version's index
//! is built the first time it is asked for and kept while the review is open.

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use sen_core::nav::{Answer, CodeIndex};
use serde::{Deserialize, Serialize};

use super::error::{ApiError, ApiResult};
use super::{App, Current, Rev, blocking, repo_relative};
use crate::impact::{self, Churn, Impact, ItemOut};

/// How far back churn looks.
const CHURN_DAYS: i64 = 183;
/// Most definitions a name search returns.
const BY_NAME_LIMIT: usize = 20;

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new().route("/impact", get(impact)).route("/churn", get(churn)).route("/definition", get(definition))
}

impl Current {
    fn change(&self, id: &str) -> ApiResult<&sen_core::Change> {
        self.changes.get(id).ok_or_else(|| ApiError::not_found("no such change in this review"))
    }
}

/// One version's index, built on first use. `None` when the backend cannot build one.
fn index(app: &App, cur: &Current, rev: Rev) -> ApiResult<Option<Arc<CodeIndex>>> {
    let Some(backend) = app.opts.backend.as_deref() else { return Ok(None) };
    let slot = &cur.indexes[rev as usize];
    let built = slot.get_or_init(|| {
        impact::index(&cur.repo, cur.commit(rev), backend, &app.cache)
            .map(|i| i.map(Arc::new))
            .map_err(|e| format!("{e:#}"))
    });
    built.clone().map_err(|e| ApiError::Internal(eyre::eyre!("building the index: {e}")))
}

#[derive(Deserialize)]
struct ChangeQuery {
    change: String,
}

#[derive(Serialize)]
struct ImpactOut {
    /// Whether this run can say anything: false without a backend that builds an index.
    available: bool,
    /// None for a change outside items, or an item neither version's index has.
    impact: Option<Impact>,
}

async fn impact(State(app): State<Arc<App>>, Query(q): Query<ChangeQuery>) -> ApiResult<Json<ImpactOut>> {
    let cur = app.current()?;
    cur.change(&q.change)?;
    blocking(move || {
        let change = cur.change(&q.change)?;
        let before = if change.before.is_empty() { None } else { index(&app, &cur, Rev::Base)? };
        let after = if change.after.is_empty() { None } else { index(&app, &cur, Rev::Head)? };
        let available = app.opts.backend.is_some() && (before.is_some() || after.is_some());
        let impact = impact::impact(change, before.as_deref(), after.as_deref());
        Ok(Json(ImpactOut { available, impact }))
    })
    .await
}

/// How often the change's item changed on the base version; none for an item the base
/// does not have.
async fn churn(State(app): State<Arc<App>>, Query(q): Query<ChangeQuery>) -> ApiResult<Json<Option<Churn>>> {
    let cur = app.current()?;
    cur.change(&q.change)?;
    blocking(move || {
        let change = cur.change(&q.change)?;
        let (Some(backend), Some(name), Some(kind), Some(region)) =
            (app.opts.backend.as_deref(), change.label.as_deref(), change.kind.as_deref(), change.before.first())
        else {
            return Ok(Json(None));
        };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(eyre::Report::from)?;
        let since = now.as_secs() as i64 - CHURN_DAYS * 86_400;
        let item = (name, kind, change.parent.as_deref());
        Ok(Json(Some(impact::churn(&cur.repo, &cur.base, &region.path, item, since, backend)?)))
    })
    .await
}

#[derive(Deserialize)]
struct DefinitionQuery {
    rev: Rev,
    path: PathBuf,
    /// 1-based.
    line: usize,
    /// The name under the cursor.
    name: String,
}

/// How sure the answer is.
#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Found {
    /// Resolved to exactly this.
    Exact,
    /// Resolved to one of these.
    OneOf,
    /// Not resolved; items with this name.
    ByName,
    /// Outside the repository.
    External,
    /// Not resolved, and no item has this name.
    Nothing,
}

#[derive(Serialize)]
struct DefinitionOut {
    found: Found,
    /// Why it was not resolved, when it was not.
    why: Option<String>,
    targets: Vec<ItemOut>,
    truncated: bool,
}

async fn definition(State(app): State<Arc<App>>, Query(q): Query<DefinitionQuery>) -> ApiResult<Json<DefinitionOut>> {
    repo_relative(&q.path)?;
    if q.name.is_empty() || q.name.len() > 200 {
        return Err(ApiError::bad("name must be 1 to 200 bytes"));
    }
    let cur = app.current()?;
    blocking(move || {
        let ix = index(&app, &cur, q.rev)?.ok_or_else(|| ApiError::not_found("no index for this run"))?;
        Ok(Json(resolve(&ix, &q.path.to_string_lossy(), q.line, &q.name)))
    })
    .await
}

fn resolve(ix: &CodeIndex, path: &str, line: usize, name: &str) -> DefinitionOut {
    let site = ix.sites.iter().find(|s| s.path == path && s.line == line && s.name == name);
    let by_name = |why: Option<String>| {
        let mut targets: Vec<ItemOut> = ix.items.iter().filter(|i| i.name == name).map(ItemOut::from).collect();
        let truncated = targets.len() > BY_NAME_LIMIT;
        targets.truncate(BY_NAME_LIMIT);
        let found = if targets.is_empty() { Found::Nothing } else { Found::ByName };
        DefinitionOut { found, why, targets, truncated }
    };
    let Some(site) = site else {
        // Not a reference sen knows, say a declaration's own name: search by name.
        return by_name(None);
    };
    match &site.answer {
        Answer::Defs { ids } => {
            let targets: Vec<ItemOut> = ids.iter().filter_map(|id| ix.item(id)).map(ItemOut::from).collect();
            let found = if targets.len() == 1 { Found::Exact } else { Found::OneOf };
            DefinitionOut { found, why: None, targets, truncated: false }
        }
        Answer::Value { path, name } => {
            let targets: Vec<ItemOut> =
                ix.items.iter().filter(|i| &i.path == path && &i.name == name).map(ItemOut::from).collect();
            if targets.is_empty() {
                by_name(None)
            } else {
                DefinitionOut { found: Found::Exact, why: None, targets, truncated: false }
            }
        }
        Answer::External => DefinitionOut { found: Found::External, why: None, targets: Vec::new(), truncated: false },
        Answer::Unknown { why } => by_name(Some(why.clone())),
    }
}

#[cfg(test)]
mod tests {
    use sen_core::nav::{IndexItem, Site};

    use super::*;

    fn item(id: &str, name: &str, path: &str) -> IndexItem {
        IndexItem {
            id: id.into(),
            name: name.into(),
            kind: "function".into(),
            parent: None,
            path: path.into(),
            start: 1,
            end: 2,
        }
    }

    fn site(line: usize, name: &str, answer: Answer) -> Site {
        Site { path: "a.rs".into(), line, at: 0, len: name.len(), name: name.into(), call: true, from: None, answer }
    }

    #[test]
    fn exact_by_name_and_external() {
        let ix = CodeIndex {
            items: vec![item("1", "f", "b.rs"), item("2", "go", "c.rs"), item("3", "go", "d.rs")],
            sites: vec![
                site(3, "f", Answer::Defs { ids: vec!["1".into()] }),
                site(4, "go", Answer::Unknown { why: "unknown receiver type".into() }),
                site(5, "len", Answer::External),
            ],
            ..Default::default()
        };
        let r = resolve(&ix, "a.rs", 3, "f");
        assert_eq!((r.found, r.targets[0].path.as_str()), (Found::Exact, "b.rs"));
        let r = resolve(&ix, "a.rs", 4, "go");
        assert_eq!((r.found, r.targets.len(), r.why.as_deref()), (Found::ByName, 2, Some("unknown receiver type")));
        assert_eq!(resolve(&ix, "a.rs", 5, "len").found, Found::External);
        assert_eq!(resolve(&ix, "a.rs", 9, "nope").found, Found::Nothing);
    }
}
