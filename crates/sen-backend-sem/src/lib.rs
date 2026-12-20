//! Backend adapter for sem-core. No sem_core type may leave this crate.
//!
//! Entities of all files are pooled before matching, so a function moved between two
//! existing files is found as a move. `compute_semantic_diff` matches per file and would
//! report it as deleted plus added.

use sem_core::model::change::{ChangeType, SemanticChange};
use sem_core::model::identity::match_entities;
use sem_core::parser::plugins::create_default_registry;
use sem_core::parser::registry::ParserRegistry;
use sen_core::{Backend, Claim, FilePair, Relation, Span};

pub struct SemCore {
    registry: ParserRegistry,
}

impl SemCore {
    pub fn new() -> Self {
        SemCore { registry: create_default_registry() }
    }
}

impl Default for SemCore {
    fn default() -> Self {
        Self::new()
    }
}

impl Backend for SemCore {
    fn name(&self) -> &str {
        "sem-core 0.30.1"
    }

    fn analyze(&self, files: &[FilePair]) -> eyre::Result<Vec<Claim>> {
        let (mut before, mut after) = (Vec::new(), Vec::new());
        // The fallback plugin cuts unknown files into fixed 20-line chunks. Those are not
        // items, so they are left out; their lines are grouped per hunk by the core.
        let is_item = |e: &sem_core::model::entity::SemanticEntity| e.entity_type != "chunk";
        for f in files {
            if let (Some(p), Some(t)) = (&f.old_path, &f.before) {
                before.extend(self.registry.extract_entities(&p.to_string_lossy(), t).into_iter().filter(is_item));
            }
            if let (Some(p), Some(t)) = (&f.new_path, &f.after) {
                after.extend(self.registry.extract_entities(&p.to_string_lossy(), t).into_iter().filter(is_item));
            }
        }
        let result = match_entities(&before, &after, "", None, None, None);
        Ok(result.changes.iter().map(|c| claim(c, files)).collect())
    }
}

fn claim(c: &SemanticChange, files: &[FilePair]) -> Claim {
    let span = |path: &str, start: usize, end: usize, before: bool| {
        let lines = with_attributes(files, path, start, before)..=end;
        vec![Span { path: path.into(), lines }]
    };
    let old_path = c.old_file_path.as_deref().unwrap_or(&c.file_path);
    let old = || match (c.old_start_line, c.old_end_line) {
        (Some(s), Some(e)) => span(old_path, s, e, true),
        _ => Vec::new(),
    };
    let new = || span(&c.file_path, c.start_line, c.end_line, false);
    let (before, after, relation) = match c.change_type {
        ChangeType::Added => (Vec::new(), new(), Relation::Added),
        ChangeType::Deleted => (span(&c.file_path, c.start_line, c.end_line, true), Vec::new(), Relation::Deleted),
        ChangeType::Modified => (old(), new(), Relation::Edited),
        ChangeType::Moved => (old(), new(), Relation::Moved),
        ChangeType::Renamed => (old(), new(), Relation::Renamed),
        ChangeType::Reordered => (old(), new(), Relation::Reordered),
    };
    Claim {
        before,
        after,
        relation,
        label: c.entity_name.clone(),
        kind: Some(c.entity_type.clone()),
        parent: c.parent_name.clone(),
    }
}

/// One item of a file: name, kind, the item it sits in, and its lines (1-based, inclusive).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub kind: String,
    /// The enclosing item's name, `::`-separated from the outside in.
    pub parent: Option<String>,
    pub start: usize,
    pub end: usize,
}

impl SemCore {
    /// The items sem-core finds in one file, outermost first. Fixed-size chunks of files it
    /// does not understand are not items and are left out.
    pub fn items(&self, path: &str, text: &str) -> Vec<Item> {
        let entities: Vec<_> =
            self.registry.extract_entities(path, text).into_iter().filter(|e| e.entity_type != "chunk").collect();
        let by_id: std::collections::HashMap<&str, &sem_core::model::entity::SemanticEntity> =
            entities.iter().map(|e| (e.id.as_str(), e)).collect();
        let parent = |e: &sem_core::model::entity::SemanticEntity| {
            let mut names = Vec::new();
            let mut cur = e.parent_id.as_deref();
            // A cycle cannot happen in a tree, but a bound costs nothing.
            while let Some(id) = cur
                && names.len() < 32
            {
                let Some(p) = by_id.get(id) else { break };
                names.push(p.name.clone());
                cur = p.parent_id.as_deref();
            }
            names.reverse();
            (!names.is_empty()).then(|| names.join("::"))
        };
        let mut items: Vec<Item> = entities
            .iter()
            .map(|e| Item {
                name: e.name.clone(),
                kind: e.entity_type.clone(),
                parent: parent(e),
                start: e.start_line,
                end: e.end_line,
            })
            .collect();
        items.sort_by_key(|i| (i.start, std::cmp::Reverse(i.end)));
        items
    }
}

/// For Rust, the first line of an item including the attributes and comments directly above
/// it, so that `#[cfg(..)]` and doc comments belong to the item. Other files: `start`.
fn with_attributes(files: &[FilePair], path: &str, start: usize, before: bool) -> usize {
    if !path.ends_with(".rs") || start <= 1 {
        return start;
    }
    let text = files.iter().find_map(|f| {
        let (p, t) = if before { (&f.old_path, &f.before) } else { (&f.new_path, &f.after) };
        (p.as_deref()? == std::path::Path::new(path)).then_some(t.as_deref()?)
    });
    let Some(text) = text else { return start };
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut first = start;
    // Grow upwards over non-blank lines while everything above the item is attributes or comments.
    let mut k = start - 1;
    while k >= 1 && !lines.get(k - 1).is_none_or(|l| l.trim().is_empty()) {
        if only_attributes(&lines[k - 1..start - 1].concat()) {
            first = k;
        }
        k -= 1;
    }
    first
}

/// Whether `src` is nothing but outer attributes (doc comments included) and comments.
fn only_attributes(src: &str) -> bool {
    use std::str::FromStr;
    let Ok(ts) = proc_macro2::TokenStream::from_str(src) else { return false };
    let trees: Vec<_> = ts.into_iter().collect();
    trees.chunks(2).all(|pair| {
        matches!(pair, [proc_macro2::TokenTree::Punct(p), proc_macro2::TokenTree::Group(g)]
            if p.as_char() == '#' && g.delimiter() == proc_macro2::Delimiter::Bracket)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_of_a_file_with_parents() {
        let src = "struct A;\n\nimpl A {\n    fn f(&self) {}\n}\n\nmod tests {\n    fn f() {}\n}\n";
        let items = SemCore::new().items("a.rs", src);
        let names: Vec<_> = items.iter().map(|i| (i.name.as_str(), i.parent.as_deref(), i.start, i.end)).collect();
        assert!(names.contains(&("f", Some("A"), 4, 4)), "{names:?}");
        assert!(names.contains(&("f", Some("tests"), 8, 8)), "{names:?}");
        assert!(names.contains(&("tests", None, 7, 9)), "{names:?}");
    }

    #[test]
    fn attributes_and_docs_belong_to_the_item() {
        assert!(only_attributes("#[cfg(unix)]\n"));
        assert!(only_attributes("/// docs\n#[inline]\n// note\n"));
        assert!(only_attributes("#[cfg(any(\n    a,\n    b,\n))]\n"));
        assert!(!only_attributes("let x = 1;\n"));
        assert!(!only_attributes("}\n"));
    }

    #[test]
    fn span_grows_over_multi_line_attribute() {
        let after = "use a;\n\n/// d\n#[cfg(any(\n    unix,\n))]\nfn f() {}\n";
        let f = FilePair { old_path: None, new_path: Some("a.rs".into()), before: None, after: Some(after.into()) };
        assert_eq!(with_attributes(&[f], "a.rs", 7, false), 3);
    }
}
