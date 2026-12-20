//! Display preferences, kept across runs in `$XDG_CONFIG_HOME/sen/ui.json`, else
//! `~/.config/sen/ui.json`.

use std::path::PathBuf;
use std::sync::Arc;

use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use super::App;
use super::error::{ApiError, ApiResult};

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new().route("/prefs", get(read).put(write))
}

/// Only these fields are stored.
#[derive(Serialize, Deserialize, Default)]
struct Prefs {
    /// "day" or a theme id.
    #[serde(default)]
    theme: Option<String>,
    #[serde(default)]
    quiet: bool,
}

fn path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("sen").join("ui.json"))
}

async fn read() -> Json<Prefs> {
    let prefs = path()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<Prefs>(&b).ok())
        .unwrap_or_default();
    Json(prefs)
}

async fn write(Json(prefs): Json<Prefs>) -> ApiResult<StatusCode> {
    let valid = prefs.theme.as_deref().is_none_or(|t| {
        !t.is_empty() && t.len() <= 32 && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    });
    if !valid {
        return Err(ApiError::bad("bad theme name"));
    }
    let path = path().ok_or_else(|| eyre::eyre!("no home directory"))?;
    let write = || -> eyre::Result<()> {
        std::fs::create_dir_all(path.parent().expect("has a parent"))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&prefs)?)?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    };
    write()?;
    Ok(StatusCode::NO_CONTENT)
}
