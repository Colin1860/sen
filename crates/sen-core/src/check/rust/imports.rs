//! What the names in an item mean at file level, and the `use` items of a file.

use std::collections::{BTreeMap, BTreeSet};

use syn::visit::Visit;

use super::scope::{RenameScope, item_name};
use super::tokens::{Tok, tokens};
use crate::check::ImportCheck;
use crate::model::ImportChange;

/// Where a Rust source file sits: its crate (by the directory that holds `src`) and its
/// module path inside that crate. `None` if the file is not under a `src` directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModulePath {
    pub krate: String,
    pub module: Vec<String>,
}

impl ModulePath {
    pub fn of(path: &std::path::Path) -> Option<Self> {
        let parts: Vec<String> = path.iter().map(|c| c.to_string_lossy().into_owned()).collect();
        let src = parts.iter().rposition(|p| p == "src")?;
        let krate = parts[..src].join("/");
        let mut module: Vec<String> = parts[src + 1..].to_vec();
        let file = module.pop()?;
        let stem = file.strip_suffix(".rs")?;
        let at_root = module.is_empty() && (stem == "lib" || stem == "main");
        if !at_root && stem != "mod" {
            module.push(stem.to_owned());
        }
        Some(ModulePath { krate, module })
    }
}

/// What a name means at file level: the canonical path compared, and the path shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meaning {
    pub key: String,
    pub shown: String,
}

/// Names in scope at file level: `use` items and the file's own items.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Imports {
    pub names: BTreeMap<String, Meaning>,
    /// Canonical paths imported with `*`.
    pub globs: BTreeSet<String>,
}

impl Imports {
    /// `None` if the file does not parse.
    pub fn of_file(src: &str, path: &std::path::Path) -> Option<Self> {
        let file = syn::parse_file(src).ok()?;
        let at = ModulePath::of(path);
        let mut imports = Imports::default();
        for item in &file.items {
            if let syn::Item::Use(u) = item {
                imports.walk(&u.tree, Vec::new(), at.as_ref());
            } else if let Some(name) = item_name(item) {
                let mut shown = vec!["crate".to_owned()];
                if let Some(at) = &at {
                    shown.extend(at.module.iter().cloned());
                }
                shown.push(name.clone());
                let shown = shown.join("::");
                let key = match &at {
                    Some(at) => format!("{}//{shown}", at.krate),
                    None => format!("{}//{shown}", path.display()),
                };
                imports.names.insert(name, Meaning { key, shown });
            }
        }
        Some(imports)
    }

    fn walk(&mut self, tree: &syn::UseTree, prefix: Vec<String>, at: Option<&ModulePath>) {
        let with = |s: String| {
            let mut p = prefix.clone();
            p.push(s);
            p
        };
        match tree {
            syn::UseTree::Path(p) => self.walk(&p.tree, with(p.ident.to_string()), at),
            syn::UseTree::Name(n) => {
                let name = n.ident.to_string();
                if name == "self" {
                    if let Some(last) = prefix.last().cloned() {
                        self.names.insert(last, meaning(&prefix, at));
                    }
                } else {
                    self.names.insert(name.clone(), meaning(&with(name), at));
                }
            }
            syn::UseTree::Rename(r) => {
                self.names.insert(r.rename.to_string(), meaning(&with(r.ident.to_string()), at));
            }
            syn::UseTree::Glob(_) => {
                self.globs.insert(meaning(&prefix, at).key);
            }
            syn::UseTree::Group(g) => {
                for t in &g.items {
                    self.walk(t, prefix.clone(), at);
                }
            }
        }
    }
}

/// Resolves `crate::`, `self::` and `super::` against the file's module, so that two files
/// can be compared. Shown as written.
fn meaning(path: &[String], at: Option<&ModulePath>) -> Meaning {
    let shown = path.join("::");
    let Some(at) = at else { return Meaning { key: shown.clone(), shown } };
    let mut abs: Vec<String> = Vec::new();
    let mut rest = path;
    match path.first().map(String::as_str) {
        Some("crate") => {
            rest = &path[1..];
        }
        Some("self") => {
            abs = at.module.clone();
            rest = &path[1..];
        }
        Some("super") => {
            abs = at.module.clone();
            while rest.first().map(String::as_str) == Some("super") {
                abs.pop();
                rest = &rest[1..];
            }
        }
        _ => return Meaning { key: shown.clone(), shown },
    }
    abs.extend(rest.iter().cloned());
    Meaning { key: format!("{}//crate::{}", at.krate, abs.join("::")), shown }
}

/// Compares what the item's names mean at file level in its old and new file. The item's
/// own name and the names bound inside it are local, so they are left out. `renames` maps
/// old to new names inside the item.
pub fn check_imports(
    item_before: &str,
    file_before: (&str, &std::path::Path),
    file_after: (&str, &std::path::Path),
    renames: &[(String, String)],
) -> Option<ImportCheck> {
    let ib = Imports::of_file(file_before.0, file_before.1)?;
    let ia = Imports::of_file(file_after.0, file_after.1)?;
    let toks = tokens(item_before)?;
    let local = RenameScope::of(item_before).unwrap_or_default();
    let used: BTreeSet<&str> = toks
        .toks
        .iter()
        .filter_map(|t| if let Tok::Ident(s) = t { Some(s.as_str()) } else { None })
        .collect();
    let renamed: BTreeMap<&str, &str> = renames.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let mut check = ImportCheck::default();
    for name in &used {
        if local.allows(name) {
            continue;
        }
        let new_name = renamed.get(name).copied().unwrap_or(name);
        let (before, after) = (ib.names.get(*name), ia.names.get(new_name));
        if before.map(|m| &m.key) != after.map(|m| &m.key) {
            check.changed.push(ImportChange {
                name: (*name).to_owned(),
                before: before.map(|m| m.shown.clone()),
                after: after.map(|m| m.shown.clone()),
            });
        }
    }
    let moved_file = file_before.1 != file_after.1;
    check.globs_changed = ib.globs != ia.globs;
    check.relative_paths_moved = moved_file
        && (used.contains("self") || used.contains("super"))
        && ModulePath::of(file_before.1).map(|m| m.module) != ModulePath::of(file_after.1).map(|m| m.module);
    Some(check)
}

/// The `use` items of a file, also inside inline modules: first and last line (1-based)
/// and their text on one line. `None` if the file does not parse.
pub fn use_items(src: &str) -> Option<Vec<(usize, usize, String)>> {
    struct Uses<'a> {
        lines: Vec<&'a str>,
        out: Vec<(usize, usize, String)>,
    }
    impl<'ast> Visit<'ast> for Uses<'_> {
        fn visit_item_use(&mut self, u: &'ast syn::ItemUse) {
            use syn::spanned::Spanned as _;
            let span = u.span();
            let (start, end) = (span.start().line, span.end().line);
            let text = self.lines[start - 1..end].iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");
            self.out.push((start, end, text));
        }
    }
    let file = syn::parse_file(src).ok()?;
    let mut v = Uses { lines: src.lines().collect(), out: Vec::new() };
    v.visit_file(&file);
    Some(v.out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_that_changed_for_a_moved_item() {
        let item = "pub fn evict(m: &mut Tiles, max_age: Duration) { let now = Instant::now(); }";
        let old = format!("use std::time::{{Duration, Instant}};\n{item}");
        let new = format!("use std::time::Duration;\nuse tokio::time::Instant;\n{item}");
        let c = check_imports(item, (&old, "src/cache.rs".as_ref()), (&new, "src/eviction.rs".as_ref()), &[]).unwrap();
        assert_eq!(
            c.changed,
            vec![ImportChange {
                name: "Instant".into(),
                before: Some("std::time::Instant".into()),
                after: Some("tokio::time::Instant".into()),
            }]
        );
        assert!(!c.globs_changed && !c.relative_paths_moved);
    }

    #[test]
    fn module_paths() {
        let m = |p: &str| ModulePath::of(std::path::Path::new(p)).map(|m| (m.krate, m.module.join("::")));
        assert_eq!(m("src/lib.rs"), Some((String::new(), String::new())));
        assert_eq!(m("src/cache.rs"), Some((String::new(), "cache".into())));
        assert_eq!(m("crates/a/src/x/mod.rs"), Some(("crates/a".into(), "x".into())));
        assert_eq!(m("crates/a/src/x/y.rs"), Some(("crates/a".into(), "x::y".into())));
        assert_eq!(m("build.rs"), None);
    }

    #[test]
    fn item_defined_in_old_file_and_imported_in_new_is_the_same() {
        let item = "pub fn evict(m: &mut Tiles) { helper(m) }";
        let old = format!("pub type Tiles = u8;\nfn helper(_: &mut Tiles) {{}}\n{item}");
        let new = format!("use crate::cache::Tiles;\nuse super::cache::helper;\n{item}");
        let c = check_imports(item, (&old, "src/cache.rs".as_ref()), (&new, "src/eviction.rs".as_ref()), &[]).unwrap();
        assert!(c.is_clean(), "{c:?}");
    }

    #[test]
    fn same_path_in_another_crate_is_different() {
        let item = "fn f(t: Tiles) {}";
        let old = format!("use crate::cache::Tiles;\n{item}");
        let c = check_imports(item, (&old, "crates/a/src/x.rs".as_ref()), (&old, "crates/b/src/x.rs".as_ref()), &[]).unwrap();
        assert_eq!(c.changed.len(), 1);
    }

    #[test]
    fn own_name_and_locals_are_not_imports() {
        let item = "fn evict(now: u8) { let max = now; }";
        let c = check_imports(item, (item, "src/a.rs".as_ref()), ("", "src/b.rs".as_ref()), &[]).unwrap();
        assert!(c.is_clean(), "{c:?}");
    }

    #[test]
    fn relative_paths_in_a_moved_item() {
        let item = "fn f() { super::g() }";
        let c = check_imports(item, (item, "src/a.rs".as_ref()), (item, "src/b.rs".as_ref()), &[]).unwrap();
        assert!(c.relative_paths_moved);
    }
}
