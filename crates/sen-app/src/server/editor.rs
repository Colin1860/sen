//! Opening your editor on your own checkout.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;

use super::error::{ApiError, ApiResult};
use super::{App, repo_relative};

/// Credentials the editor must not inherit: it can run tasks and extensions on the code
/// under review.
const SECRET_ENV: &[&str] =
    &["GITLAB_TOKEN", "GITLAB_PRIVATE_TOKEN", "GITLAB_ACCESS_TOKEN", "GLAB_TOKEN", "CI_JOB_TOKEN"];

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new().route("/open", post(open))
}

#[derive(Deserialize)]
struct OpenRequest {
    path: PathBuf,
    line: u32,
}

/// Opens VS Code on your checkout at a file and line. VS Code asks its own workspace trust
/// question as usual; sen does not answer it.
async fn open(State(app): State<Arc<App>>, Json(req): Json<OpenRequest>) -> ApiResult<StatusCode> {
    repo_relative(&req.path)?;
    if req.line == 0 {
        return Err(ApiError::bad("lines start at 1"));
    }
    let cur = app.current()?;
    let root = cur.repo.root().to_path_buf();
    // Following symlinks, the file must still be a file inside the checkout.
    let file = match (root.join(&req.path).canonicalize(), root.canonicalize()) {
        (Ok(file), Ok(root)) if file.starts_with(&root) && file.is_file() => file,
        _ => return Err(ApiError::not_found("this file is not in your checkout")),
    };
    let mut cmd = Command::new("code");
    cmd.arg(&root)
        .arg("--goto")
        .arg(format!("{}:{}", file.display(), req.line))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for var in SECRET_ENV {
        cmd.env_remove(var);
    }
    let mut child = cmd.spawn().map_err(|e| {
        eyre::eyre!("could not start `code` ({e}). In VS Code, run \"Shell Command: Install 'code' command in PATH\".")
    })?;
    std::thread::spawn(move || child.wait());
    Ok(StatusCode::NO_CONTENT)
}
