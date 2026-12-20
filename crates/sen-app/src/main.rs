//! `sen`: review a range of commits in a local git repository.

use std::path::PathBuf;

use eyre::{Result, bail};
use clap::Parser;
use sen_core::{Change, FilePair, Kind};
use sen_repo::{RawChange, Repo, Status};
use serde::Serialize;

#[derive(Parser)]
#[command(version, about = "Shows what only moved, what only looks different and what needs reading.")]
struct Cli {
    /// Commits to compare: `A..B` compares A with B, `A...B` compares their merge base with B.
    #[arg(long)]
    range: String,
    /// Print the full report as JSON.
    #[arg(long)]
    json: bool,
    /// The repository. Defaults to the current directory.
    #[arg(long, default_value = ".")]
    repo: PathBuf,
}

#[derive(Serialize)]
struct Report {
    base: String,
    head: String,
    files: Vec<FileInfo>,
    /// Files that cannot be shown as text, so none of their lines are accounted for.
    skipped: Vec<Skipped>,
    changes: Vec<Change>,
}

#[derive(Serialize)]
struct FileInfo {
    old_path: Option<PathBuf>,
    new_path: Option<PathBuf>,
    status: &'static str,
}

#[derive(Serialize)]
struct Skipped {
    path: PathBuf,
    reason: &'static str,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let repo = Repo::open(&cli.repo)?;
    let (base, head) = resolve_range(&repo, &cli.range)?;
    let raw = repo.changed_files(&base, &head)?;
    let (pairs, skipped) = load_pairs(&repo, &raw)?;
    let report = Report {
        files: raw.iter().map(file_info).collect(),
        changes: sen_core::account(&pairs),
        skipped,
        base,
        head,
    };
    if cli.json {
        serde_json::to_writer_pretty(std::io::stdout().lock(), &report)?;
        println!();
    } else {
        print_summary(&report);
    }
    Ok(())
}

fn resolve_range(repo: &Repo, range: &str) -> Result<(String, String)> {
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

fn print_summary(r: &Report) {
    let lines = |c: &Change| -> usize {
        c.before.iter().chain(&c.after).map(|s| s.lines.clone().count()).sum()
    };
    println!("{}..{}: {} files, {} changes", &r.base[..12], &r.head[..12], r.files.len(), r.changes.len());
    for kind in [Kind::Unexplained, Kind::MovedEdited, Kind::Moved, Kind::Renamed, Kind::Reordered, Kind::Cosmetic] {
        let of_kind: Vec<_> = r.changes.iter().filter(|c| c.kind == kind).collect();
        if !of_kind.is_empty() {
            let n: usize = of_kind.iter().map(|c| lines(c)).sum();
            println!("  {kind:?}: {} changes, {n} lines", of_kind.len());
        }
    }
    for s in &r.skipped {
        println!("  skipped {} ({})", s.path.display(), s.reason);
    }
}
