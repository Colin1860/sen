//! Accounting: turn file pairs (and, later, checked claims) into changes that cover
//! every changed line exactly once.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::linediff::{self, Hunk};
use crate::model::{Change, Context, Evidence, FilePair, Kind, Span};

/// Which side of a diff a line is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Side {
    Before,
    After,
}

/// One changed line: side, path and 1-based line number.
pub type LineKey = (Side, PathBuf, usize);

/// Every changed line in `files`, as the line diff sees it.
pub fn changed_lines(files: &[FilePair]) -> BTreeSet<LineKey> {
    let mut out = BTreeSet::new();
    for f in files {
        for h in linediff::hunks(f.before.as_deref(), f.after.as_deref()) {
            if let Some(p) = &f.old_path {
                out.extend(h.before.clone().map(|i| (Side::Before, p.clone(), i + 1)));
            }
            if let Some(p) = &f.new_path {
                out.extend(h.after.clone().map(|i| (Side::After, p.clone(), i + 1)));
            }
        }
    }
    out
}

/// Every line covered by `changes`, with duplicates kept so callers can detect them.
pub fn covered_lines(changes: &[Change]) -> Vec<LineKey> {
    let mut out = Vec::new();
    for c in changes {
        for s in &c.before {
            out.extend(s.lines.clone().map(|i| (Side::Before, s.path.clone(), i)));
        }
        for s in &c.after {
            out.extend(s.lines.clone().map(|i| (Side::After, s.path.clone(), i)));
        }
    }
    out
}

/// Milestone 1: no backend. Each hunk becomes one `Unexplained` change, shown in its whole file.
pub fn account(files: &[FilePair]) -> Vec<Change> {
    let mut changes = Vec::new();
    for f in files {
        let context = whole_files(f);
        for h in linediff::hunks(f.before.as_deref(), f.after.as_deref()) {
            changes.push(unexplained(f, &h, context.clone()));
        }
    }
    sort(&mut changes);
    changes
}

fn unexplained(f: &FilePair, h: &Hunk, context: Context) -> Change {
    Change {
        before: span(f.old_path.as_deref(), &h.before),
        after: span(f.new_path.as_deref(), &h.after),
        kind: Kind::Unexplained,
        evidence: Evidence::None,
        caveats: Vec::new(),
        context,
        label: String::new(),
    }
}

/// A 0-based half-open range as a 1-based span; nothing for an empty range.
fn span(path: Option<&Path>, r: &std::ops::Range<usize>) -> Vec<Span> {
    match path {
        Some(p) if !r.is_empty() => vec![Span { path: p.to_owned(), lines: r.start + 1..=r.end }],
        _ => Vec::new(),
    }
}

fn whole_files(f: &FilePair) -> Context {
    let whole = |path: &Option<PathBuf>, text: &Option<String>| match (path, text) {
        (Some(p), Some(t)) => span(Some(p), &(0..linediff::line_count(t))),
        _ => Vec::new(),
    };
    Context { before: whole(&f.old_path, &f.before), after: whole(&f.new_path, &f.after) }
}

/// Unexplained first, then by position.
fn sort(changes: &mut [Change]) {
    let pos = |c: &Change| {
        let s = c.after.first().or(c.before.first());
        s.map(|s| (s.path.clone(), *s.lines.start()))
    };
    changes.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| pos(a).cmp(&pos(b))));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(old: Option<&str>, new: Option<&str>, before: Option<&str>, after: Option<&str>) -> FilePair {
        FilePair {
            old_path: old.map(PathBuf::from),
            new_path: new.map(PathBuf::from),
            before: before.map(str::to_owned),
            after: after.map(str::to_owned),
        }
    }

    #[test]
    fn edited_line_is_one_unexplained_change_with_whole_file_context() {
        let f = pair(Some("a.rs"), Some("a.rs"), Some("1\n2\n3\n"), Some("1\nX\n3\n"));
        let c = account(&[f]);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].kind, Kind::Unexplained);
        assert_eq!(c[0].before, vec![Span { path: "a.rs".into(), lines: 2..=2 }]);
        assert_eq!(c[0].after, vec![Span { path: "a.rs".into(), lines: 2..=2 }]);
        assert_eq!(c[0].context.after, vec![Span { path: "a.rs".into(), lines: 1..=3 }]);
    }

    #[test]
    fn deleted_file_has_only_before_lines() {
        let f = pair(Some("gone.rs"), None, Some("a\nb\n"), None);
        let c = account(&[f]);
        assert_eq!(c.len(), 1);
        assert!(c[0].after.is_empty() && c[0].context.after.is_empty());
        assert_eq!(c[0].before[0].lines, 1..=2);
    }

    #[test]
    fn pure_rename_has_no_changes() {
        let f = pair(Some("a.rs"), Some("b.rs"), Some("x\n"), Some("x\n"));
        assert!(account(&[f]).is_empty());
    }
}
