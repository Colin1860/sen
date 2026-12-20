//! Opening a review: from the command line at start, or from the dashboard later.

use std::path::Path;
use std::sync::Arc;

use eyre::{Result, WrapErr as _, bail};
use sen_core::Backend;
use sen_core::account::Grouping;
use sen_gitlab::{MergeRequest, MrUrl};
use sen_repo::Repo;
use sen_store::{ReviewKind, Store};

use crate::analysis::{self, Report};

/// What to review.
#[derive(Debug, Clone)]
pub enum Target {
    /// A GitLab merge request URL.
    Mr(String),
    /// `A..B` or `A...B` in a local repository.
    Range(String),
}

/// How to analyse; the same for every review of one run.
#[derive(Clone)]
pub struct Options {
    /// Proposes claims and knows the items of a file; none means every change is per hunk.
    pub backend: Option<Arc<dyn Backend>>,
    pub grouping: Grouping,
}

/// Reads both versions and accounts for every changed line.
pub fn analyze(repo: &Repo, target: &Target, opts: &Options) -> Result<Report> {
    let (commits, title, mr) = match target {
        Target::Mr(url) => {
            let mr = merge_request(repo, url)?;
            ((mr.base_sha.clone(), mr.head_sha.clone()), format!("!{} {}", mr.iid, mr.title), Some(mr))
        }
        Target::Range(range) => (analysis::resolve_range(repo, range)?, range.clone(), None),
    };
    analysis::analyze(repo, commits, title, mr, opts.backend.as_deref(), opts.grouping)
}

/// The store's identity for a review: the same MR or range is the same review across runs.
pub fn key(repo: &Repo, target: &Target, report: &Report) -> String {
    match (target, &report.mr) {
        (_, Some(mr)) => format!("mr:{}", mr.web_url),
        (Target::Range(range), None) => format!("range:{}:{range}", repo.root().display()),
        (Target::Mr(url), None) => format!("mr:{url}"),
    }
}

/// Records the review as opened and its current progress; returns its id.
pub fn remember(store: &Store, repo: &Repo, target: &Target, report: &Report) -> Result<i64> {
    let key = key(repo, target, report);
    let repo_path = repo.root().display().to_string();
    let (kind, target) = match (target, &report.mr) {
        (_, Some(mr)) => (ReviewKind::Mr, mr.web_url.as_str()),
        (Target::Mr(url), None) => (ReviewKind::Mr, url.as_str()),
        (Target::Range(range), None) => (ReviewKind::Range, range.as_str()),
    };
    let review = store.open_review(&sen_store::Opened {
        key: &key,
        kind,
        target,
        title: &report.title,
        repo: &repo_path,
        url: report.mr.as_ref().map(|m| m.web_url.as_str()),
        base: &report.base,
        head: &report.head,
        total: report.changes.len(),
    })?;
    let read = store.marks(review)?.iter().filter(|id| report.change_ids.contains(id)).count();
    store.set_progress(review, read)?;
    Ok(review)
}

/// How to open a stored review again: its repository and what it compared.
pub fn target_of(r: &sen_store::Review) -> Result<(std::path::PathBuf, Target)> {
    if r.target.is_empty() {
        bail!("cannot tell what review {} compared", r.id);
    }
    let target = match r.kind {
        ReviewKind::Mr => Target::Mr(r.target.clone()),
        ReviewKind::Range => Target::Range(r.target.clone()),
    };
    Ok((r.repo.clone().into(), target))
}

/// The head commit a stored review would have if opened now. For an MR this asks GitLab
/// (read-only); for a range, the local repository.
pub fn head_now(r: &sen_store::Review) -> Result<String> {
    let (repo_path, target) = target_of(r)?;
    match target {
        Target::Mr(url) => Ok(sen_gitlab::fetch(&MrUrl::parse(&url)?)?.head_sha),
        Target::Range(range) => {
            let repo = open_repo(&repo_path)?;
            Ok(analysis::resolve_range(&repo, &range)?.1)
        }
    }
}

pub fn open_repo(path: &Path) -> Result<Repo> {
    Repo::open(path).wrap_err_with(|| format!("opening the repository at {}", path.display()))
}

/// Asks GitLab which commits the merge request compares, and fetches them into the local
/// clone if they are missing. Fetching downloads objects only: no ref, branch or file in the
/// checkout changes.
fn merge_request(repo: &Repo, url: &str) -> Result<MergeRequest> {
    let url = MrUrl::parse(url)?;
    let remotes = repo.remotes()?;
    let Some((remote, _)) = remotes.iter().find(|(_, u)| sen_gitlab::remote_matches(u, &url)) else {
        bail!(
            "{} is not a clone of {}/{}: none of its remotes points there. Run sen in a clone of that project, or pass --repo.",
            repo.root().display(),
            url.host,
            url.project
        );
    };
    let mr = sen_gitlab::fetch(&url)?;
    let have = |r: &Repo| r.has_commit(&mr.base_sha) && r.has_commit(&mr.head_sha);
    if !have(repo) {
        eprintln!("Fetching !{} from {remote}…", mr.iid);
        let mr_ref = format!("refs/merge-requests/{}/head", mr.iid);
        let target = format!("refs/heads/{}", mr.target_branch);
        repo.fetch_objects(remote, &[&mr_ref, &target]).wrap_err("fetching the merge request")?;
        // The base may have left the target branch (force push); ask for it by id.
        if !repo.has_commit(&mr.base_sha) {
            repo.fetch_objects(remote, &[&mr.base_sha]).wrap_err("fetching the merge request's base")?;
        }
    }
    if !have(repo) {
        bail!("{remote} did not have the commits of !{} ({} and {})", mr.iid, &mr.base_sha[..12], &mr.head_sha[..12]);
    }
    Ok(mr)
}
