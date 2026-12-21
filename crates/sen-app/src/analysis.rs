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
    /// The repository's folder name.
    pub repo: String,
    /// The branch the checkout is on, if any.
    pub branch: Option<String>,
    /// Commits in `base..head`.
    pub commits: Option<usize>,
    pub backend: Option<String>,
    pub files: Vec<FileInfo>,
    /// Files that cannot be shown as text, so none of their lines are accounted for.
    pub skipped: Vec<Skipped>,
    pub changes: Vec<Change>,
    /// One id per change, same order. It depends on the change's verdict, item and the text
    /// of its changed lines, not on line numbers: a read mark stays valid while those stay the
    /// same, and lapses when they change.
    pub change_ids: Vec<String>,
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
    let changes = sen_core::account(&pairs, &claims, grouping);
    let change_ids = change_ids(&pairs, &changes);
    let repo_name = repo.root().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(Report {
        repo: repo_name,
        branch: repo.current_branch().ok().flatten(),
        commits: repo.commits_between(&base, &head).ok(),
        title,
        mr,
        files: raw.iter().map(file_info).collect(),
        changes,
        change_ids,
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

fn change_ids(pairs: &[FilePair], changes: &[Change]) -> Vec<String> {
    use sha2::{Digest as _, Sha256};
    use std::collections::HashMap;

    let mut before: HashMap<&std::path::Path, Vec<&str>> = HashMap::new();
    let mut after: HashMap<&std::path::Path, Vec<&str>> = HashMap::new();
    for p in pairs {
        if let (Some(path), Some(t)) = (&p.old_path, &p.before) {
            before.insert(path, t.lines().collect());
        }
        if let (Some(path), Some(t)) = (&p.new_path, &p.after) {
            after.insert(path, t.lines().collect());
        }
    }
    let mut seen: HashMap<String, usize> = HashMap::new();
    changes
        .iter()
        .map(|c| {
            let mut h = Sha256::new();
            // Fields are separated by a byte that cannot occur in text.
            let mut put = |s: &str| {
                h.update(s.as_bytes());
                h.update([0xff]);
            };
            put(&serde_json::to_string(&c.verdict).unwrap_or_default());
            for v in [&c.label, &c.kind, &c.parent] {
                put(v.as_deref().unwrap_or(""));
            }
            for (side, regions, texts) in [("before", &c.before, &before), ("after", &c.after, &after)] {
                for r in regions {
                    put(side);
                    put(&r.path.to_string_lossy());
                    let lines = texts.get(r.path.as_path());
                    for l in r.changed.iter().flat_map(|l| l.iter()) {
                        put(lines.and_then(|t| t.get(l - 1)).copied().unwrap_or(""));
                    }
                }
            }
            let digest = h.finalize();
            let id: String = digest[..12].iter().map(|b| format!("{b:02x}")).collect();
            // Two changes with the same content (say, the same blank line removed twice) get
            // distinct ids, numbered in order.
            let n = seen.entry(id.clone()).or_default();
            *n += 1;
            if *n == 1 { id } else { format!("{id}-{n}") }
        })
        .collect()
}
