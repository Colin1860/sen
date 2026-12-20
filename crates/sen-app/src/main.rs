//! `sen`: review a range of commits in a local git repository.

mod analysis;
mod server;

use std::path::PathBuf;

use clap::{Parser, ValueEnum};
use eyre::Result;
use sen_core::Change;
use sen_core::account::Grouping;
use sen_repo::Repo;

use crate::analysis::Report;

#[derive(Parser)]
#[command(version, about = "Shows what only moved, what only looks different and what needs reading.")]
struct Cli {
    /// Commits to compare: `A..B` compares A with B, `A...B` compares their merge base with B.
    #[arg(long)]
    range: String,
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
    let report = analysis::analyze(
        &repo,
        &cli.range,
        backend.as_ref().map(|b| b as &dyn sen_core::Backend),
        grouping,
    )?;
    if cli.json {
        serde_json::to_writer_pretty(std::io::stdout().lock(), &report)?;
        println!();
    } else if cli.text {
        print_summary(&report);
    } else {
        server::serve(repo, report, cli.port, !cli.no_open)?;
    }
    Ok(())
}

fn print_summary(r: &Report) {
    let lines = |c: &Change| -> usize {
        c.before.iter().chain(&c.after).flat_map(|r| &r.changed).map(|l| l.end - l.start + 1).sum()
    };
    println!("{}..{}: {} files, {} changes", &r.base[..12], &r.head[..12], r.files.len(), r.changes.len());
    for c in &r.changes {
        let at = c.after.iter().chain(&c.before).find(|r| !r.changed.is_empty()).expect("changed lines");
        let label = c.label.as_deref().unwrap_or("(outside items)");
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
