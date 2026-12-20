//! Runs the analysis for two commits: read both sides from git, ask the backend,
//! account for every changed line.

use std::path::PathBuf;

use eyre::{Result, bail};
use sen_core::account::Grouping;
use sen_core::{Backend, Change, FilePair};
use sen_repo::{Oid, RawChange, Repo, Status};
use serde::Serialize;

#[derive(Serialize)]
pub struct Report {
    /// What is being reviewed: the merge request's title, or the range as given.
    pub title: String,
    /// Set when reviewing a GitLab merge request.
    pub mr: Option<sen_gitlab::MergeRequest>,
    pub base: Oid,
    pub head: Oid,
    pub backend: Option<String>,
    pub files: Vec<FileInfo>,
    /// Files that cannot be shown as text, so none of their lines are accounted for.
    pub skipped: Vec<Skipped>,
    pub changes: Vec<Change>,
}

#[derive(Serialize)]
pub struct FileInfo {
    pub old_path: Option<PathBuf>,
    pub new_path: Option<PathBuf>,
    pub status: &'static str,
}

#[derive(Serialize)]
pub struct Skipped {
    pub path: PathBuf,
    pub reason: &'static str,
}

pub fn analyze(
    repo: &Repo,
    (base, head): (Oid, Oid),
    title: String,
    mr: Option<sen_gitlab::MergeRequest>,
    backend: Option<&dyn Backend>,
    grouping: Grouping,
) -> Result<Report> {
    let raw = repo.changed_files(&base, &head)?;
    let (pairs, skipped) = load_pairs(repo, &raw)?;
    let claims = match backend {
        Some(b) => b.analyze(&pairs)?,
        None => Vec::new(),
    };
    Ok(Report {
        title,
        mr,
        files: raw.iter().map(file_info).collect(),
        changes: sen_core::account(&pairs, &claims, grouping),
        backend: backend.map(|b| b.name().to_owned()),
        skipped,
        base,
        head,
    })
}

/// `A..B` compares A with B; `A...B` compares their merge base with B.
pub fn resolve_range(repo: &Repo, range: &str) -> Result<(String, String)> {
    if let Some((a, b)) = range.split_once("...") {
        let head = repo.resolve(b)?;
        let base = repo.merge_base(&repo.resolve(a)?, &head)?;
        Ok((base, head))
    } else if let Some((a, b)) = range.split_once("..") {
        Ok((repo.resolve(a)?, repo.resolve(b)?))
    } else {
        bail!("--range must look like A..B or A...B, got {range}")
    }
}

/// Reads both sides of every changed file. Submodules and binary files are skipped and listed.
fn load_pairs(repo: &Repo, raw: &[RawChange]) -> Result<(Vec<FilePair>, Vec<Skipped>)> {
    let mut skipped = Vec::new();
    let mut wanted = Vec::new();
    for c in raw {
        let entries = [&c.old, &c.new];
        if let Some(e) = entries.iter().copied().flatten().find(|e| e.is_submodule()) {
            skipped.push(Skipped { path: e.path.clone(), reason: "submodule" });
            continue;
        }
        wanted.push(c);
    }
    let oids: Vec<String> = wanted
        .iter()
        .flat_map(|c| [&c.old, &c.new])
        .flatten()
        .map(|e| e.oid.clone())
        .collect();
    let mut blobs = repo.blobs(&oids)?.into_iter();
    let mut pairs = Vec::new();
    for c in wanted {
        let before = c.old.as_ref().map(|_| blobs.next().expect("one blob per entry"));
        let after = c.new.as_ref().map(|_| blobs.next().expect("one blob per entry"));
        let (before, after) = match (side(before), side(after)) {
            (Ok(b), Ok(a)) => (b, a),
            _ => {
                let path = c.new.as_ref().or(c.old.as_ref()).expect("an entry").path.clone();
                skipped.push(Skipped { path, reason: "binary" });
                continue;
            }
        };
        pairs.push(FilePair {
            old_path: c.old.as_ref().map(|e| e.path.clone()),
            new_path: c.new.as_ref().map(|e| e.path.clone()),
            before,
            after,
        });
    }
    Ok((pairs, skipped))
}

struct Binary;

/// One side of a file as text: `Ok(None)` when the side does not exist,
/// `Err(Binary)` for content with NUL bytes or invalid UTF-8.
fn side(blob: Option<Vec<u8>>) -> Result<Option<String>, Binary> {
    match blob {
        None => Ok(None),
        Some(b) if b.contains(&0) => Err(Binary),
        Some(b) => String::from_utf8(b).map(Some).map_err(|_| Binary),
    }
}

fn file_info(c: &RawChange) -> FileInfo {
    FileInfo {
        old_path: c.old.as_ref().map(|e| e.path.clone()),
        new_path: c.new.as_ref().map(|e| e.path.clone()),
        status: match c.status {
            Status::Added => "added",
            Status::Deleted => "deleted",
            Status::Modified => "modified",
            Status::Renamed(_) => "renamed",
            Status::TypeChanged => "type changed",
        },
    }
}
