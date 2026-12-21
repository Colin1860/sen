//! Effects of each change: built on request, once per review, in the background.
//!
//! `POST /effects/build` starts building both versions (offline, or with `online` after
//! the user agreed to fetch dependencies once); `GET /effects/status` reports progress
//! and, when done, an overview of what is new; `GET /effects?change=` compares one change.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::extract::{Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use jiro::{Effect, Order};
use serde::{Deserialize, Serialize};

use super::error::{ApiError, ApiResult};
use super::{App, Current, Rev};
use crate::effects::{self, Built, ChangeEffects, Outcome, Status};

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/effects/build", post(build))
        .route("/effects/status", get(status))
        .route("/effects", get(change))
}

/// Where the effects of a review are.
#[derive(Default)]
pub enum Job {
    #[default]
    Idle,
    Running(Vec<String>),
    NeedsNetwork(String),
    Failed(String),
    Done(Arc<Versions>),
}

pub struct Versions {
    base: Vec<Built>,
    head: Vec<Built>,
}

#[derive(Deserialize)]
struct BuildIn {
    #[serde(default)]
    online: bool,
}

/// Changed Rust files of one side.
fn rust_paths(cur: &Current, rev: Rev) -> Vec<PathBuf> {
    let mut paths = BTreeSet::new();
    for c in cur.changes.values() {
        let regions = if rev == Rev::Base { &c.before } else { &c.after };
        for r in regions {
            if r.path.extension().is_some_and(|e| e == "rs") {
                paths.insert(r.path.clone());
            }
        }
    }
    paths.into_iter().collect()
}

async fn build(State(app): State<Arc<App>>, Json(input): Json<BuildIn>) -> ApiResult<Json<StatusOut>> {
    let cur = app.current()?;
    {
        let mut job = lock(&cur.effects)?;
        if matches!(*job, Job::Running(_)) {
            return Err(ApiError::bad("already building"));
        }
        *job = Job::Running(Vec::new());
    }
    let cache = app.cache.clone();
    let worker = cur.clone();
    std::thread::spawn(move || {
        let cur = worker;
        effects::prune(&cache);
        let step = |s: String| {
            if let Ok(mut job) = cur.effects.lock()
                && let Job::Running(steps) = &mut *job
            {
                steps.push(s);
            }
        };
        let mut sides = Vec::new();
        let mut end = None;
        for rev in [Rev::Base, Rev::Head] {
            let paths = rust_paths(&cur, rev);
            if paths.is_empty() {
                sides.push(Vec::new());
                continue;
            }
            match effects::build(&cur.repo, cur.commit(rev), &paths, &cache, input.online, &step) {
                Ok(Outcome::Done(built)) => sides.push(built),
                Ok(Outcome::NeedsNetwork(msg)) => {
                    end = Some(Job::NeedsNetwork(msg));
                    break;
                }
                Err(e) => {
                    end = Some(Job::Failed(format!("{e:#}")));
                    break;
                }
            }
        }
        let end = end.unwrap_or_else(|| {
            let head = sides.pop().unwrap_or_default();
            let base = sides.pop().unwrap_or_default();
            Job::Done(Arc::new(Versions { base, head }))
        });
        if let Ok(mut job) = cur.effects.lock() {
            *job = end;
        }
    });
    status(State(app)).await
}

fn lock(m: &Mutex<Job>) -> ApiResult<std::sync::MutexGuard<'_, Job>> {
    m.lock().map_err(|_| ApiError::Internal(eyre::eyre!("effects lock poisoned")))
}

#[derive(Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum StatusOut {
    /// Not built yet. `rust`: whether any changed file is Rust.
    Idle {
        rust: bool,
    },
    Running {
        steps: Vec<String>,
    },
    NeedsNetwork {
        message: String,
    },
    Failed {
        message: String,
    },
    Done {
        overview: Overview,
    },
}

/// What is new across the whole review.
#[derive(Serialize, Default)]
struct Overview {
    /// Each change that does something different, once.
    changes: Vec<Changed>,
    /// Lock pairs taken in both orders after the change, and not before.
    conflicts: Vec<(Order, Order)>,
    /// How many changes had code to compare, and how many had none compiled.
    compared: usize,
    not_compiled: usize,
    /// What was built: "base: fx (library)".
    built: Vec<String>,
}

/// What one change does differently.
#[derive(Serialize)]
struct Changed {
    change: String,
    /// Effects it did not have before.
    new: Vec<Effect>,
    /// Effects it no longer has.
    gone: Vec<Effect>,
    /// Critical sections whose contents changed, or that are new or gone.
    critical: Vec<Critical>,
}

#[derive(Serialize)]
struct Critical {
    lock: String,
    status: Status,
    added: Vec<Effect>,
    removed: Vec<Effect>,
}

async fn status(State(app): State<Arc<App>>) -> ApiResult<Json<StatusOut>> {
    let cur = app.current()?;
    let job = lock(&cur.effects)?;
    let out = match &*job {
        Job::Idle => {
            StatusOut::Idle { rust: !rust_paths(&cur, Rev::Base).is_empty() || !rust_paths(&cur, Rev::Head).is_empty() }
        }
        Job::Running(steps) => StatusOut::Running { steps: steps.clone() },
        Job::NeedsNetwork(m) => StatusOut::NeedsNetwork { message: m.clone() },
        Job::Failed(m) => StatusOut::Failed { message: m.clone() },
        Job::Done(v) => StatusOut::Done { overview: overview(&cur, v) },
    };
    Ok(Json(out))
}

fn overview(cur: &Current, v: &Versions) -> Overview {
    let mut o = Overview::default();
    let mut ids: Vec<&String> = cur.changes.keys().collect();
    ids.sort();
    for id in ids {
        let c = &cur.changes[id];
        if !c.before.iter().chain(&c.after).any(|r| r.path.extension().is_some_and(|e| e == "rs")) {
            continue;
        }
        let e = effects::compare(c, &v.base, &v.head);
        if e.compiled.iter().flatten().any(|c| *c) {
            o.compared += 1;
        } else {
            o.not_compiled += 1;
            continue;
        }
        let pick =
            |s: Status| -> Vec<Effect> { e.rows.iter().filter(|r| r.status == s).map(|r| r.effect.clone()).collect() };
        let critical: Vec<Critical> = e
            .held
            .iter()
            .filter(|h| !h.added.is_empty() || !h.removed.is_empty())
            .map(|h| Critical {
                lock: h.lock.clone(),
                status: h.status,
                added: h.added.clone(),
                removed: h.removed.clone(),
            })
            .collect();
        let changed = Changed { change: id.clone(), new: pick(Status::New), gone: pick(Status::Gone), critical };
        if !changed.new.is_empty() || !changed.gone.is_empty() || !changed.critical.is_empty() {
            o.changes.push(changed);
        }
    }
    for (side, b) in [("before", &v.base), ("after", &v.head)] {
        o.built.extend(b.iter().map(|b| format!("{side}: {} ({})", b.package, b.target)));
    }
    let order = |b: &[Built]| -> Vec<Order> { b.iter().flat_map(|b| b.analysis.order()).collect() };
    let pair = |(a, b): &(Order, Order)| (a.first.clone(), a.second.clone(), b.first.clone(), b.second.clone());
    let before: BTreeSet<_> = jiro::held::conflicts(&order(&v.base)).iter().map(pair).collect();
    o.conflicts = jiro::held::conflicts(&order(&v.head)).into_iter().filter(|c| !before.contains(&pair(c))).collect();
    o
}

#[derive(Deserialize)]
struct ChangeQuery {
    change: String,
}

/// One change before and after; none until both versions are built.
async fn change(State(app): State<Arc<App>>, Query(q): Query<ChangeQuery>) -> ApiResult<Json<Option<ChangeEffects>>> {
    let cur = app.current()?;
    let c = cur.changes.get(&q.change).ok_or_else(|| ApiError::not_found("no such change in this review"))?;
    let job = lock(&cur.effects)?;
    let Job::Done(v) = &*job else { return Ok(Json(None)) };
    Ok(Json(Some(effects::compare(c, &v.base, &v.head))))
}
