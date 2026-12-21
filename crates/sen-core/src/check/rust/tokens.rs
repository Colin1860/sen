//! Lexing Rust and comparing token streams.

use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};

use super::scope::RenameScope;
use crate::check::Compare;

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

/// Compares two pieces of Rust code: same tokens, or the same up to renames the item may make.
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
        assert_eq!(
            renames,
            [("h".into(), "out".into()), ("k".into(), "key".into()), ("key_hash".into(), "tile_key".into())]
        );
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
    fn blank_and_comment_lines_are_trivia_but_not_inside_strings_or_docs() {
        let src = "fn a() {}\n\n// note\n/// doc\nconst S: &str = \"x\n\ny\";\n";
        let t = trivia_lines(src).unwrap();
        assert_eq!(t, BTreeSet::from([2, 3]));
    }
}
