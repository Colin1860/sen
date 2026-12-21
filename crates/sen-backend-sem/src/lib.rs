//! Backend adapter for sem-core. No sem_core type may leave this crate.
//!
//! Entities of all files are pooled before matching, so a function moved between two
//! existing files is found as a move. `compute_semantic_diff` matches per file and would
//! report it as deleted plus added.

use sem_core::model::change::{ChangeType, SemanticChange};
use sem_core::model::entity::SemanticEntity;
use sem_core::model::identity::match_entities;
use sem_core::parser::calls::{self, SiteAnswer};
use sem_core::parser::plugins::create_default_registry;
use sem_core::parser::registry::ParserRegistry;
use sen_core::nav::{Answer, CodeIndex, IndexItem, Site};
use sen_core::{Backend, Claim, FilePair, Item, Relation, Span};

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

    /// Fixed-size chunks of files sem-core does not understand are not items and are left out.
    fn items(&self, path: &str, text: &str) -> Vec<Item> {
        let entities = self.entities(path, text);
        let mut items: Vec<Item> = with_parents(&entities)
            .into_iter()
            .map(|(e, parent)| Item {
                name: e.name.clone(),
                kind: e.entity_type.clone(),
                parent,
                start: e.start_line,
                end: e.end_line,
            })
            .collect();
        items.sort_by_key(|i| (i.start, std::cmp::Reverse(i.end)));
        items
    }

    /// sem-core's exact-or-unknown call graph, one language at a time, from the files' text.
    fn index(&self, files: &[(String, String)], root: &std::path::Path) -> Option<CodeIndex> {
        // Only files the call graph has a front end for, and sem-core has items for.
        let files: Vec<&(String, String)> = files.iter().filter(|(p, _)| self.can_index(p)).collect();
        let entities: Vec<SemanticEntity> = files.iter().flat_map(|(p, t)| self.entities(p, t)).collect();
        let mut index = CodeIndex {
            items: with_parents(&entities)
                .into_iter()
                .map(|(e, parent)| IndexItem {
                    id: e.id.clone(),
                    name: e.name.clone(),
                    kind: e.entity_type.clone(),
                    parent,
                    path: e.file_path.clone(),
                    start: e.start_line,
                    end: e.end_line,
                })
                .collect(),
            ..CodeIndex::default()
        };
        // Group by language: each is resolved on its own.
        let mut by_lang: Vec<(&'static dyn calls::lang::Lang, Vec<Lowered>)> = Vec::new();
        for (p, t) in &files {
            let lang = calls::language_for(p)?;
            let Some(facts) = calls::lower_source(p, t) else { continue };
            match by_lang.iter_mut().find(|(l, _)| std::ptr::addr_eq(*l, lang)) {
                Some((_, v)) => v.push((p, t, facts)),
                None => by_lang.push((lang, vec![(p, t, facts)])),
            }
        }
        for (lang, group) in &by_lang {
            let facts: Vec<(&str, &calls::ir::FileFacts)> = group.iter().map(|(p, _, f)| (*p, f)).collect();
            let answers = calls::site_answers(root, *lang, &facts, &entities);
            for ((path, text, _), sites) in group.iter().zip(answers) {
                let line_of = line_starts(text);
                for (at, call, answer) in sites {
                    let at = at as usize;
                    let name: String =
                        text.get(at..).unwrap_or("").chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                    let line = line_of.partition_point(|&s| s <= at);
                    let answer = match answer {
                        SiteAnswer::Defs(ids) => Answer::Defs { ids },
                        SiteAnswer::Value(path, name) => Answer::Value { path, name },
                        SiteAnswer::External(_) => Answer::External,
                        SiteAnswer::Unknown(why) => {
                            if call {
                                *index.unresolved.entry(why.to_owned()).or_default() += 1;
                            }
                            Answer::Unknown { why: why.to_owned() }
                        }
                    };
                    index.sites.push(Site {
                        path: path.to_string(),
                        line,
                        at,
                        len: name.len(),
                        name,
                        call,
                        from: None,
                        answer,
                    });
                }
            }
            index.dispatch.extend(calls::dispatch_answers(root, *lang, &facts, &entities));
        }
        // Each site's innermost item: of the items around its line, the shortest.
        let mut by_path: std::collections::HashMap<&str, Vec<&IndexItem>> = std::collections::HashMap::new();
        for i in &index.items {
            by_path.entry(i.path.as_str()).or_default().push(i);
        }
        for s in &mut index.sites {
            s.from = by_path
                .get(s.path.as_str())
                .and_then(|items| {
                    items.iter().filter(|i| i.start <= s.line && s.line <= i.end).min_by_key(|i| i.end - i.start)
                })
                .map(|i| i.id.clone());
        }
        Some(index)
    }

    /// Files the call graph has a front end for, and sem-core has items for.
    fn can_index(&self, path: &str) -> bool {
        calls::language_for(path).is_some() && self.registry.get_explicit_plugin(path).is_some()
    }
}

impl SemCore {
    /// sem-core's items of one file, without the fixed-size chunks of files it does not
    /// understand.
    fn entities(&self, path: &str, text: &str) -> Vec<SemanticEntity> {
        self.registry.extract_entities(path, text).into_iter().filter(|e| e.entity_type != "chunk").collect()
    }
}

/// A file lowered for the call graph: path, text and facts.
type Lowered<'a> = (&'a str, &'a str, calls::ir::FileFacts);

/// Each entity with its enclosing items' names, `::`-joined from the outside in.
fn with_parents(entities: &[SemanticEntity]) -> Vec<(&SemanticEntity, Option<String>)> {
    let by_id: std::collections::HashMap<&str, &SemanticEntity> = entities.iter().map(|e| (e.id.as_str(), e)).collect();
    entities
        .iter()
        .map(|e| {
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
            (e, (!names.is_empty()).then(|| names.join("::")))
        })
        .collect()
}

/// Byte offsets where each line starts.
fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).collect()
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
        let items = Backend::items(&SemCore::new(), "a.rs", src);
        let names: Vec<_> = items.iter().map(|i| (i.name.as_str(), i.parent.as_deref(), i.start, i.end)).collect();
        assert!(names.contains(&("f", Some("A"), 4, 4)), "{names:?}");
        assert!(names.contains(&("f", Some("tests"), 8, 8)), "{names:?}");
        assert!(names.contains(&("tests", None, 7, 9)), "{names:?}");
    }

    #[test]
    fn index_resolves_calls_across_crates_from_text() {
        let dir = tempfile::tempdir().unwrap();
        // Only manifests are on disk, as sen writes them.
        std::fs::create_dir_all(dir.path().join("a")).unwrap();
        std::fs::create_dir_all(dir.path().join("b")).unwrap();
        std::fs::write(dir.path().join("Cargo.toml"), "[workspace]\nmembers = [\"a\", \"b\"]\n").unwrap();
        std::fs::write(dir.path().join("a/Cargo.toml"), "[package]\nname = \"a\"\n").unwrap();
        std::fs::write(
            dir.path().join("b/Cargo.toml"),
            "[package]\nname = \"b\"\n[dependencies]\na = { path = \"../a\" }\n",
        )
        .unwrap();
        let files = vec![
            ("a/src/lib.rs".to_owned(), "pub fn helper() -> u8 { 1 }\n".to_owned()),
            ("b/src/lib.rs".to_owned(), "pub fn user() -> u8 {\n    a::helper() + mystery.go()\n}\n".to_owned()),
        ];
        let index = SemCore::new().index(&files, dir.path()).unwrap();
        let helper = index.items.iter().find(|i| i.name == "helper").unwrap();
        let users = index.users(&helper.id);
        assert_eq!(users.len(), 1, "{users:?}");
        assert_eq!(users[0].item.as_ref().map(|i| i.name.as_str()), Some("user"));
        assert_eq!((users[0].how, users[0].lines.as_slice()), (sen_core::nav::How::Calls, &[2][..]));
        assert!(index.unresolved.values().sum::<usize>() >= 1, "{:?}", index.unresolved);
        let site = index.sites.iter().find(|s| s.name == "helper").unwrap();
        assert_eq!(&files[1].1[site.at..site.at + site.len], "helper");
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
