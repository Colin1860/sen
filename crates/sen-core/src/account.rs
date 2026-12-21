//! Accounting: turn file pairs and untrusted claims into changes that cover every changed
//! line exactly once.
//!
//! 1. The line diff decides which lines changed. Claims cannot add or remove any.
//! 2. Each claim is checked. Only a passed check gives a kind that needs no reading.
//! 3. Lines go to the innermost claim that covers them; the rest are `Unexplained`, per hunk.
//! 4. Grouping: per item (one change per claim), or split further per hunk.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use crate::check::{self, Compare};
use crate::linediff;
use crate::model::{Caveat, Change, Claim, Evidence, FilePair, Lines, Region, Relation, Rename, Span, Verdict};

/// Which side of a diff a line is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Side {
    Before,
    After,
}

/// One changed line: side, path and 1-based line number.
pub type LineKey = (Side, PathBuf, usize);

/// How changed lines are grouped into changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Grouping {
    /// One change per item (function, type, ...), as the backend found them.
    #[default]
    Item,
    /// As `Item`, then split along diff hunks. Moves across files stay whole.
    Hunk,
}

/// Every changed line in `files`, as the line diff sees it.
pub fn changed_lines(files: &[FilePair]) -> BTreeSet<LineKey> {
    Index::new(files).hunk_of.into_keys().collect()
}

/// Every line covered by `changes`, with duplicates kept so callers can detect them.
pub fn covered_lines(changes: &[Change]) -> Vec<LineKey> {
    let mut out = Vec::new();
    for c in changes {
        for (side, regions) in [(Side::Before, &c.before), (Side::After, &c.after)] {
            for r in regions {
                for l in &r.changed {
                    out.extend(l.iter().map(|i| (side, r.path.clone(), i)));
                }
            }
        }
    }
    out
}

pub fn account(files: &[FilePair], claims: &[Claim], grouping: Grouping) -> Vec<Change> {
    let index = Index::new(files);
    let mut taken: BTreeSet<LineKey> = BTreeSet::new();
    let mut drafts = Vec::new();

    // Lock files and changelogs: one change each, shown whole, whatever the backend says
    // about them.
    for (pair, f) in files.iter().enumerate() {
        let Some((name, kind)) = [&f.new_path, &f.old_path].into_iter().flatten().find_map(|p| whole_file_kind(p))
        else {
            continue;
        };
        let lines: BTreeSet<LineKey> =
            index.hunk_of.iter().filter(|(_, (p, _))| *p == pair).map(|(k, _)| k.clone()).collect();
        if lines.is_empty() {
            continue;
        }
        taken.extend(lines.iter().cloned());
        let verdict = Verdict::Unexplained { claimed: None };
        let label = Some(Label { name: name.to_owned(), kind: Some(kind.into()), parent: None });
        drafts.push(Draft { lines, frames: index.whole_files(pair), verdict, label, keep_whole: true });
    }

    let mut checked: Vec<(&Claim, Verdict)> = claims.iter().filter_map(|c| index.verify(c).map(|v| (c, v))).collect();
    // Innermost first: a method's own claim wins over its impl block's.
    checked.sort_by_key(|(c, _)| c.before.iter().chain(&c.after).map(|s| s.lines.clone().count()).sum::<usize>());

    for (claim, verdict) in checked {
        let mut lines = BTreeSet::new();
        for (side, spans) in [(Side::Before, &claim.before), (Side::After, &claim.after)] {
            for s in spans {
                for i in s.lines.clone() {
                    let key = (side, s.path.clone(), i);
                    if index.hunk_of.contains_key(&key) && !taken.contains(&key) {
                        lines.insert(key);
                    }
                }
            }
        }
        // A claim nothing could check, left with only blank and comment lines (its real lines
        // went to claims inside it), would make a change that needs reading out of nothing.
        // Those lines are left for the rules for leftovers below. With real code, its comments
        // stay with it: a comment often explains the change next to it.
        let unchecked = matches!(verdict, Verdict::Unexplained { .. });
        if lines.is_empty() || (unchecked && index.all_trivia(&lines)) {
            continue;
        }
        taken.extend(lines.iter().cloned());
        let label = (!claim.label.is_empty()).then(|| Label {
            name: claim.label.clone(),
            kind: claim.kind.clone(),
            parent: claim.parent.clone(),
        });
        drafts.push(Draft {
            lines,
            frames: (claim.before.clone(), claim.after.clone()),
            verdict,
            label,
            keep_whole: false,
        });
    }

    // Leftovers: unexplained, one change per hunk, shown in the whole file.
    let mut by_hunk: BTreeMap<(usize, usize), BTreeSet<LineKey>> = BTreeMap::new();
    for (key, hunk) in &index.hunk_of {
        if !taken.contains(key) {
            by_hunk.entry(*hunk).or_default().insert(key.clone());
        }
    }
    for ((pair, hunk), lines) in by_hunk {
        let whole_hunk = lines.len() == index.hunk_size(pair, hunk);
        let trivia = !whole_hunk && index.all_trivia(&lines);
        // Blank and comment lines next to a change that needs reading go with it: the blank
        // line above an added function belongs to that function's change.
        if trivia
            && let Some(d) = drafts.iter_mut().find(|d| {
                d.verdict.needs_reading()
                    && !d.keep_whole
                    && d.lines.iter().any(|k| index.hunk_of.get(k) == Some(&(pair, hunk)))
            })
        {
            d.absorb(lines);
            continue;
        }
        let cosmetic = if whole_hunk { index.hunk_is_cosmetic(pair, hunk) } else { trivia };
        let verdict = if cosmetic {
            Verdict::Cosmetic { evidence: Evidence::SameTokens, caveats: Vec::new() }
        } else {
            Verdict::Unexplained { claimed: None }
        };
        drafts.push(Draft { lines, frames: index.whole_files(pair), verdict, label: None, keep_whole: false });
    }

    if grouping == Grouping::Hunk {
        drafts = drafts.into_iter().flat_map(|d| index.split_per_hunk(d)).collect();
    }
    let mut changes: Vec<Change> = drafts.into_iter().map(Draft::into_change).collect();
    add_hints(&index, &mut changes);
    mark_tests(&index, &mut changes);
    sort(&mut changes);
    changes
}

/// Marks changes to test code, judged on the newer side when there is one.
fn mark_tests(index: &Index, changes: &mut [Change]) {
    for c in changes.iter_mut() {
        let (side, region) = match (c.after.first(), c.before.first()) {
            (Some(r), _) => (Side::After, r),
            (None, Some(r)) => (Side::Before, r),
            (None, None) => continue,
        };
        let text = index.file_text(side, &region.path);
        if let Some(why) = crate::testcode::why_test(&region.path, text, Some(&region.item)) {
            c.hints.push(crate::model::Hint::Test { why });
        }
    }
}

/// A file's `use` items: first and last line and text. `None` if not Rust or not parsed.
type UseItems = Option<Vec<(usize, usize, String)>>;

/// Facts for changes that need reading. For now: only imports changed.
fn add_hints(index: &Index, changes: &mut [Change]) {
    let mut uses: HashMap<(Side, PathBuf), UseItems> = HashMap::new();
    for c in changes.iter_mut().filter(|c| c.verdict.needs_reading()) {
        let mut sides: [Vec<String>; 2] = [Vec::new(), Vec::new()];
        let mut only_imports = true;
        for (side, regions, out) in [(Side::Before, &c.before, 0), (Side::After, &c.after, 1)] {
            for r in regions {
                let items = uses
                    .entry((side, r.path.clone()))
                    .or_insert_with(|| {
                        let text = index.file_text(side, &r.path)?;
                        check::language_of(&r.path)?.import_items(text)
                    })
                    .as_ref();
                let Some(items) = items else {
                    only_imports = false;
                    break;
                };
                for l in r.changed.iter().flat_map(|l| l.iter()) {
                    match items.iter().find(|(s, e, _)| (*s..=*e).contains(&l)) {
                        Some((_, _, text)) if !sides[out].contains(text) => sides[out].push(text.clone()),
                        Some(_) => {}
                        None if index.is_trivia(&(side, r.path.clone(), l)) => {}
                        None => only_imports = false,
                    }
                }
            }
        }
        let [mut removed, mut added] = sides;
        if !only_imports || (removed.is_empty() && added.is_empty()) {
            continue;
        }
        let both: Vec<String> = removed.iter().filter(|t| added.contains(t)).cloned().collect();
        removed.retain(|t| !both.contains(t));
        added.retain(|t| !both.contains(t));
        c.hints.push(crate::model::Hint::ImportsOnly { removed, added });
    }
    for c in changes.iter_mut().filter(|c| c.verdict == Verdict::MovedEdited) {
        if let Some(hint) = edited_in_move(index, c) {
            c.hints.push(hint);
        }
    }
}

/// For a change that moved and was edited: a line diff of its moved lines, old copy against
/// new copy, so the edit can be shown inside the move.
fn edited_in_move(index: &Index, c: &Change) -> Option<crate::model::Hint> {
    let ([b], [a]) = (c.before.as_slice(), c.after.as_slice()) else { return None };
    // The moved lines of one side, in order, with their file line numbers.
    let lines_of = |side: Side, r: &Region| -> Option<(String, Vec<usize>)> {
        let all: Vec<&str> = index.file_text(side, &r.path)?.lines().collect();
        let numbers: Vec<usize> = r.changed.iter().flat_map(|l| l.iter()).collect();
        let text: String = numbers.iter().map(|&n| format!("{}\n", all.get(n - 1).copied().unwrap_or(""))).collect();
        Some((text, numbers))
    };
    let (bt, bn) = lines_of(Side::Before, b)?;
    let (at, an) = lines_of(Side::After, a)?;
    let mut before = Vec::new();
    let mut after = Vec::new();
    for h in crate::linediff::hunks(Some(&bt), Some(&at)) {
        before.extend(h.before.filter_map(|i| bn.get(i).copied()));
        after.extend(h.after.filter_map(|i| an.get(i).copied()));
    }
    Some(crate::model::Hint::EditedInMove { before: runs(&before), after: runs(&after) })
}

/// Name, kind and parent of the item a change belongs to.
#[derive(Clone)]
struct Label {
    name: String,
    kind: Option<String>,
    parent: Option<String>,
}

/// A change before its regions are built: its lines, and the items they are shown in.
struct Draft {
    lines: BTreeSet<LineKey>,
    /// Items per side (before, after). Lines go to the first item that contains them.
    frames: (Vec<Span>, Vec<Span>),
    verdict: Verdict,
    label: Option<Label>,
    /// Never split per hunk (lock files, changelogs).
    keep_whole: bool,
}

impl Draft {
    /// Takes in more lines, growing a frame they touch so they show inside it.
    fn absorb(&mut self, lines: BTreeSet<LineKey>) {
        for key in &lines {
            let (side, path, l) = key;
            let frames = if *side == Side::Before { &mut self.frames.0 } else { &mut self.frames.1 };
            if frames.iter().any(|f| &f.path == path && f.lines.contains(l)) {
                continue;
            }
            // Lines come in order, so a run of blank lines grows the frame one at a time.
            let near = frames
                .iter_mut()
                .filter(|f| &f.path == path)
                .min_by_key(|f| if l < f.lines.start() { f.lines.start() - l } else { l - f.lines.end() });
            if let Some(f) = near {
                f.lines = *l.min(f.lines.start())..=*l.max(f.lines.end());
            }
        }
        self.lines.extend(lines);
    }

    fn into_change(self) -> Change {
        let side = |side: Side, frames: &[Span]| -> Vec<Region> {
            let mut rest: BTreeSet<(PathBuf, usize)> =
                self.lines.iter().filter(|(s, ..)| *s == side).map(|(_, p, l)| (p.clone(), *l)).collect();
            let mut regions = Vec::new();
            for f in frames {
                let item = Lines { start: *f.lines.start(), end: *f.lines.end() };
                let mine: Vec<usize> =
                    rest.iter().filter(|(p, l)| *p == f.path && item.contains(*l)).map(|(_, l)| *l).collect();
                for l in &mine {
                    rest.remove(&(f.path.clone(), *l));
                }
                regions.push(Region { path: f.path.clone(), item, changed: runs(&mine) });
            }
            // Lines outside every frame (should not happen): shown on their own.
            let mut by_path: BTreeMap<PathBuf, Vec<usize>> = BTreeMap::new();
            for (p, l) in rest {
                by_path.entry(p).or_default().push(l);
            }
            for (path, ls) in by_path {
                for run in runs(&ls) {
                    regions.push(Region { path: path.clone(), item: run, changed: vec![run] });
                }
            }
            regions
        };
        Change {
            before: side(Side::Before, &self.frames.0),
            after: side(Side::After, &self.frames.1),
            kind: self.label.as_ref().and_then(|l| l.kind.clone()),
            parent: self.label.as_ref().and_then(|l| l.parent.clone()),
            label: self.label.map(|l| l.name),
            verdict: self.verdict,
            hints: Vec::new(),
        }
    }
}

/// Sorted line numbers as contiguous runs.
fn runs(lines: &[usize]) -> Vec<Lines> {
    let mut out: Vec<Lines> = Vec::new();
    for &l in lines {
        match out.last_mut() {
            Some(r) if r.end + 1 == l => r.end = l,
            _ => out.push(Lines { start: l, end: l }),
        }
    }
    out
}

struct Index<'a> {
    files: &'a [FilePair],
    /// Path to (file pair index, lines incl. line ends), per side.
    old: HashMap<&'a Path, (usize, Vec<&'a str>)>,
    new: HashMap<&'a Path, (usize, Vec<&'a str>)>,
    /// Every changed line, with the (file pair, hunk) it belongs to.
    hunk_of: BTreeMap<LineKey, (usize, usize)>,
    /// The hunks of each file pair.
    hunks: Vec<Vec<linediff::Hunk>>,
    /// Per file pair, before and after: for Rust, the lines that are only whitespace or plain
    /// comments, outside any literal.
    trivia: Vec<[Option<BTreeSet<usize>>; 2]>,
}

impl<'a> Index<'a> {
    fn new(files: &'a [FilePair]) -> Self {
        let mut index = Index {
            files,
            old: HashMap::new(),
            new: HashMap::new(),
            hunk_of: BTreeMap::new(),
            hunks: Vec::new(),
            trivia: Vec::new(),
        };
        for (fi, f) in files.iter().enumerate() {
            if let (Some(p), Some(t)) = (&f.old_path, &f.before) {
                index.old.insert(p, (fi, t.split_inclusive('\n').collect()));
            }
            if let (Some(p), Some(t)) = (&f.new_path, &f.after) {
                index.new.insert(p, (fi, t.split_inclusive('\n').collect()));
            }
            let hunks = linediff::hunks(f.before.as_deref(), f.after.as_deref());
            for (hi, h) in hunks.iter().enumerate() {
                if let Some(p) = &f.old_path {
                    for i in h.before.clone() {
                        index.hunk_of.insert((Side::Before, p.clone(), i + 1), (fi, hi));
                    }
                }
                if let Some(p) = &f.new_path {
                    for i in h.after.clone() {
                        index.hunk_of.insert((Side::After, p.clone(), i + 1), (fi, hi));
                    }
                }
            }
            let trivia = |path: &Option<PathBuf>, text: &Option<String>| match (path, text) {
                (Some(p), Some(t)) if !hunks.is_empty() => check::language_of(p)?.trivia_lines(t),
                _ => None,
            };
            index.trivia.push([trivia(&f.old_path, &f.before), trivia(&f.new_path, &f.after)]);
            index.hunks.push(hunks);
        }
        index
    }

    /// A changed line that is only whitespace or a plain comment, where the language says so.
    fn is_trivia(&self, key: &LineKey) -> bool {
        let Some((pair, _)) = self.hunk_of.get(key) else { return false };
        let side = if key.0 == Side::Before { 0 } else { 1 };
        self.trivia[*pair][side].as_ref().is_some_and(|t| t.contains(&key.2))
    }

    fn hunk_size(&self, pair: usize, hunk: usize) -> usize {
        let h = &self.hunks[pair][hunk];
        let f = &self.files[pair];
        f.old_path.as_ref().map_or(0, |_| h.before.len()) + f.new_path.as_ref().map_or(0, |_| h.after.len())
    }

    /// Every line is whitespace or a plain comment, outside any literal, on its side.
    /// Used for leftovers of a hunk that a claim took part of.
    fn all_trivia(&self, lines: &BTreeSet<LineKey>) -> bool {
        lines.iter().all(|k| self.is_trivia(k))
    }

    /// Applying only this hunk to the old file leaves its tokens unchanged, so the hunk changes
    /// nothing but whitespace or comments. Lexing whole files keeps a blank line inside a
    /// string literal from passing.
    fn hunk_is_cosmetic(&self, pair: usize, hunk: usize) -> bool {
        let f = &self.files[pair];
        let (Some(op), Some(np), Some(before), Some(after)) = (&f.old_path, &f.new_path, &f.before, &f.after) else {
            return false;
        };
        let Some(lang) = check::common_language(op, np) else {
            return false;
        };
        let h = &self.hunks[pair][hunk];
        let old: Vec<&str> = before.split_inclusive('\n').collect();
        let new: Vec<&str> = after.split_inclusive('\n').collect();
        let patched: String =
            old[..h.before.start].iter().chain(&new[h.after.clone()]).chain(&old[h.before.end..]).copied().collect();
        lang.same_file_tokens(before, &patched)
    }

    fn side(&self, side: Side) -> &HashMap<&'a Path, (usize, Vec<&'a str>)> {
        match side {
            Side::Before => &self.old,
            Side::After => &self.new,
        }
    }

    /// The text of a span, or `None` if the span is not inside a file on that side.
    fn text(&self, side: Side, s: &Span) -> Option<String> {
        let (_, lines) = self.side(side).get(s.path.as_path())?;
        let (start, end) = (*s.lines.start(), *s.lines.end());
        if start == 0 || start > end || end > lines.len() {
            return None;
        }
        Some(lines[start - 1..end].concat())
    }

    fn file_text(&self, side: Side, path: &Path) -> Option<&'a str> {
        let (fi, _) = self.side(side).get(path)?;
        let f = &self.files[*fi];
        match side {
            Side::Before => f.before.as_deref(),
            Side::After => f.after.as_deref(),
        }
    }

    fn has_changed_line(&self, side: Side, spans: &[Span]) -> bool {
        spans.iter().any(|s| s.lines.clone().any(|i| self.hunk_of.contains_key(&(side, s.path.clone(), i))))
    }

    /// Checks a claim. `None`: the claim is malformed and ignored.
    fn verify(&self, claim: &Claim) -> Option<Verdict> {
        if claim.before.is_empty() && claim.after.is_empty() {
            return None;
        }
        for (side, spans) in [(Side::Before, &claim.before), (Side::After, &claim.after)] {
            for s in spans {
                self.text(side, s)?;
            }
        }
        let unchecked = Verdict::Unexplained { claimed: Some(claim.relation) };
        let ([b], [a]) = (claim.before.as_slice(), claim.after.as_slice()) else {
            return Some(unchecked);
        };
        if !matches!(
            claim.relation,
            Relation::Same | Relation::Moved | Relation::Renamed | Relation::Reordered | Relation::Edited
        ) {
            return Some(unchecked);
        }
        // A pairing with an unchanged side would hide a real deletion or addition.
        if !self.has_changed_line(Side::Before, &claim.before) || !self.has_changed_line(Side::After, &claim.after) {
            return Some(unchecked);
        }
        let moved = b.path != a.path || matches!(claim.relation, Relation::Moved | Relation::Reordered);
        let fallback = if moved { Verdict::MovedEdited } else { unchecked };
        // Languages without checks: nothing is taken on trust.
        let Some(lang) = check::common_language(&b.path, &a.path) else {
            return Some(fallback);
        };
        let (bt, at) = (self.text(Side::Before, b)?, self.text(Side::After, a)?);
        // Only whole items: a moved `}` line can change what a block contains.
        if !lang.is_whole_item(&bt) || !lang.is_whole_item(&at) {
            return Some(fallback);
        }
        let mut pairs: Vec<(String, String)> = Vec::new();
        let mut v = if bt == at {
            let (evidence, caveats) = (Evidence::SameText, Vec::new());
            if claim.relation == Relation::Reordered {
                Verdict::Reordered { evidence, caveats }
            } else {
                Verdict::Moved { evidence, caveats }
            }
        } else {
            match lang.compare(&bt, &at) {
                Compare::SameTokens if moved => Verdict::Moved { evidence: Evidence::SameTokens, caveats: Vec::new() },
                Compare::SameTokens => Verdict::Cosmetic { evidence: Evidence::SameTokens, caveats: Vec::new() },
                Compare::Renamed { renames, in_macro } => {
                    pairs = renames.clone();
                    Verdict::Renamed {
                        renames: renames.into_iter().map(|(before, after)| Rename { before, after }).collect(),
                        caveats: if in_macro { vec![Caveat::InsideMacro] } else { Vec::new() },
                    }
                }
                Compare::Different => return Some(fallback),
            }
        };
        let imports = match (self.file_text(Side::Before, &b.path), self.file_text(Side::After, &a.path)) {
            (Some(fb), Some(fa)) => lang.check_imports(&bt, (fb, &b.path), (fa, &a.path), &pairs),
            _ => None,
        };
        let caveats = v.caveats_mut().expect("a checked verdict");
        match imports {
            None => caveats.push(Caveat::ImportsUnknown),
            Some(c) => {
                if !c.changed.is_empty() {
                    caveats.push(Caveat::ImportsChanged(c.changed));
                }
                if c.globs_changed {
                    caveats.push(Caveat::GlobImportsChanged);
                }
                if c.relative_paths_moved {
                    caveats.push(Caveat::RelativePathsMoved);
                }
            }
        }
        caveats.sort();
        Some(v)
    }

    fn whole_files(&self, pair: usize) -> (Vec<Span>, Vec<Span>) {
        let f = &self.files[pair];
        let whole = |path: &Option<PathBuf>, text: &Option<String>| match (path, text) {
            (Some(p), Some(t)) if linediff::line_count(t) > 0 => {
                vec![Span { path: p.clone(), lines: 1..=linediff::line_count(t) }]
            }
            _ => Vec::new(),
        };
        (whole(&f.old_path, &f.before), whole(&f.new_path, &f.after))
    }

    /// Splits a draft along hunks, unless its lines span several file pairs (a move).
    fn split_per_hunk(&self, d: Draft) -> Vec<Draft> {
        let hunks: BTreeSet<(usize, usize)> = d.lines.iter().filter_map(|k| self.hunk_of.get(k).copied()).collect();
        let pairs: BTreeSet<usize> = hunks.iter().map(|(p, _)| *p).collect();
        if d.keep_whole || hunks.len() <= 1 || pairs.len() > 1 {
            return vec![d];
        }
        hunks
            .into_iter()
            .map(|h| Draft {
                lines: d.lines.iter().filter(|k| self.hunk_of.get(*k) == Some(&h)).cloned().collect(),
                frames: d.frames.clone(),
                verdict: d.verdict.clone(),
                label: d.label.clone(),
                keep_whole: false,
            })
            .collect()
    }
}

/// Dependency lock files, by file name.
const LOCK_FILES: &[&str] = &[
    "Cargo.lock",
    "flake.lock",
    "poetry.lock",
    "uv.lock",
    "Pipfile.lock",
    "package-lock.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "Gemfile.lock",
    "composer.lock",
    "go.sum",
];

/// Changelogs, by file name in any case: `CHANGELOG.md`, `NEWS`. Only prose files, so a
/// `changes.rs` stays code.
const CHANGELOGS: &[&str] = &["changelog", "changes", "history", "news", "releases", "release_notes", "release-notes"];
const PROSE: &[&str] = &["", "md", "markdown", "rst", "txt", "adoc", "org"];

/// Files that make one change of their own, whole: their name and the kind of change.
pub fn whole_file_kind(p: &Path) -> Option<(&str, &'static str)> {
    let name = p.file_name()?.to_str()?;
    if LOCK_FILES.contains(&name) {
        return Some((name, "lock file"));
    }
    let (stem, ext) = name.split_once('.').unwrap_or((name, ""));
    let prose = PROSE.contains(&ext.to_ascii_lowercase().as_str());
    (prose && CHANGELOGS.contains(&stem.to_ascii_lowercase().as_str())).then_some((name, "changelog"))
}

/// What needs reading first, then by kind, then by position.
fn sort(changes: &mut [Change]) {
    let pos = |c: &Change| {
        let r = c.after.iter().chain(&c.before).find(|r| !r.changed.is_empty());
        r.map(|r| (r.path.clone(), r.changed[0].start))
    };
    changes.sort_by_key(|c| (c.verdict.rank(), pos(c)));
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

    fn span(p: &str, l: std::ops::RangeInclusive<usize>) -> Span {
        Span { path: p.into(), lines: l }
    }

    fn claim(before: Vec<Span>, after: Vec<Span>, relation: Relation) -> Claim {
        Claim { before, after, relation, label: "x".into(), kind: None, parent: None }
    }

    #[test]
    fn no_claims_one_unexplained_change_per_hunk() {
        let f = pair(Some("a.rs"), Some("a.rs"), Some("1\n2\n3\n"), Some("1\nX\n3\n"));
        let c = account(&[f], &[], Grouping::Item);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].verdict, Verdict::Unexplained { claimed: None });
        let whole = Lines { start: 1, end: 3 };
        let two = Lines { start: 2, end: 2 };
        assert_eq!(c[0].before, vec![Region { path: "a.rs".into(), item: whole, changed: vec![two] }]);
        assert_eq!(c[0].after, vec![Region { path: "a.rs".into(), item: whole, changed: vec![two] }]);
    }

    #[test]
    fn edit_inside_a_move_is_marked() {
        let f1 = pair(
            Some("a.rs"),
            Some("a.rs"),
            Some("fn keep() {}\n\nfn mv() {\n    one();\n    two();\n    three();\n}\n"),
            Some("fn keep() {}\n"),
        );
        let f2 = pair(
            Some("b.rs"),
            Some("b.rs"),
            Some("fn other() {}\n"),
            Some("fn other() {}\n\nfn mv() {\n    one();\n    TWO();\n    three();\n}\n"),
        );
        let claims = [claim(vec![span("a.rs", 3..=7)], vec![span("b.rs", 3..=7)], Relation::Moved)];
        let c = account(&[f1, f2], &claims, Grouping::Item);
        let moved = c.iter().find(|c| c.verdict == Verdict::MovedEdited).expect("moved and edited");
        assert_eq!(
            moved.hints,
            [crate::model::Hint::EditedInMove {
                before: vec![Lines { start: 5, end: 5 }],
                after: vec![Lines { start: 5, end: 5 }]
            }]
        );
    }

    #[test]
    fn moved_function_across_files_is_moved_with_import_caveat() {
        let f1 = pair(
            Some("a.rs"),
            Some("a.rs"),
            Some("use std::time::Instant;\n\nfn keep() {}\n\nfn mv() {\n    Instant::now();\n}\n"),
            Some("use std::time::Instant;\n\nfn keep() {}\n"),
        );
        let f2 = pair(
            Some("b.rs"),
            Some("b.rs"),
            Some("fn other() {}\n"),
            Some("use tokio::time::Instant;\n\nfn other() {}\n\nfn mv() {\n    Instant::now();\n}\n"),
        );
        let claims = [claim(vec![span("a.rs", 5..=7)], vec![span("b.rs", 5..=7)], Relation::Moved)];
        let c = account(&[f1, f2], &claims, Grouping::Item);
        let moved: Vec<_> = c.iter().filter(|c| matches!(c.verdict, Verdict::Moved { .. })).collect();
        assert_eq!(moved.len(), 1);
        let Verdict::Moved { evidence, caveats } = &moved[0].verdict else { unreachable!() };
        assert_eq!(*evidence, Evidence::SameText);
        assert!(matches!(&caveats[..], [Caveat::ImportsChanged(v)] if v[0].name == "Instant"));
        assert_eq!(moved[0].before[0].item, Lines { start: 5, end: 7 });
        assert_eq!(moved[0].after[0].path, PathBuf::from("b.rs"));
        // The new `use` line and the blank lines stay unexplained.
        assert!(c.iter().any(|c| c.verdict.needs_reading()));
    }

    #[test]
    fn reflow_is_cosmetic() {
        let f = pair(
            Some("a.rs"),
            Some("a.rs"),
            Some("fn f(a: u8, b: u8) {}\n"),
            Some("fn f(\n    a: u8,\n    b: u8,\n) {}\n"),
        );
        let claims = [claim(vec![span("a.rs", 1..=1)], vec![span("a.rs", 1..=4)], Relation::Edited)];
        let c = account(&[f], &claims, Grouping::Item);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].verdict, Verdict::Cosmetic { evidence: Evidence::SameTokens, caveats: vec![] });
    }

    #[test]
    fn pairing_with_an_unchanged_copy_does_not_hide_a_deletion() {
        // Two identical functions; one is deleted. A claim pairs it with the one that stays.
        let f = pair(Some("a.rs"), Some("a.rs"), Some("fn f() {}\nfn f() {}\n"), Some("fn f() {}\n"));
        let claims = [claim(vec![span("a.rs", 2..=2)], vec![span("a.rs", 1..=1)], Relation::Moved)];
        let c = account(&[f], &claims, Grouping::Item);
        assert!(c.iter().all(|c| c.verdict.needs_reading()));
    }

    #[test]
    fn moved_closing_brace_is_not_a_move() {
        let f = pair(
            Some("a.rs"),
            Some("a.rs"),
            Some("fn f() {\n    a();\n}\nb();\n"),
            Some("fn f() {\n    a();\nb();\n}\n"),
        );
        let claims = [claim(vec![span("a.rs", 3..=3)], vec![span("a.rs", 4..=4)], Relation::Moved)];
        let c = account(&[f], &claims, Grouping::Item);
        assert!(c.iter().all(|c| c.verdict.needs_reading()));
    }

    #[test]
    fn blank_and_comment_lines_outside_items_are_cosmetic() {
        let f = pair(
            Some("a.rs"),
            Some("a.rs"),
            Some("fn a() {}\nfn b() {}\n"),
            Some("fn a() {}\n\n// b does nothing\nfn b() {}\n"),
        );
        let c = account(&[f], &[], Grouping::Item);
        assert_eq!(c.len(), 1);
        assert!(matches!(c[0].verdict, Verdict::Cosmetic { .. }));
    }

    #[test]
    fn blank_line_above_an_added_function_goes_with_it() {
        // A module gains a function and a blank line above it. The backend claims the module
        // as edited and the function as added; neither can be checked. The blank line must
        // not become a change of its own.
        let before = "mod m {\n    fn a() {}\n}\n";
        let after = "mod m {\n    fn a() {}\n\n    fn b() {}\n}\n";
        let f = pair(Some("a.rs"), Some("a.rs"), Some(before), Some(after));
        let claims = [
            claim(vec![span("a.rs", 1..=3)], vec![span("a.rs", 1..=5)], Relation::Edited),
            claim(vec![], vec![span("a.rs", 4..=4)], Relation::Added),
        ];
        let c = account(&[f], &claims, Grouping::Item);
        assert_eq!(c.len(), 1, "{c:#?}");
        assert_eq!(c[0].verdict, Verdict::Unexplained { claimed: Some(Relation::Added) });
        assert_eq!(c[0].after[0].item, Lines { start: 3, end: 4 });
        assert_eq!(c[0].after[0].changed, [Lines { start: 3, end: 4 }]);
    }

    #[test]
    fn comment_stays_with_the_code_it_explains() {
        // A new comment above a function whose signature changed, separated from it by an
        // unchanged attribute: one change, not a cosmetic one for the comment.
        let before = "/// Doc.\n#[must_use]\npub fn f() {}\n";
        let after = "/// Doc.\n// NOTE: private, see below\n#[must_use]\nfn f() {}\n";
        let f = pair(Some("a.rs"), Some("a.rs"), Some(before), Some(after));
        let claims = [claim(vec![span("a.rs", 1..=3)], vec![span("a.rs", 1..=4)], Relation::Edited)];
        let c = account(&[f], &claims, Grouping::Item);
        assert_eq!(c.len(), 1, "{c:#?}");
        assert!(c[0].verdict.needs_reading());
        assert_eq!(c[0].after[0].changed, [Lines { start: 2, end: 2 }, Lines { start: 4, end: 4 }]);
    }

    #[test]
    fn import_only_change_says_so() {
        let before = "mod tests {\n    use a::b;\n    use c::{d, e};\n\n    fn t() {}\n}\n";
        let after = "mod tests {\n    use a::b;\n    use x::y;\n    use c::{d, e,\n        f};\n\n    fn t() {}\n}\n";
        let f = pair(Some("a.rs"), Some("a.rs"), Some(before), Some(after));
        let claims = [claim(vec![span("a.rs", 1..=6)], vec![span("a.rs", 1..=8)], Relation::Edited)];
        let c = account(&[f], &claims, Grouping::Item);
        assert_eq!(c.len(), 1, "{c:#?}");
        assert!(c[0].verdict.needs_reading());
        assert_eq!(
            c[0].hints,
            [crate::model::Hint::ImportsOnly {
                removed: vec!["use c::{d, e};".into()],
                added: vec!["use x::y;".into(), "use c::{d, e, f};".into()],
            }]
        );
    }

    #[test]
    fn code_change_gets_no_import_hint() {
        let before = "use a::b;\nfn f() { 1; }\n";
        let after = "use a::c;\nfn f() { 2; }\n";
        let f = pair(Some("a.rs"), Some("a.rs"), Some(before), Some(after));
        let c = account(&[f], &[], Grouping::Item);
        assert!(c.iter().all(|c| c.hints.is_empty()), "{c:#?}");
    }

    #[test]
    fn blank_line_alone_in_an_edited_item_is_cosmetic() {
        let before = "fn f() {\n    a();\n    b();\n}\n";
        let after = "fn f() {\n    a();\n\n    b();\n}\n";
        let f = pair(Some("a.rs"), Some("a.rs"), Some(before), Some(after));
        let claims = [claim(vec![span("a.rs", 1..=4)], vec![span("a.rs", 1..=5)], Relation::Edited)];
        let c = account(&[f], &claims, Grouping::Item);
        assert_eq!(c.len(), 1);
        assert!(!c[0].verdict.needs_reading(), "{:?}", c[0].verdict);
    }

    #[test]
    fn blank_line_inside_a_string_is_not_cosmetic() {
        let f = pair(Some("a.rs"), Some("a.rs"), Some("m! { \"a\nb\" }\n"), Some("m! { \"a\n\nb\" }\n"));
        let c = account(&[f], &[], Grouping::Item);
        assert!(c.iter().all(|c| c.verdict.needs_reading()));
    }

    #[test]
    fn lock_file_is_one_change_whatever_the_claims() {
        let before = "[[package]]\nname = \"a\"\n\n[[package]]\nname = \"b\"\n";
        let after = "[[package]]\nname = \"A\"\n\n[[package]]\nname = \"B\"\n";
        let f = pair(Some("Cargo.lock"), Some("Cargo.lock"), Some(before), Some(after));
        let claims = [claim(vec![span("Cargo.lock", 1..=2)], vec![span("Cargo.lock", 1..=2)], Relation::Same)];
        let c = account(&[f], &claims, Grouping::Hunk);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].label.as_deref(), Some("Cargo.lock"));
        assert_eq!(c[0].verdict, Verdict::Unexplained { claimed: None });
        assert_eq!(c[0].after[0].item, Lines { start: 1, end: 5 });
    }

    #[test]
    fn changelog_is_one_change() {
        let before = "# Changelog\n\n## [0.2.0]\n- b\n\n## [0.1.0]\n- a\n";
        let after = "# Changelog\n\n## [0.3.0]\n- c\n\n## [0.2.0]\n- b, fixed\n\n## [0.1.0]\n- a\n";
        let f = pair(Some("CHANGELOG.md"), Some("CHANGELOG.md"), Some(before), Some(after));
        let claims = [
            claim(vec![span("CHANGELOG.md", 3..=4)], vec![span("CHANGELOG.md", 6..=7)], Relation::Edited),
            claim(vec![], vec![span("CHANGELOG.md", 3..=4)], Relation::Added),
        ];
        let c = account(&[f], &claims, Grouping::Item);
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].label.as_deref(), c[0].kind.as_deref()), (Some("CHANGELOG.md"), Some("changelog")));
        for name in ["NEWS", "docs/changes.rst", "History.txt", "RELEASE_NOTES.md"] {
            assert_eq!(whole_file_kind(Path::new(name)).map(|k| k.1), Some("changelog"), "{name}");
        }
        for name in ["src/changes.rs", "history.py", "news.yaml"] {
            assert_eq!(whole_file_kind(Path::new(name)), None, "{name}");
        }
    }

    #[test]
    fn hunk_grouping_splits_an_item_but_not_a_move() {
        let before = "fn f() {\n    a();\n    b();\n    c();\n    d();\n}\n";
        let after = "fn f() {\n    A();\n    b();\n    c();\n    D();\n}\n";
        let f = pair(Some("a.rs"), Some("a.rs"), Some(before), Some(after));
        let claims = [claim(vec![span("a.rs", 1..=6)], vec![span("a.rs", 1..=6)], Relation::Edited)];
        assert_eq!(account(std::slice::from_ref(&f), &claims, Grouping::Item).len(), 1);
        assert_eq!(account(&[f], &claims, Grouping::Hunk).len(), 2);
    }
}
