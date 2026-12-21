//! Principle 1: every changed line is accounted for, exactly once, whatever the backend says.
//! Principle 2: a wrong backend may cost extra reading but never hides a change.

use std::collections::BTreeSet;
use std::path::PathBuf;

use proptest::prelude::*;
use sen_core::account::{Grouping, changed_lines, covered_lines};
use sen_core::check::Compare;
use sen_core::check::rust::compare;
use sen_core::{Claim, FilePair, Relation, Span, Verdict, account};

/// Small texts over a tiny alphabet, so that edits, repeats and moves are common.
fn text() -> impl Strategy<Value = Option<String>> {
    let line = prop::sample::select(vec!["a", "b", "fn f() {}", "fn f() {", "}", "", "    x();", "use a::b;"]);
    prop::option::weighted(0.9, (prop::collection::vec(line, 0..16), any::<bool>())).prop_map(|o| {
        o.map(|(ls, nl)| {
            let mut s = ls.join("\n");
            if nl && !s.is_empty() {
                s.push('\n');
            }
            s
        })
    })
}

fn files() -> impl Strategy<Value = Vec<FilePair>> {
    prop::collection::vec((text(), text(), any::<bool>()), 1..4).prop_map(|v| {
        v.into_iter()
            .enumerate()
            .filter(|(_, (b, a, _))| b.is_some() || a.is_some())
            .map(|(i, (before, after, rename))| FilePair {
                old_path: before.as_ref().map(|_| PathBuf::from(format!("f{i}.rs"))),
                new_path: after
                    .as_ref()
                    .map(|_| PathBuf::from(if rename { format!("g{i}.rs") } else { format!("f{i}.rs") })),
                before,
                after,
            })
            .collect()
    })
}

const RELATIONS: [Relation; 9] = [
    Relation::Same,
    Relation::Moved,
    Relation::Renamed,
    Relation::Reordered,
    Relation::Edited,
    Relation::Extracted,
    Relation::Inlined,
    Relation::Added,
    Relation::Deleted,
];

/// Random spans over existing and made-up paths, often out of range or overlapping.
fn claims() -> impl Strategy<Value = Vec<Claim>> {
    let span = (prop::sample::select(vec!["f0.rs", "f1.rs", "g0.rs", "g1.rs", "nope.rs"]), 0usize..18, 0usize..6)
        .prop_map(|(p, start, len)| Span { path: p.into(), lines: start..=start + len });
    let claim = (
        prop::collection::vec(span.clone(), 0..3),
        prop::collection::vec(span, 0..3),
        prop::sample::select(RELATIONS.to_vec()),
    )
        .prop_map(|(before, after, relation)| Claim {
            before,
            after,
            relation,
            label: "random".into(),
            kind: None,
            parent: None,
        });
    prop::collection::vec(claim, 0..8)
}

fn grouping() -> impl Strategy<Value = Grouping> {
    prop::sample::select(vec![Grouping::Item, Grouping::Hunk])
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn lines_in_equal_lines_across_changes(files in files(), claims in claims(), g in grouping()) {
        let changes = account(&files, &claims, g);
        let covered = covered_lines(&changes);
        let unique: BTreeSet<_> = covered.iter().cloned().collect();
        prop_assert_eq!(covered.len(), unique.len(), "a line is in two changes");
        prop_assert_eq!(unique, changed_lines(&files));
        for c in &changes {
            let regions = || c.before.iter().chain(&c.after);
            prop_assert!(regions().any(|r| !r.changed.is_empty()), "change without changed lines");
            for r in regions() {
                for l in &r.changed {
                    prop_assert!(r.item.start <= l.start && l.end <= r.item.end, "changed lines outside item");
                }
            }
        }
    }

    /// A backend that claims every file is the same as before, over whole files.
    #[test]
    fn hostile_backend_hides_nothing(files in files(), g in grouping()) {
        let whole = |p: &Option<PathBuf>, t: &Option<String>| match (p, t) {
            (Some(p), Some(t)) if !t.is_empty() => vec![Span { path: p.clone(), lines: 1..=t.split_inclusive('\n').count() }],
            _ => vec![],
        };
        let claims: Vec<Claim> = files
            .iter()
            .map(|f| Claim {
                before: whole(&f.old_path, &f.before),
                after: whole(&f.new_path, &f.after),
                relation: Relation::Same,
                label: "trust me".into(),
                kind: None,
                parent: None,
            })
            .collect();
        for c in account(&files, &claims, g) {
            // Lines no claim took may be cosmetic on their own: then each of them must be
            // only whitespace or a comment in its file.
            if c.label.is_none() && !c.verdict.needs_reading() {
                for (regions, before) in [(&c.before, true), (&c.after, false)] {
                    for r in regions {
                        let f = files.iter().find(|f| if before { f.old_path.as_ref() } else { f.new_path.as_ref() } == Some(&r.path)).unwrap();
                        let text = if before { f.before.as_deref() } else { f.after.as_deref() }.unwrap();
                        let trivia = sen_core::check::rust::trivia_lines(text).unwrap_or_default();
                        for l in r.changed.iter().flat_map(|l| l.iter()) {
                            prop_assert!(trivia.contains(&l), "line {l} of {:?} is not trivia: {:?}", r.path, c.verdict);
                        }
                    }
                }
                continue;
            }
            // Anything else that needs no reading must really be the same code on both sides.
            if !c.verdict.needs_reading() {
                let (b, a) = (&c.before[0], &c.after[0]);
                let text = |p: &PathBuf, before: bool| {
                    let f = files.iter().find(|f| if before { f.old_path.as_ref() } else { f.new_path.as_ref() } == Some(p)).unwrap();
                    if before { f.before.clone().unwrap() } else { f.after.clone().unwrap() }
                };
                let (bt, at) = (text(&b.path, true), text(&a.path, false));
                prop_assert!(bt == at || compare(&bt, &at) == Compare::SameTokens, "{:?}", c.verdict);
            }
        }
    }
}

#[test]
fn hostile_backend_on_a_real_edit() {
    let f = FilePair {
        old_path: Some("a.rs".into()),
        new_path: Some("a.rs".into()),
        before: Some("fn f() -> u8 { 1 }\n".into()),
        after: Some("fn f() -> u8 { 2 }\n".into()),
    };
    let claims = [Claim {
        before: vec![Span { path: "a.rs".into(), lines: 1..=1 }],
        after: vec![Span { path: "a.rs".into(), lines: 1..=1 }],
        relation: Relation::Same,
        label: "trust me".into(),
        kind: None,
        parent: None,
    }];
    let c = account(&[f], &claims, Grouping::Item);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].verdict, Verdict::Unexplained { claimed: Some(Relation::Same) });
}
