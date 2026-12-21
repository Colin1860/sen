//! What a change can affect: who uses its item before and after, what can reach it, and how
//! often the item changed before this review.
//!
//! The index of a version is built from git, never from the checkout: file text is read
//! from the commit, and only the build manifests (`Cargo.toml`) are written, to sen's cache
//! folder, because the backend reads crate names from them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use eyre::{Result, WrapErr as _};
use sen_core::nav::{CodeIndex, How, IndexItem, User};
use sen_core::{Backend, Change, Item, Region};
use sen_repo::{Oid, Repo};
use serde::Serialize;

/// Files that tell the backend how code is laid out; written next to nothing else.
const MANIFESTS: &[&str] = &["Cargo.toml"];

/// Items that can reach a changed item, listed up to this many.
const REACH_LIMIT: usize = 200;
/// How far back reach looks, in calls.
const REACH_DEPTH: usize = 4;

/// sen's cache folder: `$XDG_CACHE_HOME/sen`, else `~/.cache/sen`.
pub fn cache_dir() -> Result<PathBuf> {
    Ok(std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .ok_or_else(|| eyre::eyre!("neither XDG_CACHE_HOME nor HOME is set"))?
        .join("sen"))
}

/// Builds the index of one version. `cache`: sen's cache folder.
pub fn index(repo: &Repo, commit: &Oid, backend: &dyn Backend, cache: &Path) -> Result<Option<CodeIndex>> {
    let all = repo.blobs_at(commit)?;
    let wanted: Vec<&(PathBuf, Oid)> =
        all.iter().filter(|(p, _)| p.to_str().is_some_and(|p| backend.can_index(p))).collect();
    let blobs = repo.blobs(&wanted.iter().map(|(_, o)| o.clone()).collect::<Vec<_>>())?;
    let files: Vec<(String, String)> = wanted
        .iter()
        .zip(blobs)
        .filter_map(|((p, _), b)| Some((p.to_str()?.to_owned(), String::from_utf8(b).ok()?)))
        .collect();
    let root = manifests(repo, commit, &all, cache)?;
    Ok(backend.index(&files, &root))
}

/// The version's manifests in `<cache>/manifests/<commit>`; written once per commit.
fn manifests(repo: &Repo, commit: &Oid, all: &[(PathBuf, Oid)], cache: &Path) -> Result<PathBuf> {
    let base = cache.join("manifests");
    let dir = base.join(commit);
    if dir.is_dir() {
        return Ok(dir);
    }
    private_dir(&base)?;
    // Written next to it, then moved in place: a half-written folder is never used.
    let tmp = base.join(format!("{commit}.{}.tmp", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let picked: Vec<&(PathBuf, Oid)> = all
        .iter()
        .filter(|(p, _)| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| MANIFESTS.contains(&n)))
        .collect();
    let blobs = repo.blobs(&picked.iter().map(|(_, o)| o.clone()).collect::<Vec<_>>())?;
    for ((path, _), bytes) in picked.iter().zip(blobs) {
        // Paths come from git and are plain relative paths; checked anyway.
        if !path.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
            continue;
        }
        let to = tmp.join(path);
        std::fs::create_dir_all(to.parent().expect("has a parent"))?;
        std::fs::write(&to, bytes)?;
    }
    std::fs::create_dir_all(&tmp)?;
    match std::fs::rename(&tmp, &dir) {
        Ok(()) => Ok(dir),
        // Another sen wrote it first.
        Err(_) if dir.is_dir() => {
            let _ = std::fs::remove_dir_all(&tmp);
            Ok(dir)
        }
        Err(e) => Err(e).wrap_err("writing manifests to the cache"),
    }
}

/// Creates `dir`; its parent, sen's cache folder, is readable by you only.
fn private_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let sen = dir.parent().expect("has a parent");
        std::fs::set_permissions(sen, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// An item as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ItemOut {
    pub name: String,
    pub kind: String,
    pub parent: Option<String>,
    pub path: String,
    pub start: usize,
    pub end: usize,
}

impl From<&IndexItem> for ItemOut {
    fn from(i: &IndexItem) -> Self {
        ItemOut {
            name: i.name.clone(),
            kind: i.kind.clone(),
            parent: i.parent.clone(),
            path: i.path.clone(),
            start: i.start,
            end: i.end,
        }
    }
}

/// Whether a use is there on both sides, only after (the change adds it), or only before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Kept,
    New,
    Gone,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UserOut {
    /// The item the uses are in; none at file level.
    pub item: Option<ItemOut>,
    pub path: String,
    pub lines: Vec<usize>,
    pub how: How,
    pub status: Status,
    /// The version the lines are on: "base" for uses that are gone, else "head".
    pub rev: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReachOut {
    pub count: usize,
    pub truncated: bool,
    pub depth: usize,
    /// Nearest first.
    pub items: Vec<(ItemOut, usize)>,
}

/// Call sites that could not be resolved, out of all call sites, in one version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Coverage {
    pub unresolved: usize,
    pub calls: usize,
}

/// Who uses a change's item, before and after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Impact {
    /// The item on each side, if found there.
    pub before: Option<ItemOut>,
    pub after: Option<ItemOut>,
    pub users: Vec<UserOut>,
    /// Through calls, at the version that has the item (after if both).
    pub reach: Option<ReachOut>,
    pub coverage: Option<Coverage>,
}

/// The change's item in an index: by its name, on a region of that side.
fn item_of<'i>(index: &'i CodeIndex, change: &Change, regions: &[Region]) -> Option<&'i IndexItem> {
    let name = change.label.as_deref()?;
    regions.iter().find_map(|r| index.find(&r.path.to_string_lossy(), name, r.item))
}

/// Uses compare across versions by the user's item (name, kind, parent) and how.
type UserKey = (How, Option<(String, String, Option<String>)>);

fn key(u: &User) -> UserKey {
    (u.how, u.item.as_ref().map(|i| (i.name.clone(), i.kind.clone(), i.parent.clone())))
}

fn user_out(u: User, status: Status, rev: &'static str) -> UserOut {
    UserOut { item: u.item.as_ref().map(ItemOut::from), path: u.path, lines: u.lines, how: u.how, status, rev }
}

/// `None` for a change outside any item, or when neither version has its item.
pub fn impact(change: &Change, before: Option<&CodeIndex>, after: Option<&CodeIndex>) -> Option<Impact> {
    let b = before.and_then(|ix| Some((ix, item_of(ix, change, &change.before)?)));
    let a = after.and_then(|ix| Some((ix, item_of(ix, change, &change.after)?)));
    if b.is_none() && a.is_none() {
        return None;
    }
    let users_before: Vec<User> = b.map(|(ix, i)| ix.users(&i.id)).unwrap_or_default();
    let users_after: Vec<User> = a.map(|(ix, i)| ix.users(&i.id)).unwrap_or_default();
    let mut users = Vec::new();
    match (b, a) {
        (Some(_), Some(_)) => {
            let before_keys: BTreeMap<UserKey, ()> = users_before.iter().map(|u| (key(u), ())).collect();
            let after_keys: BTreeMap<UserKey, ()> = users_after.iter().map(|u| (key(u), ())).collect();
            for u in users_after {
                let status = if before_keys.contains_key(&key(&u)) { Status::Kept } else { Status::New };
                users.push(user_out(u, status, "head"));
            }
            for u in users_before.into_iter().filter(|u| !after_keys.contains_key(&key(u))) {
                users.push(user_out(u, Status::Gone, "base"));
            }
        }
        // Deleted: who used it, before.
        (Some(_), None) => users.extend(users_before.into_iter().map(|u| user_out(u, Status::Kept, "base"))),
        // Added: every use is new.
        (None, Some(_)) => users.extend(users_after.into_iter().map(|u| user_out(u, Status::New, "head"))),
        (None, None) => unreachable!(),
    }
    let (ix, item) = a.or(b).expect("one side");
    let r = ix.reach(&item.id, REACH_DEPTH, REACH_LIMIT);
    let (unresolved, calls) = ix.unresolved_calls();
    Some(Impact {
        before: b.map(|(_, i)| i.into()),
        after: a.map(|(_, i)| i.into()),
        users,
        reach: Some(ReachOut {
            count: r.items.len(),
            truncated: r.truncated,
            depth: REACH_DEPTH,
            items: r.items.iter().map(|(i, d)| (i.into(), *d)).collect(),
        }),
        coverage: Some(Coverage { unresolved, calls }),
    })
}

/// How often an item changed on the base version before this review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Churn {
    /// Commits that changed the item.
    pub commits: usize,
    /// Their commit times, newest first, at most five.
    pub latest: Vec<i64>,
    /// Commits that changed the file in that time, looked at.
    pub looked_at: usize,
    /// Whether the history was longer than sen looks at.
    pub truncated: bool,
    /// The start of the period, Unix seconds.
    pub since: i64,
}

/// Most commits of one file looked at for churn.
const CHURN_LIMIT: usize = 200;

/// Commits on `base` since `since` that changed the item `name` (`kind`, `parent`) in
/// `path`: present after the commit, and absent or different before it. Renames of the
/// file are not followed.
pub fn churn(
    repo: &Repo,
    base: &Oid,
    path: &Path,
    item: (&str, &str, Option<&str>),
    since: i64,
    backend: &dyn Backend,
) -> Result<Churn> {
    let path_str = path.to_str().ok_or_else(|| eyre::eyre!("path is not UTF-8"))?;
    let history = repo.history(base, path, since, CHURN_LIMIT + 1)?;
    let truncated = history.len() > CHURN_LIMIT;
    let history = &history[..history.len().min(CHURN_LIMIT)];
    let text_of = |items: &[Item], text: &str| -> Option<String> {
        let i = items.iter().find(|i| i.name == item.0 && i.kind == item.1 && i.parent.as_deref() == item.2)?;
        Some(text.lines().skip(i.start - 1).take(i.end + 1 - i.start).collect::<Vec<_>>().join("\n"))
    };
    let read = |rev: &str| -> Result<Option<String>> {
        Ok(repo.file_at(&rev.to_owned(), path)?.and_then(|b| String::from_utf8(b).ok()))
    };
    let mut changed = Vec::new();
    for (commit, time) in history {
        let Some(after) = read(commit)? else { continue };
        let now = text_of(&backend.items(path_str, &after), &after);
        let Some(now) = now else { continue };
        let was = read(&format!("{commit}^"))?.and_then(|t| text_of(&backend.items(path_str, &t), &t));
        if was.as_deref() != Some(now.as_str()) {
            changed.push(*time);
        }
    }
    Ok(Churn {
        commits: changed.len(),
        latest: changed.iter().take(5).copied().collect(),
        looked_at: history.len(),
        truncated,
        since,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sen_core::nav::{Answer, Site};
    use sen_core::{Lines, Verdict};

    fn item(id: &str, start: usize, end: usize) -> IndexItem {
        IndexItem {
            id: id.into(),
            name: id.into(),
            kind: "function".into(),
            parent: None,
            path: "a.rs".into(),
            start,
            end,
        }
    }

    fn call(from: &str, line: usize, to: &str) -> Site {
        Site {
            path: "a.rs".into(),
            line,
            at: line * 10,
            len: to.len(),
            name: to.into(),
            call: true,
            from: Some(from.into()),
            answer: Answer::Defs { ids: vec![to.into()] },
        }
    }

    fn change(label: &str, before: Option<Lines>, after: Option<Lines>) -> Change {
        let region = |l: Lines| Region { path: "a.rs".into(), item: l, changed: vec![l] };
        Change {
            label: Some(label.into()),
            kind: Some("function".into()),
            parent: None,
            before: before.map(region).into_iter().collect(),
            after: after.map(region).into_iter().collect(),
            verdict: Verdict::Unexplained { claimed: None },
            hints: Vec::new(),
        }
    }

    #[test]
    fn users_before_and_after() {
        // Before: g and h call f. After: h and k call f.
        let before = CodeIndex {
            items: vec![item("f", 1, 3), item("g", 5, 7), item("h", 9, 11)],
            sites: vec![call("g", 6, "f"), call("h", 10, "f")],
            ..Default::default()
        };
        let after = CodeIndex {
            items: vec![item("f", 1, 4), item("h", 9, 11), item("k", 13, 15)],
            sites: vec![call("h", 10, "f"), call("k", 14, "f")],
            ..Default::default()
        };
        let c = change("f", Some(Lines { start: 1, end: 3 }), Some(Lines { start: 1, end: 4 }));
        let i = impact(&c, Some(&before), Some(&after)).unwrap();
        let got: Vec<(&str, Status, &str)> =
            i.users.iter().map(|u| (u.item.as_ref().unwrap().name.as_str(), u.status, u.rev)).collect();
        assert_eq!(got, [("h", Status::Kept, "head"), ("k", Status::New, "head"), ("g", Status::Gone, "base")]);
        assert_eq!(i.reach.unwrap().count, 2);
    }

    #[test]
    fn deleted_item_shows_who_used_it() {
        let before = CodeIndex {
            items: vec![item("f", 1, 3), item("g", 5, 7)],
            sites: vec![call("g", 6, "f")],
            ..Default::default()
        };
        let c = change("f", Some(Lines { start: 1, end: 3 }), None);
        let i = impact(&c, Some(&before), Some(&CodeIndex::default())).unwrap();
        assert!(i.after.is_none());
        assert_eq!((i.users.len(), i.users[0].rev), (1, "base"));
    }

    #[test]
    fn outside_items_has_no_impact() {
        let mut c = change("f", None, Some(Lines { start: 1, end: 3 }));
        c.label = None;
        assert_eq!(impact(&c, None, Some(&CodeIndex::default())), None);
    }
}
