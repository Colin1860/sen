//! The local review page: an embedded, prebuilt frontend and a small JSON API.
//!
//! Local does not mean safe by default:
//! - bound to 127.0.0.1 only;
//! - every request must name this server in its `Host` header (no DNS rebinding);
//! - every API call must carry the per-run token, which the page gets from the URL fragment;
//! - all assets are embedded, nothing is loaded from elsewhere (enforced by the CSP);
//! - the API reads only the two commits under review, plus which commit your checkout is at
//!   and which of its files have uncommitted changes, and sen's own store of reviews;
//! - the one thing it starts is your editor on your checkout, without credentials in its
//!   environment. It never writes to the checkout.
//!
//! One module per part of the API; each adds its routes in `routes`.

mod editor;
mod effects;
mod error;
mod impact;
mod marks;
mod notes;
mod prefs;
mod review;
mod reviews;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, RwLock};

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use eyre::{Result, WrapErr as _};
use rust_embed::RustEmbed;
use sen_repo::{Oid, Repo};
use serde::Deserialize;

use crate::analysis::Report;
use crate::session::Options;
use error::{ApiError, ApiResult};

#[derive(RustEmbed)]
#[folder = "web/dist"]
struct Assets;

const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
    img-src 'self' data:; font-src 'self' data:; worker-src 'self' blob:; connect-src 'self'; \
    object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'";

struct App {
    token: String,
    hosts: [String; 2],
    store: Option<Mutex<sen_store::Store>>,
    opts: Options,
    /// sen's cache folder.
    cache: PathBuf,
    /// The review on screen; the dashboard can switch it.
    current: RwLock<Option<Arc<Current>>>,
}

/// One opened review.
pub struct Current {
    repo: Repo,
    base: Oid,
    head: Oid,
    report: String,
    /// The report's changes by id.
    changes: HashMap<String, sen_core::Change>,
    /// Its id in the store, if it is saved there.
    review: Option<i64>,
    /// Each version's index for callers and definitions, built the first time it is asked
    /// for: `[base, head]`. `Err` keeps a failure's message, so it is not retried each time.
    indexes: [OnceLock<Result<Option<Arc<sen_core::nav::CodeIndex>>, String>>; 2],
    /// Effects of both versions: built when the user asks, kept while the review is open.
    effects: Mutex<effects::Job>,
}

impl Current {
    pub fn new(repo: Repo, report: &Report, review: Option<i64>) -> Result<Current> {
        Ok(Current {
            repo,
            base: report.base.clone(),
            head: report.head.clone(),
            report: serde_json::to_string(report)?,
            changes: report.change_ids.iter().cloned().zip(report.changes.iter().cloned()).collect(),
            review,
            indexes: Default::default(),
            effects: Default::default(),
        })
    }

    fn commit(&self, rev: Rev) -> &Oid {
        match rev {
            Rev::Base => &self.base,
            Rev::Head => &self.head,
        }
    }
}

/// One of the two versions under review.
#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
enum Rev {
    Base,
    Head,
}

pub struct Startup {
    pub store: Option<sen_store::Store>,
    pub opts: Options,
    /// The review given on the command line; none opens the dashboard.
    pub first: Option<Current>,
}

impl App {
    /// The review on screen, or 404.
    fn current(&self) -> ApiResult<Arc<Current>> {
        self.current.read().ok().and_then(|c| c.clone()).ok_or_else(|| ApiError::NotFound("no review is open".into()))
    }

    /// Closes the review on screen; the page falls back to the dashboard.
    fn clear_current(&self) -> Result<()> {
        *self.current.write().map_err(|_| eyre::eyre!("lock poisoned"))? = None;
        Ok(())
    }

    fn set_current(&self, c: Current) -> Result<()> {
        *self.current.write().map_err(|_| eyre::eyre!("lock poisoned"))? = Some(Arc::new(c));
        Ok(())
    }

    fn store(&self) -> Result<MutexGuard<'_, sen_store::Store>> {
        self.store
            .as_ref()
            .ok_or_else(|| eyre::eyre!("sen's store is not available this run"))?
            .lock()
            .map_err(|_| eyre::eyre!("store lock poisoned"))
    }
}

pub fn serve(start: Startup, port: u16, open: bool) -> Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    rt.block_on(async move {
        let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
            .await
            .wrap_err("binding 127.0.0.1")?;
        let port = listener.local_addr()?.port();
        let token = random_token()?;
        let app = App {
            token: token.clone(),
            hosts: [format!("127.0.0.1:{port}"), format!("localhost:{port}")],
            store: start.store.map(Mutex::new),
            opts: start.opts,
            cache: crate::impact::cache_dir()?,
            current: RwLock::new(start.first.map(Arc::new)),
        };

        let url = format!("http://127.0.0.1:{port}/#t={token}");
        println!("Review page: {url}");
        println!("Stop with Ctrl-C.");
        if open {
            open_browser(&url);
        }
        axum::serve(listener, router(Arc::new(app)))
            .with_graceful_shutdown(async {
                let _ = tokio::signal::ctrl_c().await;
            })
            .await?;
        Ok(())
    })
}

/// The whole site: the API behind the token, the page, and the Host check and security
/// headers around both.
fn router(app: Arc<App>) -> Router {
    let api = Router::new()
        .merge(review::routes())
        .merge(editor::routes())
        .merge(marks::routes())
        .merge(reviews::routes())
        .merge(notes::routes())
        .merge(impact::routes())
        .merge(effects::routes())
        .merge(prefs::routes())
        .route_layer(middleware::from_fn_with_state(app.clone(), require_token));
    Router::new()
        .nest("/api", api)
        .fallback(get(asset))
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app)
}

fn random_token() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| eyre::eyre!("no randomness: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn open_browser(url: &str) {
    let cmd = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    if let Err(e) = std::process::Command::new(cmd).arg(url).spawn() {
        eprintln!("Could not open a browser ({e}); open the address above by hand.");
    }
}

/// Every response: the Host must be this server, and security headers are set.
async fn guard(State(app): State<Arc<App>>, req: Request, next: Next) -> Response {
    let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
    if !app.hosts.iter().any(|h| h == host) {
        return (StatusCode::FORBIDDEN, "unexpected Host header").into_response();
    }
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(CSP));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    res
}

/// API calls: the per-run token, compared in constant time.
async fn require_token(State(app): State<Arc<App>>, req: Request, next: Next) -> Response {
    let given = req.headers().get("x-sen-token").map(|v| v.as_bytes()).unwrap_or(b"");
    let want = app.token.as_bytes();
    let same = given.len() == want.len() && given.iter().zip(want).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0;
    if !same {
        return (StatusCode::UNAUTHORIZED, "missing or wrong token").into_response();
    }
    let mut res = next.run(req).await;
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

async fn asset(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    match Assets::get(path) {
        Some(file) => {
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            let mut headers = HeaderMap::new();
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_str(mime.as_ref()).expect("valid mime"));
            (headers, Body::from(file.data.into_owned())).into_response()
        }
        None => (StatusCode::NOT_FOUND, "not found").into_response(),
    }
}

/// Git and SQLite block; keep them off the async threads.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> ApiResult<T> + Send + 'static) -> ApiResult<T> {
    tokio::task::spawn_blocking(f).await.map_err(|e| eyre::eyre!("task failed: {e}"))?
}

/// A plain relative path inside the repository: no `..`, no root, no prefix.
fn is_repo_relative(p: &Path) -> bool {
    !p.as_os_str().is_empty() && p.components().all(|c| matches!(c, Component::Normal(_)))
}

/// Rejects a path that could leave the repository.
fn repo_relative(p: &Path) -> ApiResult<()> {
    if is_repo_relative(p) { Ok(()) } else { Err(ApiError::bad("path must be relative to the repository")) }
}
