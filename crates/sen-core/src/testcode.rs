//! Whether code is test code: by the file it is in, by its own attributes, or by the
//! `#[cfg(test)]` module around it. Shown as a tag; it changes no verdict.

use std::path::Path;

use crate::model::Lines;

/// Why an item is test code, in a few words; `None` when it does not look like a test.
pub fn why_test(path: &Path, text: Option<&str>, item: Option<&Lines>) -> Option<String> {
    let rust = path.extension().is_some_and(|e| e == "rs");
    // The item's own attribute first: it says that this is a test, not only test code.
    if let (true, Some(text), Some(item)) = (rust, text, item)
        && let Some(a) = own_attribute(&text.lines().collect::<Vec<_>>(), item)
    {
        return Some(format!("marked {a}"));
    }
    if let Some(why) = test_file(path) {
        return Some(why);
    }
    let (text, item) = (text?, item?);
    if rust {
        let lines: Vec<&str> = text.lines().collect();
        if let Some(m) = test_module_around(&lines, item) {
            return Some(format!("inside #[cfg(test)] mod {m}"));
        }
    }
    None
}

/// Test files by path, per language convention.
fn test_file(path: &Path) -> Option<String> {
    let dirs: Vec<&str> = path.parent().into_iter().flat_map(|p| p.iter()).filter_map(|c| c.to_str()).collect();
    if let Some(d) = dirs.iter().find(|d| matches!(**d, "tests" | "test" | "__tests__" | "spec")) {
        return Some(format!("in a {d}/ folder"));
    }
    let name = path.file_name()?.to_str()?;
    let stem = name.split('.').next().unwrap_or(name);
    let test = match path.extension().and_then(|e| e.to_str()) {
        // A `tests.rs` is the usual file of `#[cfg(test)] mod tests;`.
        Some("rs") => stem == "tests" || stem.ends_with("_tests"),
        Some("go") => stem.ends_with("_test"),
        Some("py") => stem.starts_with("test_") || stem.ends_with("_test") || stem == "conftest",
        Some("ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs") => name.contains(".test.") || name.contains(".spec."),
        Some("rb") => stem.ends_with("_spec") || stem.ends_with("_test"),
        Some("java" | "kt") => stem.ends_with("Test") || stem.ends_with("Tests"),
        _ => false,
    };
    test.then(|| "a test file".to_owned())
}

/// Attributes that make a Rust item a test.
const TEST_ATTRS: &[&str] = &[
    "#[test]",
    "#[cfg(test)]",
    "#[bench]",
    "#[tokio::test",
    "#[async_std::test",
    "#[rstest",
    "#[test_case",
    "#[test_log::test",
    "#[quickcheck",
    "#[proptest",
    "#[sqlx::test",
    "#[wasm_bindgen_test",
];

fn test_attr(line: &str) -> Option<&'static str> {
    let l = line.trim();
    TEST_ATTRS
        .iter()
        .find(|a| l.starts_with(**a))
        .map(|a| if a.ends_with(']') { *a } else { a.trim_start_matches("#[") })
}

/// A test attribute on the item: on its first lines, or just above them (backends do not
/// always count attributes as part of the item).
fn own_attribute(lines: &[&str], item: &Lines) -> Option<&'static str> {
    let start = item.start.saturating_sub(1);
    // Attributes and doc comments directly above the item.
    for l in lines[..start.min(lines.len())].iter().rev() {
        let t = l.trim();
        if !(t.starts_with("#[") || t.starts_with("///") || t.starts_with("//!") || t.ends_with(")]")) {
            break;
        }
        if let Some(a) = test_attr(l) {
            return Some(a);
        }
    }
    // Its own first lines, up to the line that opens it.
    for l in lines.iter().skip(start).take(item.end.saturating_sub(start).min(8)) {
        if let Some(a) = test_attr(l) {
            return Some(a);
        }
        let t = l.trim();
        // An item's range can start on the blank line above it.
        if !(t.is_empty() || t.starts_with("#[") || t.starts_with("///") || t.starts_with("//")) {
            break;
        }
    }
    None
}

/// The `#[cfg(test)]` module the item sits in, if any. Modules are found by their
/// `mod name {` line and closed by the first `}` at the same indentation, which is how
/// rustfmt lays them out.
fn test_module_around(lines: &[&str], item: &Lines) -> Option<String> {
    for (i, l) in lines.iter().enumerate() {
        if i + 1 >= item.start {
            break;
        }
        if l.trim() != "#[cfg(test)]" {
            continue;
        }
        // The module line: the next line that is not an attribute or comment.
        let Some((m, decl)) = lines.iter().enumerate().skip(i + 1).find(|(_, l)| {
            let t = l.trim();
            !(t.starts_with("#[") || t.starts_with("//"))
        }) else {
            continue;
        };
        let t = decl.trim();
        let rest = t.strip_prefix("pub ").or_else(|| t.strip_prefix("pub(crate) ")).unwrap_or(t);
        let Some(name) = rest.strip_prefix("mod ").and_then(|r| r.strip_suffix('{')).map(str::trim) else { continue };
        let indent = decl.len() - decl.trim_start().len();
        let end = lines
            .iter()
            .enumerate()
            .skip(m + 1)
            .find(|(_, l)| l.len() - l.trim_start().len() == indent && l.trim_start().starts_with('}'))
            .map_or(lines.len(), |(k, _)| k);
        // 1-based item lines, 0-based indices.
        if m + 1 < item.start && item.end <= end + 1 {
            return Some(name.to_owned());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "\
pub fn real() {}

#[test]
fn top_level_test() {}

#[cfg(test)]
mod tests {
    use super::*;

    fn helper() -> u32 {
        1
    }

    #[tokio::test]
    async fn async_one() {}
}

pub fn after() {}
";

    fn why(path: &str, start: usize, end: usize) -> Option<String> {
        why_test(Path::new(path), Some(SRC), Some(&Lines { start, end }))
    }

    #[test]
    fn an_attribute_counts_before_the_folder() {
        let text = "#[test]\nfn a() {}\n\nfn helper() {}\n";
        let why = |start, end| why_test(Path::new("tests/x.rs"), Some(text), Some(&Lines { start, end })).unwrap();
        assert_eq!(why(1, 2), "marked #[test]");
        assert_eq!(why(4, 4), "in a tests/ folder");
        let text = "fn a() {}\n\n#[test]\nfn b() {}\n";
        let b = why_test(Path::new("src/x.rs"), Some(text), Some(&Lines { start: 2, end: 4 }));
        assert_eq!(b.as_deref(), Some("marked #[test]"), "a range starting on a blank line");
    }

    #[test]
    fn by_attribute_module_and_path() {
        assert_eq!(why("src/lib.rs", 1, 1), None);
        assert_eq!(why("src/lib.rs", 4, 4).as_deref(), Some("marked #[test]"));
        assert_eq!(why("src/lib.rs", 10, 12).as_deref(), Some("inside #[cfg(test)] mod tests"));
        assert_eq!(why("src/lib.rs", 15, 15).as_deref(), Some("marked tokio::test"));
        assert_eq!(why("src/lib.rs", 6, 16).as_deref(), Some("marked #[cfg(test)]"), "the module itself");
        assert_eq!(why("src/lib.rs", 19, 19), None, "after the module");
        assert_eq!(why("tests/it.rs", 1, 1).as_deref(), Some("in a tests/ folder"));
        assert_eq!(why("src/parser/tests.rs", 1, 1).as_deref(), Some("a test file"));
        assert_eq!(why_test(Path::new("web/src/a.test.ts"), None, None).as_deref(), Some("a test file"));
        assert_eq!(why_test(Path::new("pkg/x_test.go"), None, None).as_deref(), Some("a test file"));
        assert_eq!(why_test(Path::new("src/contest.rs"), None, None), None);
    }
}
