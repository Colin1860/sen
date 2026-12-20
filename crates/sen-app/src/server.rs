//! The local review page: an embedded, prebuilt frontend and a small JSON API.
//!
//! Local does not mean safe by default:
//! - bound to 127.0.0.1 only;
//! - every request must name this server in its `Host` header (no DNS rebinding);
//! - every API call must carry the per-run token, which the page gets from the URL fragment;
//! - all assets are embedded, nothing is loaded from elsewhere (enforced by the CSP);
//! - the API reads only the two commits under review, plus which commit your checkout is at
//!   and which of its files have uncommitted changes;
//! - the one thing it starts is your editor on your checkout, without credentials in its
//!   environment. It never writes to the checkout.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Component, Path, PathBuf};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::{Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::Serialize;
use eyre::{Result, WrapErr as _};
use rust_embed::RustEmbed;
use sen_repo::{Oid, Repo};
use serde::Deserialize;

use crate::analysis::Report;

#[derive(RustEmbed)]
#[folder = "web/dist"]
struct Assets;

const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
    img-src 'self' data:; font-src 'self' data:; worker-src 'self' blob:; connect-src 'self'; \
    object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'";

/// Most results a search returns.
const SEARCH_LIMIT: usize = 500;

struct App {
    repo: Repo,
    base: Oid,
    head: Oid,
    report: String,
    change_ids: HashSet<String>,
    saved: Option<SavedLock>,
    token: String,
    hosts: [String; 2],
}

/// Where read marks are kept for this review. Without it (no store) marks last one run.
pub struct Saved {
    pub store: sen_store::Store,
    pub review: i64,
}

pub fn serve(repo: Repo, report: Report, saved: Option<Saved>, port: u16, open: bool) -> Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    rt.block_on(async move {
        let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
            .await
            .wrap_err("binding 127.0.0.1")?;
        let port = listener.local_addr()?.port();
        let token = random_token()?;
        let app = Arc::new(App {
            repo,
            base: report.base.clone(),
            head: report.head.clone(),
            report: serde_json::to_string(&report)?,
            change_ids: report.change_ids.iter().cloned().collect(),
            saved: saved.map(Mutex::new).map(SavedLock),
            token: token.clone(),
            hosts: [format!("127.0.0.1:{port}"), format!("localhost:{port}")],
        });

        let api = Router::new()
            .route("/report", get(api_report))
            .route("/file", get(api_file))
            .route("/files", get(api_files))
            .route("/search", get(api_search))
            .route("/prefs", get(get_prefs).put(put_prefs))
            .route("/checkout", get(api_checkout))
            .route("/open", post(api_open))
            .route("/marks", get(get_marks).post(post_mark))
            .route_layer(middleware::from_fn_with_state(app.clone(), require_token));
        let router = Router::new()
            .nest("/api", api)
            .fallback(get(asset))
            .layer(middleware::from_fn_with_state(app.clone(), guard))
            .with_state(app);

        let url = format!("http://127.0.0.1:{port}/#t={token}");
        println!("Review page: {url}");
        println!("Stop with Ctrl-C.");
        if open {
            open_browser(&url);
        }
        axum::serve(listener, router)
            .with_graceful_shutdown(async {
                let _ = tokio::signal::ctrl_c().await;
            })
            .await?;
        Ok(())
    })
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

async fn api_report(State(app): State<Arc<App>>) -> Response {
    ([(header::CONTENT_TYPE, "application/json")], app.report.clone()).into_response()
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Rev {
    Base,
    Head,
}

impl App {
    fn commit(&self, rev: Rev) -> &Oid {
        match rev {
            Rev::Base => &self.base,
            Rev::Head => &self.head,
        }
    }
}

#[derive(Deserialize)]
struct FileQuery {
    rev: Rev,
    path: PathBuf,
}

async fn api_file(State(app): State<Arc<App>>, Query(q): Query<FileQuery>) -> Response {
    if !is_repo_relative(&q.path) {
        return (StatusCode::BAD_REQUEST, "path must be relative to the repository").into_response();
    }
    let result = blocking(move || app.repo.file_at(app.commit(q.rev), &q.path)).await;
    match result {
        Ok(Some(bytes)) => match String::from_utf8(bytes) {
            Ok(text) if !text.contains('\0') => {
                ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], text).into_response()
            }
            _ => (StatusCode::UNSUPPORTED_MEDIA_TYPE, "binary file").into_response(),
        },
        Ok(None) => (StatusCode::NOT_FOUND, "no such file at that commit").into_response(),
        Err(e) => internal(e),
    }
}

#[derive(Deserialize)]
struct RevQuery {
    rev: Rev,
}

async fn api_files(State(app): State<Arc<App>>, Query(q): Query<RevQuery>) -> Response {
    match blocking(move || app.repo.files_at(app.commit(q.rev))).await {
        Ok(paths) => {
            let paths: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
            axum::Json(paths).into_response()
        }
        Err(e) => internal(e),
    }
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

async fn api_search(State(app): State<Arc<App>>, Query(q): Query<SearchQuery>) -> Response {
    if q.q.is_empty() || q.q.len() > 200 {
        return (StatusCode::BAD_REQUEST, "search text must be 1 to 200 bytes").into_response();
    }
    match blocking(move || app.repo.grep_at(app.commit(q.rev), &q.q, SEARCH_LIMIT)).await {
        Ok(g) => axum::Json(SearchResult {
            truncated: g.truncated,
            hits: g
                .hits
                .into_iter()
                .map(|h| Hit { path: h.path.to_string_lossy().into_owned(), line: h.line, text: h.text })
                .collect(),
        })
        .into_response(),
        Err(e) => internal(e),
    }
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

async fn api_checkout(State(app): State<Arc<App>>) -> Response {
    let result = blocking(move || {
        let head = app.repo.checkout_head()?;
        let uncommitted = app.repo.uncommitted()?.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        Ok(Checkout { at_review_head: head.as_deref() == Some(app.head.as_str()), head, uncommitted })
    })
    .await;
    match result {
        Ok(c) => axum::Json(c).into_response(),
        Err(e) => internal(e),
    }
}

/// Credentials the editor must not inherit: it can run tasks and extensions on the code
/// under review.
const SECRET_ENV: &[&str] =
    &["GITLAB_TOKEN", "GITLAB_PRIVATE_TOKEN", "GITLAB_ACCESS_TOKEN", "GLAB_TOKEN", "CI_JOB_TOKEN"];

#[derive(Deserialize)]
struct OpenRequest {
    path: PathBuf,
    line: u32,
}

/// Opens VS Code on your checkout at a file and line. VS Code asks its own workspace trust
/// question as usual; sen does not answer it.
async fn api_open(State(app): State<Arc<App>>, axum::Json(req): axum::Json<OpenRequest>) -> Response {
    if !is_repo_relative(&req.path) || req.line == 0 {
        return (StatusCode::BAD_REQUEST, "path must be relative to the repository").into_response();
    }
    let root = app.repo.root().to_path_buf();
    // Following symlinks, the file must still be a file inside the checkout.
    let inside = match (root.join(&req.path).canonicalize(), root.canonicalize()) {
        (Ok(file), Ok(root)) if file.starts_with(&root) && file.is_file() => Some(file),
        _ => None,
    };
    let Some(file) = inside else {
        return (StatusCode::NOT_FOUND, "this file is not in your checkout").into_response();
    };
    let mut cmd = std::process::Command::new("code");
    cmd.arg(&root)
        .arg("--goto")
        .arg(format!("{}:{}", file.display(), req.line))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    for var in SECRET_ENV {
        cmd.env_remove(var);
    }
    match cmd.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("could not start `code` ({e}). In VS Code, run \"Shell Command: Install 'code' command in PATH\"."),
        )
            .into_response(),
    }
}

struct SavedLock(Mutex<Saved>);

#[derive(Serialize)]
struct Marks {
    /// Whether marks are kept across runs.
    saved: bool,
    /// Read changes of this version.
    read: Vec<String>,
}

async fn get_marks(State(app): State<Arc<App>>) -> Response {
    let result = blocking(move || {
        let Some(saved) = &app.saved else { return Ok(Marks { saved: false, read: Vec::new() }) };
        let s = saved.0.lock().map_err(|_| eyre::eyre!("store lock poisoned"))?;
        let read = s.store.marks(s.review)?.into_iter().filter(|id| app.change_ids.contains(id)).collect();
        Ok(Marks { saved: true, read })
    })
    .await;
    match result {
        Ok(m) => axum::Json(m).into_response(),
        Err(e) => internal(e),
    }
}

#[derive(Deserialize)]
struct MarkRequest {
    id: String,
    read: bool,
}

async fn post_mark(State(app): State<Arc<App>>, axum::Json(req): axum::Json<MarkRequest>) -> Response {
    if !app.change_ids.contains(&req.id) {
        return (StatusCode::BAD_REQUEST, "no such change in this review").into_response();
    }
    let result = blocking(move || {
        let Some(saved) = &app.saved else { return Ok(()) };
        let s = saved.0.lock().map_err(|_| eyre::eyre!("store lock poisoned"))?;
        s.store.set_mark(s.review, &req.id, req.read)?;
        let read = s.store.marks(s.review)?.iter().filter(|id| app.change_ids.contains(*id)).count();
        s.store.set_progress(s.review, read)
    })
    .await;
    match result {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => internal(e),
    }
}

/// Display preferences, kept across runs. Only these fields are stored.
#[derive(Serialize, Deserialize, Default)]
struct Prefs {
    /// "day" or a theme id.
    #[serde(default)]
    theme: Option<String>,
    #[serde(default)]
    quiet: bool,
}

/// `$XDG_CONFIG_HOME/sen/ui.json`, else `~/.config/sen/ui.json`.
fn prefs_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("sen").join("ui.json"))
}

async fn get_prefs() -> Response {
    let prefs = prefs_path()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<Prefs>(&b).ok())
        .unwrap_or_default();
    axum::Json(prefs).into_response()
}

async fn put_prefs(axum::Json(prefs): axum::Json<Prefs>) -> Response {
    let valid = prefs.theme.as_deref().is_none_or(|t| {
        !t.is_empty() && t.len() <= 32 && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    });
    if !valid {
        return (StatusCode::BAD_REQUEST, "bad theme name").into_response();
    }
    let Some(path) = prefs_path() else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "no home directory").into_response();
    };
    let write = || -> Result<()> {
        std::fs::create_dir_all(path.parent().expect("has a parent"))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&prefs)?)?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    };
    match write() {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => internal(e),
    }
}

/// Git runs as a child process; keep it off the async threads.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f).await.map_err(|e| eyre::eyre!("task failed: {e}"))?
}

fn internal(e: eyre::Report) -> Response {
    eprintln!("error: {e:#}");
    (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response()
}

/// A plain relative path inside the repository: no `..`, no root, no prefix.
fn is_repo_relative(p: &Path) -> bool {
    !p.as_os_str().is_empty() && p.components().all(|c| matches!(c, Component::Normal(_)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_relative_paths() {
        assert!(is_repo_relative(Path::new("src/main.rs")));
        assert!(!is_repo_relative(Path::new("../secret")));
        assert!(!is_repo_relative(Path::new("/etc/passwd")));
        assert!(!is_repo_relative(Path::new("src/../x")));
        assert!(!is_repo_relative(Path::new("")));
    }
}
