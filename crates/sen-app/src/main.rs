//! `sen`: review a GitLab merge request, or a range of commits, in a local git repository.

mod analysis;
mod server;

use std::path::PathBuf;

use clap::{Parser, ValueEnum};
use eyre::{Result, WrapErr as _, bail};
use sen_gitlab::{MergeRequest, MrUrl};
use sen_core::Change;
use sen_core::account::Grouping;
use sen_repo::Repo;

use crate::analysis::Report;

#[derive(Parser)]
#[command(version, about = "Shows what only moved, what only looks different and what needs reading.")]
struct Cli {
    /// A GitLab merge request URL. Run sen in a clone of that project (or pass --repo).
    #[arg(required_unless_present = "range", conflicts_with = "range")]
    mr: Option<String>,
    /// Commits to compare instead: `A..B` compares A with B, `A...B` compares their merge base with B.
    #[arg(long)]
    range: Option<String>,
    /// Print the full report as JSON instead of opening the review page.
    #[arg(long, conflicts_with = "text")]
    json: bool,
    /// Print a short summary instead of opening the review page.
    #[arg(long)]
    text: bool,
    /// The repository. Defaults to the current directory.
    #[arg(long, default_value = ".")]
    repo: PathBuf,
    /// One change per item (function, type, ...), or split further per diff hunk.
    #[arg(long, value_enum, default_value_t = Group::Item)]
    group: Group,
    /// Which analysis backend proposes moves and renames. `none` marks every line unexplained.
    #[arg(long, value_enum, default_value_t = BackendChoice::Sem)]
    backend: BackendChoice,
    /// Port for the review page on 127.0.0.1. Default: any free port.
    #[arg(long, default_value_t = 0)]
    port: u16,
    /// Do not open the browser; only print the address.
    #[arg(long)]
    no_open: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum Group {
    Item,
    Hunk,
}

#[derive(Clone, Copy, ValueEnum)]
enum BackendChoice {
    Sem,
    None,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let repo = Repo::open(&cli.repo)?;
    let backend = match cli.backend {
        BackendChoice::Sem => Some(sen_backend_sem::SemCore::new()),
        BackendChoice::None => None,
    };
    let grouping = match cli.group {
        Group::Item => Grouping::Item,
        Group::Hunk => Grouping::Hunk,
    };
    let (commits, title, mr) = match (&cli.mr, &cli.range) {
        (Some(url), _) => {
            let mr = merge_request(&repo, url)?;
            ((mr.base_sha.clone(), mr.head_sha.clone()), format!("!{} {}", mr.iid, mr.title), Some(mr))
        }
        (None, Some(range)) => (analysis::resolve_range(&repo, range)?, range.clone(), None),
        (None, None) => unreachable!("clap requires one"),
    };
    let report = analysis::analyze(
        &repo,
        commits,
        title,
        mr,
        backend.as_ref().map(|b| b as &dyn sen_core::Backend),
        grouping,
    )?;
    if cli.json {
        serde_json::to_writer_pretty(std::io::stdout().lock(), &report)?;
        println!();
    } else if cli.text {
        print_summary(&report);
    } else {
        let key = match (&report.mr, &cli.range) {
            (Some(mr), _) => format!("mr:{}", mr.web_url),
            (None, Some(range)) => format!("range:{}:{range}", repo.root().display()),
            (None, None) => unreachable!(),
        };
        let saved = remember(&repo, &report, &key);
        server::serve(repo, report, saved, cli.port, !cli.no_open)?;
    }
    Ok(())
}

/// Records the review in sen's local store. If the store cannot be used, the review still
/// opens; read marks then last only this run.
fn remember(repo: &Repo, report: &Report, key: &str) -> Option<server::Saved> {
    let attempt = || -> Result<server::Saved> {
        let store = sen_store::Store::open_default()?;
        let repo_path = repo.root().display().to_string();
        let review = store.open_review(&sen_store::Opened {
            key,
            kind: if report.mr.is_some() { "mr" } else { "range" },
            title: &report.title,
            repo: &repo_path,
            url: report.mr.as_ref().map(|m| m.web_url.as_str()),
            base: &report.base,
            head: &report.head,
            total: report.changes.len(),
        })?;
        let read = store.marks(review)?.iter().filter(|id| report.change_ids.contains(id)).count();
        store.set_progress(review, read)?;
        Ok(server::Saved { store, review })
    };
    match attempt() {
        Ok(saved) => Some(saved),
        Err(e) => {
            eprintln!("warning: read marks will not be saved: {e:#}");
            None
        }
    }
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

fn print_summary(r: &Report) {
    let lines = |c: &Change| -> usize {
        c.before.iter().chain(&c.after).flat_map(|r| &r.changed).map(|l| l.end - l.start + 1).sum()
    };
    println!("{}", r.title);
    println!("{}..{}: {} files, {} changes", &r.base[..12], &r.head[..12], r.files.len(), r.changes.len());
    for c in &r.changes {
        let at = c.after.iter().chain(&c.before).find(|r| !r.changed.is_empty()).expect("changed lines");
        let label = match (&c.label, &c.kind, &c.parent) {
            (None, ..) => "(outside items)".to_owned(),
            (Some(l), Some(k), Some(p)) => format!("{k} {l} in {p}"),
            (Some(l), Some(k), None) => format!("{k} {l}"),
            (Some(l), None, _) => l.clone(),
        };
        println!(
            "  {:<12} {label} at {}:{} ({} lines)",
            c.verdict.name(),
            at.path.display(),
            at.changed[0].start,
            lines(c)
        );
    }
    for s in &r.skipped {
        println!("  skipped {} ({})", s.path.display(), s.reason);
    }
}
