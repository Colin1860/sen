//! Finding a note's code again on a later version.
//!
//! A note keeps the version, file and lines it was written on, the text of those lines and
//! the item around them. On another version, in this order:
//!
//! 1. Same version: the same lines (`Here`).
//! 2. The same item (name, kind, parent) in the same file: if the text occurs in it exactly
//!    once, there (`Here`, even if code above pushed it down); if not, the item's lines,
//!    marked `Changed`.
//! 3. No such item: the text once in the same file (`Here`).
//! 4. The text once anywhere else at that version (`Moved`).
//! 5. Otherwise `Lost`, shown with its original text.
//!
//! "Once" is the rule throughout: with two candidates, sen never guesses.

use sen_core::{Backend, Item};
use sen_store::Anchor;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum Placement {
    /// The same code in the same file; the lines may have shifted.
    Here { path: String, start: usize, end: usize },
    /// The same code, in another file.
    Moved { path: String, start: usize, end: usize },
    /// The item is still there but the noted lines changed: shown on the whole item.
    Changed { path: String, start: usize, end: usize },
    /// Not found; the note keeps its original text.
    Lost,
}

/// What `place` may look at, all at the version the note is placed on.
pub trait Version {
    /// The version's commit.
    fn commit(&self) -> &str;
    /// A file's text, if it exists and is text.
    fn file(&self, path: &str) -> Option<String>;
    /// The items of a file.
    fn items(&self, path: &str, text: &str) -> Vec<Item>;
    /// Files and 1-based lines that contain `line` (case may differ; callers check).
    fn search(&self, line: &str) -> Vec<(String, usize)>;
}

pub fn place(a: &Anchor, v: &dyn Version) -> Placement {
    if a.commit == v.commit() {
        return Placement::Here { path: a.path.clone(), start: a.start, end: a.end };
    }
    let wanted: Vec<&str> = a.text.lines().collect();
    if wanted.is_empty() {
        return Placement::Lost;
    }
    let at = |path: &str, start: usize| {
        let end = start + wanted.len() - 1;
        if path == a.path {
            Placement::Here { path: path.to_owned(), start, end }
        } else {
            Placement::Moved { path: path.to_owned(), start, end }
        }
    };

    if let Some(text) = v.file(&a.path) {
        let lines: Vec<&str> = text.lines().collect();
        if let Some(name) = &a.item {
            let items = v.items(&a.path, &text);
            let same: Vec<&Item> = items
                .iter()
                .filter(|i| &i.name == name && Some(&i.kind) == a.kind.as_ref() && i.parent == a.parent)
                .collect();
            if let [item] = same[..] {
                return match occurrences(&lines, &wanted, item.start, item.end)[..] {
                    [start] => at(&a.path, start),
                    _ => Placement::Changed { path: a.path.clone(), start: item.start, end: item.end },
                };
            }
        }
        if let [start] = occurrences(&lines, &wanted, 1, lines.len())[..] {
            return at(&a.path, start);
        }
    }

    // Anywhere else: look for the first line that says something, then check the rest.
    let Some((offset, probe)) = wanted.iter().enumerate().find(|(_, l)| !l.trim().is_empty()) else {
        return Placement::Lost;
    };
    let mut found = Vec::new();
    let mut files = std::collections::HashMap::new();
    for (path, line) in v.search(probe.trim()) {
        if path == a.path || line <= offset {
            continue;
        }
        let text = files.entry(path.clone()).or_insert_with(|| v.file(&path));
        let Some(text) = text else { continue };
        let lines: Vec<&str> = text.lines().collect();
        let start = line - offset;
        if matches_at(&lines, &wanted, start) && !found.contains(&(path.clone(), start)) {
            found.push((path, start));
        }
        if found.len() > 1 {
            break;
        }
    }
    match &found[..] {
        [(path, start)] => at(path, *start),
        _ => Placement::Lost,
    }
}

/// A commit of a real repository.
pub struct AtCommit<'a> {
    pub repo: &'a sen_repo::Repo,
    pub commit: &'a sen_repo::Oid,
    pub backend: Option<&'a dyn Backend>,
}

/// Most search hits looked at when looking for a note's lines in other files.
const SEARCH_LIMIT: usize = 200;

impl Version for AtCommit<'_> {
    fn commit(&self) -> &str {
        self.commit.as_str()
    }

    fn file(&self, path: &str) -> Option<String> {
        let bytes = self.repo.file_at(self.commit, std::path::Path::new(path)).ok()??;
        String::from_utf8(bytes).ok().filter(|t| !t.contains('\0'))
    }

    fn items(&self, path: &str, text: &str) -> Vec<Item> {
        self.backend.map(|b| b.items(path, text)).unwrap_or_default()
    }

    fn search(&self, line: &str) -> Vec<(String, usize)> {
        match self.repo.grep_at(self.commit, line, SEARCH_LIMIT) {
            Ok(g) => g.hits.into_iter().map(|h| (h.path.to_string_lossy().into_owned(), h.line)).collect(),
            Err(_) => Vec::new(),
        }
    }
}

/// 1-based starts of `wanted` within lines `from..=to` of `lines`.
fn occurrences(lines: &[&str], wanted: &[&str], from: usize, to: usize) -> Vec<usize> {
    let to = to.min(lines.len());
    if from == 0 || wanted.len() > to + 1 - from.min(to + 1) {
        return Vec::new();
    }
    (from..=to + 1 - wanted.len()).filter(|&s| matches_at(lines, wanted, s)).collect()
}

fn matches_at(lines: &[&str], wanted: &[&str], start: usize) -> bool {
    start >= 1 && lines.get(start - 1..start - 1 + wanted.len()).is_some_and(|got| got == wanted)
}

/// The innermost item around lines `start..=end`.
pub fn innermost(items: &[Item], start: usize, end: usize) -> Option<&Item> {
    items.iter().filter(|i| i.start <= start && end <= i.end).min_by_key(|i| i.end - i.start)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Fake {
        commit: &'static str,
        files: HashMap<&'static str, &'static str>,
        items: HashMap<&'static str, Vec<Item>>,
    }

    impl Version for Fake {
        fn commit(&self) -> &str {
            self.commit
        }
        fn file(&self, path: &str) -> Option<String> {
            self.files.get(path).map(|s| s.to_string())
        }
        fn items(&self, path: &str, _: &str) -> Vec<Item> {
            self.items.get(path).cloned().unwrap_or_default()
        }
        fn search(&self, line: &str) -> Vec<(String, usize)> {
            let mut hits = Vec::new();
            for (p, t) in &self.files {
                for (i, l) in t.lines().enumerate() {
                    if l.to_lowercase().contains(&line.to_lowercase()) {
                        hits.push((p.to_string(), i + 1));
                    }
                }
            }
            hits.sort();
            hits
        }
    }

    fn item(name: &str, start: usize, end: usize) -> Item {
        Item { name: name.into(), kind: "function".into(), parent: None, start, end }
    }

    /// A note on lines 2-3 of `f` in a.rs ("let x = 1;" / "let y = 2;").
    fn anchor() -> Anchor {
        Anchor {
            commit: "old".into(),
            side: sen_store::Side::After,
            path: "a.rs".into(),
            start: 2,
            end: 3,
            text: "    let x = 1;\n    let y = 2;\n".into(),
            item: Some("f".into()),
            kind: Some("function".into()),
            parent: None,
        }
    }

    const F: &str = "fn f() {\n    let x = 1;\n    let y = 2;\n}\n";

    fn version(files: &[(&'static str, &'static str)], items: Vec<(&'static str, Vec<Item>)>) -> Fake {
        Fake { commit: "new", files: files.iter().copied().collect(), items: items.into_iter().collect() }
    }

    #[test]
    fn same_version_same_place() {
        let v = Fake { commit: "old", ..version(&[], vec![]) };
        assert_eq!(place(&anchor(), &v), Placement::Here { path: "a.rs".into(), start: 2, end: 3 });
    }

    #[test]
    fn unchanged_code_stays_here() {
        let v = version(&[("a.rs", F)], vec![("a.rs", vec![item("f", 1, 4)])]);
        assert_eq!(place(&anchor(), &v), Placement::Here { path: "a.rs".into(), start: 2, end: 3 });
    }

    #[test]
    fn lines_shifted_by_code_above() {
        let src = "use x;\n\nfn f() {\n    let x = 1;\n    let y = 2;\n}\n";
        let v = version(&[("a.rs", src)], vec![("a.rs", vec![item("f", 3, 6)])]);
        assert_eq!(place(&anchor(), &v), Placement::Here { path: "a.rs".into(), start: 4, end: 5 });
    }

    #[test]
    fn edited_item_is_changed_not_lost() {
        let src = "fn f() {\n    let x = 10;\n    let y = 2;\n}\n";
        let v = version(&[("a.rs", src)], vec![("a.rs", vec![item("f", 1, 4)])]);
        assert_eq!(place(&anchor(), &v), Placement::Changed { path: "a.rs".into(), start: 1, end: 4 });
    }

    #[test]
    fn same_lines_in_another_item_do_not_count_for_this_one() {
        // `f` was edited; `g` happens to hold the old lines. The note belongs to `f`.
        let src = "fn f() {\n    let x = 10;\n}\nfn g() {\n    let x = 1;\n    let y = 2;\n}\n";
        let v = version(&[("a.rs", src)], vec![("a.rs", vec![item("f", 1, 3), item("g", 4, 7)])]);
        assert_eq!(place(&anchor(), &v), Placement::Changed { path: "a.rs".into(), start: 1, end: 3 });
    }

    #[test]
    fn moved_to_another_file() {
        let v = version(&[("a.rs", "// emptied\n"), ("b.rs", F)], vec![("b.rs", vec![item("f", 1, 4)])]);
        assert_eq!(place(&anchor(), &v), Placement::Moved { path: "b.rs".into(), start: 2, end: 3 });
    }

    #[test]
    fn two_copies_elsewhere_is_lost_not_a_guess() {
        let v = version(&[("a.rs", "\n"), ("b.rs", F), ("c.rs", F)], vec![]);
        assert_eq!(place(&anchor(), &v), Placement::Lost);
    }

    #[test]
    fn deleted_is_lost() {
        let v = version(&[("a.rs", "fn other() {}\n")], vec![("a.rs", vec![item("other", 1, 1)])]);
        assert_eq!(place(&anchor(), &v), Placement::Lost);
    }

    #[test]
    fn innermost_item_around_lines() {
        let items = [item("m", 1, 20), item("f", 3, 8), item("g", 10, 12)];
        assert_eq!(innermost(&items, 4, 5).map(|i| i.name.as_str()), Some("f"));
        assert_eq!(innermost(&items, 7, 11).map(|i| i.name.as_str()), Some("m"));
        assert_eq!(innermost(&items, 21, 22), None);
    }
}
