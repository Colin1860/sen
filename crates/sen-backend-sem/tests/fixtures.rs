//! Regression fixtures: every row and bullet of DESIGN.md's sem-core section, run through
//! the whole pipeline (sem-core claims, then the core's checks and accounting).

use sen_backend_sem::SemCore;
use sen_core::account::Grouping;
use sen_core::{Backend, Change, Evidence, FilePair, Verdict, account};

fn edit(path: &str, before: &str, after: &str) -> FilePair {
    FilePair {
        old_path: Some(path.into()),
        new_path: Some(path.into()),
        before: Some(before.into()),
        after: Some(after.into()),
    }
}

fn run(files: &[FilePair]) -> Vec<Change> {
    let claims = SemCore::new().analyze(files).unwrap();
    let changes = account(files, &claims, Grouping::Item);
    for c in &changes {
        eprintln!("{:?} {:?} {:?}", c.label, c.verdict, c.after.iter().chain(&c.before).next());
    }
    changes
}

fn labelled<'a>(changes: &'a [Change], label: &str) -> &'a Change {
    changes.iter().find(|c| c.label.as_deref() == Some(label)).unwrap_or_else(|| panic!("no change for {label}"))
}

#[test]
fn cfg_flip_is_never_cosmetic() {
    let c = run(&[edit(
        "a.rs",
        "#[cfg(unix)]\nfn f() -> u8 {\n    1\n}\n",
        "#[cfg(windows)]\nfn f() -> u8 {\n    1\n}\n",
    )]);
    assert!(!c.is_empty());
    assert!(c.iter().all(|c| c.verdict.needs_reading()));
}

#[test]
fn python_dedent_is_never_cosmetic() {
    let c = run(&[edit(
        "a.py",
        "def f(xs):\n    for x in xs:\n        print(x)\n        done()\n",
        "def f(xs):\n    for x in xs:\n        print(x)\n    done()\n",
    )]);
    assert!(!c.is_empty());
    assert!(c.iter().all(|c| c.verdict.needs_reading()));
}

#[test]
fn reflowed_parameters_are_cosmetic() {
    let c = run(&[edit(
        "a.rs",
        "fn f(a: u32, b: u32) -> u32 {\n    a + b\n}\n",
        "fn f(\n    a: u32,\n    b: u32,\n) -> u32 {\n    a + b\n}\n",
    )]);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].verdict, Verdict::Cosmetic { evidence: Evidence::SameTokens, caveats: vec![] });
}

#[test]
fn local_rename_is_renamed() {
    let c = run(&[edit(
        "a.rs",
        "fn f(v: &[u8]) -> usize {\n    let n = v.len();\n    n * 2\n}\n",
        "fn f(v: &[u8]) -> usize {\n    let count = v.len();\n    count * 2\n}\n",
    )]);
    assert_eq!(c.len(), 1);
    let Verdict::Renamed { renames, .. } = &c[0].verdict else { panic!("{:?}", c[0].verdict) };
    assert_eq!((renames[0].before.as_str(), renames[0].after.as_str()), ("n", "count"));
}

/// Name-level and conservative: `len` is also the method in `v.len()`, so renaming `n` to
/// `len` would merge two names. Not a rename; needs reading.
#[test]
fn rename_onto_a_name_already_used_needs_reading() {
    let c = run(&[edit(
        "a.rs",
        "fn f(v: &[u8]) -> usize {\n    let n = v.len();\n    n * 2\n}\n",
        "fn f(v: &[u8]) -> usize {\n    let len = v.len();\n    len * 2\n}\n",
    )]);
    assert!(c.iter().all(|c| c.verdict.needs_reading()));
}

#[test]
fn function_moved_between_existing_files_is_moved() {
    let c = run(&[
        edit(
            "src/cache.rs",
            "use std::time::{Duration, Instant};\n\npub fn keep() {}\n\npub fn evict(max_age: Duration) -> bool {\n    Instant::now().elapsed() < max_age\n}\n",
            "use std::time::{Duration, Instant};\n\npub fn keep() {}\n",
        ),
        edit(
            "src/eviction.rs",
            "pub fn sweep() {}\n",
            "use std::time::Duration;\nuse tokio::time::Instant;\n\npub fn sweep() {}\n\npub fn evict(max_age: Duration) -> bool {\n    Instant::now().elapsed() < max_age\n}\n",
        ),
    ]);
    let evict = labelled(&c, "evict");
    let Verdict::Moved { evidence, caveats } = &evict.verdict else { panic!("{:?}", evict.verdict) };
    assert_eq!(*evidence, Evidence::SameText);
    assert_eq!(evict.before[0].path, std::path::PathBuf::from("src/cache.rs"));
    assert_eq!(evict.after[0].path, std::path::PathBuf::from("src/eviction.rs"));
    // Instant now comes from tokio: shown as a caveat.
    assert!(format!("{caveats:?}").contains("tokio::time::Instant"));
    // The new imports are outside any item and need reading.
    assert!(c.iter().any(|c| c.label.is_none() && c.verdict.needs_reading()));
}

#[test]
fn moved_with_one_token_edit_is_moved_edited() {
    let c = run(&[
        edit("a.rs", "fn keep() {}\n\nfn mv(x: u8) -> u8 {\n    x + 1\n}\n", "fn keep() {}\n"),
        edit("b.rs", "fn other() {}\n", "fn other() {}\n\nfn mv(x: u8) -> u8 {\n    x + 2\n}\n"),
    ]);
    assert_eq!(labelled(&c, "mv").verdict, Verdict::MovedEdited);
}

#[test]
fn extracted_function_needs_reading() {
    let c = run(&[edit(
        "a.rs",
        "fn f(x: u8) -> u8 {\n    let y = x * 2;\n    y + 1\n}\n",
        "fn f(x: u8) -> u8 {\n    double(x) + 1\n}\n\nfn double(x: u8) -> u8 {\n    x * 2\n}\n",
    )]);
    assert!(labelled(&c, "f").verdict.needs_reading());
    assert!(labelled(&c, "double").verdict.needs_reading());
    // Only the blank line between them may be cosmetic.
    assert!(c.iter().filter(|c| !c.verdict.needs_reading()).all(|c| c.label.is_none()));
}

#[test]
fn yaml_reordered_keys_and_quotes_need_reading_for_now() {
    let c = run(&[edit("ci.yml", "build:\n  a: 1\n  b: 'x'\n", "build:\n  b: \"x\"\n  a: 1\n")]);
    assert!(!c.is_empty());
    assert!(c.iter().all(|c| c.verdict.needs_reading()));
}

#[test]
fn nix_reordered_attributes_need_reading_for_now() {
    let c = run(&[edit("a.nix", "{\n  a = 1;\n  b = 2;\n}\n", "{\n  b = 2;\n  a = 1;\n}\n")]);
    assert!(!c.is_empty());
    assert!(c.iter().all(|c| c.verdict.needs_reading()));
}

#[test]
fn method_inside_impl_is_its_own_change() {
    let c = run(&[edit(
        "a.rs",
        "struct S;\n\nimpl S {\n    fn a(&self) -> u8 { 1 }\n\n    fn b(&self, x: u8, y: u8) -> u8 { x + y }\n}\n",
        "struct S;\n\nimpl S {\n    fn a(&self) -> u8 { 2 }\n\n    fn b(\n        &self,\n        x: u8,\n        y: u8,\n    ) -> u8 {\n        x + y\n    }\n}\n",
    )]);
    assert!(labelled(&c, "a").verdict.needs_reading());
    assert!(matches!(labelled(&c, "b").verdict, Verdict::Cosmetic { .. }));
}
