//! The Rust check: same tokens, ignoring comments and trailing commas.
//!
//! - Comments vanish when lexing. Doc comments become `#[doc = ...]` attributes, so a changed
//!   doc comment is a change.
//! - Attributes and macro bodies are compared exactly, trailing commas included: what they
//!   mean is up to the macro.
//! - A rename passes only if it is one-to-one and touches nothing but the item's own name and
//!   names bound inside the item (patterns, parameters, generics, lifetimes, labels). This is
//!   name-level, without resolution: see `RenameScope`.

use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use syn::visit::Visit;

use crate::model::ImportChange;

/// One token, flattened. Delimiters become open and close tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tok {
    Open(char),
    Close(char),
    /// An identifier, keyword or lifetime (with its leading `'`).
    Ident(String),
    Punct(char),
    Lit(String),
}

#[derive(Debug, Clone, Default)]
pub struct Tokens {
    pub toks: Vec<Tok>,
    /// Per token: inside a macro body or an attribute.
    pub exact: Vec<bool>,
}

/// Lexes Rust source. `None` if it does not lex (for example unbalanced delimiters).
pub fn tokens(src: &str) -> Option<Tokens> {
    let ts = TokenStream::from_str(src).ok()?;
    let mut out = Tokens::default();
    flatten(ts, false, &mut out);
    Some(out)
}

fn flatten(ts: TokenStream, exact: bool, out: &mut Tokens) {
    let trees: Vec<TokenTree> = ts.into_iter().collect();
    let mut in_where = false;
    let mut i = 0;
    while i < trees.len() {
        let tree = &trees[i];
        let next = trees.get(i + 1);
        match tree {
            TokenTree::Punct(p) if p.as_char() == ',' && !exact && trailing_comma(next, in_where) => {}
            TokenTree::Punct(p) if p.as_char() == '\'' && p.spacing() == Spacing::Joint => {
                if let Some(TokenTree::Ident(id)) = next {
                    push(out, Tok::Ident(format!("'{id}")), exact);
                    i += 1;
                } else {
                    push(out, Tok::Punct('\''), exact);
                }
            }
            TokenTree::Punct(p) => {
                if p.as_char() == ';' {
                    in_where = false;
                }
                push(out, Tok::Punct(p.as_char()), exact);
            }
            TokenTree::Ident(id) => {
                if id == "where" {
                    in_where = true;
                }
                push(out, Tok::Ident(id.to_string()), exact);
            }
            TokenTree::Literal(l) => push(out, Tok::Lit(l.to_string()), exact),
            TokenTree::Group(g) => {
                if g.delimiter() == Delimiter::Brace {
                    in_where = false;
                }
                let inner_exact = exact || opens_exact_group(&trees[..i], g.delimiter());
                let (open, close) = match g.delimiter() {
                    Delimiter::Parenthesis => ('(', ')'),
                    Delimiter::Brace => ('{', '}'),
                    Delimiter::Bracket => ('[', ']'),
                    Delimiter::None => ('∅', '∅'),
                };
                push(out, Tok::Open(open), inner_exact);
                flatten(g.stream(), inner_exact, out);
                push(out, Tok::Close(close), inner_exact);
            }
        }
        i += 1;
    }
}

fn push(out: &mut Tokens, t: Tok, exact: bool) {
    out.toks.push(t);
    out.exact.push(exact);
}

/// A comma that only formatting decides about: last in its group, before a closing `>`,
/// or ending a where clause.
fn trailing_comma(next: Option<&TokenTree>, in_where: bool) -> bool {
    match next {
        None => true,
        Some(TokenTree::Punct(p)) if p.as_char() == '>' => true,
        Some(TokenTree::Punct(p)) if p.as_char() == ';' => in_where,
        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace => in_where,
        _ => false,
    }
}

/// Attributes `#[..]` / `#![..]`, macro calls `name!(..)` and `macro_rules! name { .. }`.
fn opens_exact_group(before: &[TokenTree], delim: Delimiter) -> bool {
    let punct = |t: Option<&TokenTree>, c: char| matches!(t, Some(TokenTree::Punct(p)) if p.as_char() == c);
    let ident = |t: Option<&TokenTree>, s: &str| matches!(t, Some(TokenTree::Ident(i)) if i == s);
    let n = before.len();
    let back = |k: usize| if k <= n { before.get(n - k) } else { None };
    if delim == Delimiter::Bracket && (punct(back(1), '#') || (punct(back(1), '!') && punct(back(2), '#'))) {
        return true;
    }
    if punct(back(1), '!') && matches!(back(2), Some(TokenTree::Ident(_))) {
        return true;
    }
    matches!(back(1), Some(TokenTree::Ident(_))) && punct(back(2), '!') && ident(back(3), "macro_rules")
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

/// Lines (1-based) of `src` that hold nothing but whitespace or plain comments: they lex to no
/// tokens and are not inside a multi-line literal. `None` if `src` does not lex.
pub fn trivia_lines(src: &str) -> Option<BTreeSet<usize>> {
    fn literal_lines(ts: TokenStream, out: &mut BTreeSet<usize>) {
        for t in ts {
            match t {
                TokenTree::Group(g) => literal_lines(g.stream(), out),
                TokenTree::Literal(l) => {
                    let (s, e) = (l.span().start().line, l.span().end().line);
                    out.extend(s..=e);
                }
                _ => {}
            }
        }
    }
    let ts = TokenStream::from_str(src).ok()?;
    let mut in_literal = BTreeSet::new();
    literal_lines(ts, &mut in_literal);
    let mut out = BTreeSet::new();
    for (i, line) in src.split_inclusive('\n').enumerate() {
        let n = i + 1;
        if in_literal.contains(&n) {
            continue;
        }
        if TokenStream::from_str(line).is_ok_and(|t| t.is_empty()) {
            out.insert(n);
        }
    }
    Some(out)
}

/// Result of comparing two pieces of Rust code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Compare {
    SameTokens,
    /// Same tokens up to these renames (old, new). `in_macro`: a renamed name occurs in a
    /// macro body or attribute, where hygiene and macro rules may treat it differently.
    Renamed { renames: Vec<(String, String)>, in_macro: bool },
    Different,
}

pub fn compare(before: &str, after: &str) -> Compare {
    let (Some(a), Some(b)) = (tokens(before), tokens(after)) else {
        return Compare::Different;
    };
    if a.toks.len() != b.toks.len() {
        return Compare::Different;
    }
    let mut fwd: BTreeMap<&str, &str> = BTreeMap::new();
    let mut bwd: BTreeMap<&str, &str> = BTreeMap::new();
    let mut in_macro = false;
    for (i, (x, y)) in a.toks.iter().zip(&b.toks).enumerate() {
        match (x, y) {
            (Tok::Ident(x), Tok::Ident(y)) => {
                if *fwd.entry(x).or_insert(y) != y.as_str() || *bwd.entry(y).or_insert(x) != x.as_str() {
                    return Compare::Different;
                }
                if x != y && (a.exact[i] || b.exact[i]) {
                    in_macro = true;
                }
            }
            _ if x == y => {}
            _ => return Compare::Different,
        }
    }
    let renames: Vec<(String, String)> =
        fwd.into_iter().filter(|(x, y)| x != y).map(|(x, y)| (x.to_owned(), y.to_owned())).collect();
    if renames.is_empty() {
        return Compare::SameTokens;
    }
    let (Some(sa), Some(sb)) = (RenameScope::of(before), RenameScope::of(after)) else {
        return Compare::Different;
    };
    let allowed = renames.iter().all(|(x, y)| sa.allows(x) && sb.allows(y));
    if allowed { Compare::Renamed { renames, in_macro } } else { Compare::Different }
}

/// Names a rename may touch: the item's own name and names bound inside the item.
///
/// Limitations, by design of a name-level check: a binding that shadows an outer name used
/// earlier in the item is not told apart from it. Patterns that start with an upper-case
/// letter are taken to be constants or variants, not bindings.
#[derive(Debug, Default)]
pub struct RenameScope {
    pub item_name: Option<String>,
    pub bound: BTreeSet<String>,
}

impl RenameScope {
    /// Parses one item, impl item or trait item. `None` if it does not parse as one.
    pub fn of(src: &str) -> Option<Self> {
        let mut scope = RenameScope::default();
        if let Ok(item) = syn::parse_str::<syn::Item>(src) {
            scope.item_name = item_name(&item);
            scope.visit_item(&item);
        } else if let Ok(item) = syn::parse_str::<syn::ImplItem>(src) {
            scope.item_name = match &item {
                syn::ImplItem::Fn(f) => Some(f.sig.ident.to_string()),
                syn::ImplItem::Const(c) => Some(c.ident.to_string()),
                syn::ImplItem::Type(t) => Some(t.ident.to_string()),
                _ => None,
            };
            scope.visit_impl_item(&item);
        } else if let Ok(item) = syn::parse_str::<syn::TraitItem>(src) {
            scope.item_name = match &item {
                syn::TraitItem::Fn(f) => Some(f.sig.ident.to_string()),
                syn::TraitItem::Const(c) => Some(c.ident.to_string()),
                syn::TraitItem::Type(t) => Some(t.ident.to_string()),
                _ => None,
            };
            scope.visit_trait_item(&item);
        } else {
            return None;
        }
        Some(scope)
    }

    fn allows(&self, name: &str) -> bool {
        self.item_name.as_deref() == Some(name) || self.bound.contains(name)
    }
}

fn item_name(item: &syn::Item) -> Option<String> {
    use syn::Item::*;
    let id = match item {
        Const(i) => &i.ident,
        Enum(i) => &i.ident,
        Fn(i) => &i.sig.ident,
        Macro(i) => i.ident.as_ref()?,
        Mod(i) => &i.ident,
        Static(i) => &i.ident,
        Struct(i) => &i.ident,
        Trait(i) => &i.ident,
        Type(i) => &i.ident,
        Union(i) => &i.ident,
        _ => return None,
    };
    Some(id.to_string())
}

impl<'ast> Visit<'ast> for RenameScope {
    fn visit_pat_ident(&mut self, p: &'ast syn::PatIdent) {
        let name = p.ident.to_string();
        if !name.starts_with(|c: char| c.is_uppercase()) {
            self.bound.insert(name);
        }
        syn::visit::visit_pat_ident(self, p);
    }

    fn visit_generic_param(&mut self, g: &'ast syn::GenericParam) {
        match g {
            syn::GenericParam::Type(t) => self.bound.insert(t.ident.to_string()),
            syn::GenericParam::Const(c) => self.bound.insert(c.ident.to_string()),
            syn::GenericParam::Lifetime(l) => self.bound.insert(format!("'{}", l.lifetime.ident)),
        };
        syn::visit::visit_generic_param(self, g);
    }

    fn visit_label(&mut self, l: &'ast syn::Label) {
        self.bound.insert(format!("'{}", l.name.ident));
        syn::visit::visit_label(self, l);
    }
}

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

/// What may resolve differently in the item's new place. `None`: cannot tell, as a file
/// did not parse.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImportCheck {
    pub changed: Vec<ImportChange>,
    pub globs_changed: bool,
    /// The item uses `self::` or `super::` and moved to another file.
    pub relative_paths_moved: bool,
}

impl ImportCheck {
    pub fn is_clean(&self) -> bool {
        self.changed.is_empty() && !self.globs_changed && !self.relative_paths_moved
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_and_whitespace_do_not_count() {
        let a = "fn f(a: u32) -> u32 {\n    // add one\n    a + 1\n}";
        let b = "fn f(a: u32) -> u32 { a + 1 /* inline */ }";
        assert_eq!(compare(a, b), Compare::SameTokens);
    }

    #[test]
    fn reflowed_parameters_with_trailing_comma_are_same() {
        let a = "fn f(a: u32, b: u32) {}";
        let b = "fn f(\n    a: u32,\n    b: u32,\n) {}";
        assert_eq!(compare(a, b), Compare::SameTokens);
    }

    #[test]
    fn where_clause_trailing_comma_is_same() {
        let a = "fn f<T>(t: T) where T: Copy { }";
        let b = "fn f<T>(t: T)\nwhere\n    T: Copy,\n{\n}";
        assert_eq!(compare(a, b), Compare::SameTokens);
    }

    #[test]
    fn generic_trailing_comma_is_same() {
        assert_eq!(compare("type A = B<C, D>;", "type A = B<C, D,>;"), Compare::SameTokens);
    }

    #[test]
    fn comma_before_a_block_argument_counts() {
        // `f(a, {b})` passes two arguments; `f(a {b})` is a struct literal.
        assert_eq!(compare("fn x() { f(a, {b}) }", "fn x() { f(a {b}) }"), Compare::Different);
    }

    #[test]
    fn trailing_comma_in_macro_counts() {
        assert_eq!(compare("fn x() { m!(a, b) }", "fn x() { m!(a, b,) }"), Compare::Different);
    }

    #[test]
    fn trailing_comma_in_attribute_counts() {
        assert_eq!(compare("#[a(b, c)] fn x() {}", "#[a(b, c,)] fn x() {}"), Compare::Different);
    }

    #[test]
    fn cfg_change_counts() {
        assert_eq!(compare("#[cfg(unix)]\nfn x() {}", "#[cfg(windows)]\nfn x() {}"), Compare::Different);
    }

    #[test]
    fn doc_comment_change_counts() {
        assert_eq!(compare("/// a\nfn x() {}", "/// b\nfn x() {}"), Compare::Different);
    }

    #[test]
    fn literal_change_counts() {
        assert_eq!(compare("fn x() -> f32 { 2.5 }", "fn x() -> f32 { 2.25 }"), Compare::Different);
    }

    #[test]
    fn renamed_function_and_local() {
        let a = "fn key_hash(k: &Key) -> u64 { let h = k.hash(); h }";
        let b = "fn tile_key(key: &Key) -> u64 { let out = key.hash(); out }";
        let Compare::Renamed { renames, in_macro } = compare(a, b) else { panic!() };
        assert_eq!(renames, [("h".into(), "out".into()), ("k".into(), "key".into()), ("key_hash".into(), "tile_key".into())]);
        assert!(!in_macro);
    }

    #[test]
    fn renamed_call_is_not_a_rename() {
        let a = "fn f() { foo() }";
        let b = "fn f() { bar() }";
        assert_eq!(compare(a, b), Compare::Different);
    }

    #[test]
    fn renamed_field_is_not_a_rename() {
        assert_eq!(compare("fn f(s: S) -> u8 { s.a }", "fn f(s: S) -> u8 { s.b }"), Compare::Different);
    }

    #[test]
    fn rename_onto_existing_name_is_not_a_rename() {
        // `a` and `b` would merge into one name.
        let a = "fn f(a: u8, b: u8) -> u8 { a + b }";
        let b = "fn f(b: u8, b: u8) -> u8 { b + b }";
        assert_eq!(compare(a, b), Compare::Different);
    }

    #[test]
    fn variant_pattern_is_not_a_binding() {
        let a = "fn f(x: Option<u8>) -> u8 { match x { None => 0, Some(v) => v } }";
        let b = "fn f(x: Option<u8>) -> u8 { match x { Nothing => 0, Some(v) => v } }";
        assert_eq!(compare(a, b), Compare::Different);
    }

    #[test]
    fn rename_inside_macro_is_flagged() {
        let a = "fn f(a: u8) { println!(\"{}\", a) }";
        let b = "fn f(b: u8) { println!(\"{}\", b) }";
        assert!(matches!(compare(a, b), Compare::Renamed { in_macro: true, .. }));
    }

    #[test]
    fn method_and_lifetime_rename() {
        let a = "fn get<'a>(&'a self, i: usize) -> &'a u8 { &self.v[i] }";
        let b = "fn get<'b>(&'b self, idx: usize) -> &'b u8 { &self.v[idx] }";
        assert!(matches!(compare(a, b), Compare::Renamed { .. }));
    }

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

#[cfg(test)]
mod trivia_tests {
    use super::*;

    #[test]
    fn blank_and_comment_lines_are_trivia_but_not_inside_strings_or_docs() {
        let src = "fn a() {}\n\n// note\n/// doc\nconst S: &str = \"x\n\ny\";\n";
        let t = trivia_lines(src).unwrap();
        assert_eq!(t, BTreeSet::from([2, 3]));
    }
}
