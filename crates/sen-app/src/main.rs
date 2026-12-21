//! `sen`: review a GitLab merge request, or a range of commits, in a local git repository.
//! With neither, open the dashboard of past reviews.

mod analysis;
mod effects;
mod impact;
mod notes;
mod server;
mod session;

use std::path::PathBuf;

use clap::{Parser, ValueEnum};
use eyre::{Result, bail};
use sen_core::Change;
use sen_core::account::Grouping;

use crate::analysis::Report;
use crate::session::{Options, Target};

#[derive(Parser)]
#[command(version, about = "Shows what only moved, what only looks different and what needs reading.")]
struct Cli {
    /// A GitLab merge request URL. Run sen in a clone of that project (or pass --repo).
    /// Without it and without --range, sen opens the dashboard of past reviews.
    #[arg(conflicts_with = "range")]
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
    let opts = Options {
        backend: match cli.backend {
            BackendChoice::Sem => Some(std::sync::Arc::new(sen_backend_sem::SemCore::new())),
            BackendChoice::None => None,
        },
        grouping: match cli.group {
            Group::Item => Grouping::Item,
            Group::Hunk => Grouping::Hunk,
        },
    };
    let target = match (&cli.mr, &cli.range) {
        (Some(url), _) => Some(Target::Mr(url.clone())),
        (None, Some(range)) => Some(Target::Range(range.clone())),
        (None, None) => None,
    };
    if cli.json || cli.text {
        let Some(target) = target else { bail!("--json and --text need a merge request URL or --range") };
        let repo = session::open_repo(&cli.repo)?;
        let report = session::analyze(&repo, &target, &opts)?;
        if cli.json {
            serde_json::to_writer_pretty(std::io::stdout().lock(), &report)?;
            println!();
        } else {
            print_summary(&report);
        }
        return Ok(());
    }

    // The store is optional: without it the review still opens, marks last one run.
    let store = match sen_store::Store::open_default() {
        Ok(s) => Some(s),
        Err(e) => {
            eprintln!("warning: sen cannot open its store, so read marks and history are not saved: {e:#}");
            None
        }
    };
    let first = match target {
        Some(target) => {
            let repo = session::open_repo(&cli.repo)?;
            let report = session::analyze(&repo, &target, &opts)?;
            let review = match &store {
                Some(s) => session::remember(s, &repo, &target, &report)
                    .inspect_err(|e| eprintln!("warning: this review is not saved: {e:#}"))
                    .ok(),
                None => None,
            };
            Some(server::Current::new(repo, &report, review)?)
        }
        None => None,
    };
    server::serve(server::Startup { store, opts, first }, cli.port, !cli.no_open)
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
