//! Principle 1: every changed line is accounted for, exactly once.

use std::collections::BTreeSet;
use std::path::PathBuf;

use proptest::prelude::*;
use sen_core::account::{changed_lines, covered_lines};
use sen_core::{FilePair, account};

/// Small texts over a tiny alphabet, so that edits, repeats and moves are common.
fn text() -> impl Strategy<Value = Option<String>> {
    let line = prop::sample::select(vec!["a", "b", "c", "fn f() {", "}", "", "    x"]);
    prop::option::weighted(0.9, (prop::collection::vec(line, 0..20), any::<bool>()))
        .prop_map(|o| o.map(|(ls, nl)| {
            let mut s = ls.join("\n");
            if nl && !s.is_empty() {
                s.push('\n');
            }
            s
        }))
}

fn files() -> impl Strategy<Value = Vec<FilePair>> {
    prop::collection::vec((text(), text()), 1..5).prop_map(|v| {
        v.into_iter()
            .enumerate()
            .filter(|(_, (b, a))| b.is_some() || a.is_some())
            .map(|(i, (before, after))| FilePair {
                old_path: before.as_ref().map(|_| PathBuf::from(format!("f{i}.rs"))),
                new_path: after.as_ref().map(|_| PathBuf::from(format!("g{i}.rs"))),
                before,
                after,
            })
            .collect()
    })
}

proptest! {
    #[test]
    fn lines_in_equal_lines_across_changes(files in files()) {
        let changes = account(&files);
        let covered = covered_lines(&changes);
        let unique: BTreeSet<_> = covered.iter().cloned().collect();
        prop_assert_eq!(covered.len(), unique.len(), "a line is in two changes");
        prop_assert_eq!(unique, changed_lines(&files));
    }
}
