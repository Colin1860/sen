//! Navigation over one version of the code: its items, and what each reference site in them
//! points to. A backend builds the index; the questions are answered here, the same way for
//! every backend.
//!
//! Every answer is exact or says it is not: a site resolves to one definition, to one of
//! several, to something outside the repository, or to nothing known (with the reason).
//! Unresolved sites that carry an item's name are shown as possible uses, never as uses.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::model::Lines;

/// One version's items and reference sites.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CodeIndex {
    pub items: Vec<IndexItem>,
    pub sites: Vec<Site>,
    /// A declaration and an implementation of it, by item id: a call to the declaration
    /// (a trait method) may run the implementation.
    pub dispatch: Vec<(String, String)>,
    /// How many call sites could not be resolved, by reason.
    pub unresolved: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexItem {
    /// The backend's id, unique in the index.
    pub id: String,
    pub name: String,
    pub kind: String,
    pub parent: Option<String>,
    pub path: String,
    pub start: usize,
    pub end: usize,
}

/// One place in the code that names something: a call, or a mention as a value or type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    pub path: String,
    /// 1-based.
    pub line: usize,
    /// Byte offset of the name in the file, and its length.
    pub at: usize,
    pub len: usize,
    /// The name as written.
    pub name: String,
    pub call: bool,
    /// The innermost item the site is in, by id; none at file level.
    pub from: Option<String>,
    pub answer: Answer,
}

/// What a site refers to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Answer {
    /// Items of the repository, by id. Several: it reaches one of them.
    Defs { ids: Vec<String> },
    /// A module-level value (`const`, `static`).
    Value { path: String, name: String },
    /// Outside the repository.
    External,
    /// Not known, and why.
    Unknown { why: String },
}

/// How one item uses another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// Calls it.
    Calls,
    /// Calls something that is it or one of a few others (a `#[cfg]` twin, say).
    MayCall,
    /// Calls a trait method it implements.
    ThroughTrait,
    /// Names it without calling it: passes it, or uses it as a type.
    Mentions,
    /// Calls something of the same name that could not be resolved. Not checked.
    Possibly,
}

/// One user of an item: the item the uses are in (none at file level), and where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub item: Option<IndexItem>,
    pub path: String,
    pub lines: Vec<usize>,
    pub how: How,
}

/// Items that can reach one item through calls, by distance.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reach {
    /// `(item, distance)`, nearest first, at most the limit asked for.
    pub items: Vec<(IndexItem, usize)>,
    /// Whether more were left out.
    pub truncated: bool,
}

impl CodeIndex {
    pub fn item(&self, id: &str) -> Option<&IndexItem> {
        self.items.iter().find(|i| i.id == id)
    }

    /// The item named `name` in `path` around `lines`; the closest fit if several overlap.
    pub fn find(&self, path: &str, name: &str, lines: Lines) -> Option<&IndexItem> {
        self.items
            .iter()
            .filter(|i| i.path == path && i.name == name && i.start <= lines.end && lines.start <= i.end)
            .min_by_key(|i| i.start.abs_diff(lines.start) + i.end.abs_diff(lines.end))
    }

    /// Declarations an item implements, by id.
    fn implemented(&self, id: &str) -> Vec<&str> {
        self.dispatch.iter().filter(|(_, i)| i == id).map(|(d, _)| d.as_str()).collect()
    }

    /// Who uses an item, grouped by the item each use is in. Unresolved calls of the same
    /// name come last, as `Possibly`.
    pub fn users(&self, id: &str) -> Vec<User> {
        let Some(target) = self.item(id) else { return Vec::new() };
        let decls = self.implemented(id);
        let mut found: BTreeMap<(How, Option<&str>, &str), BTreeSet<usize>> = BTreeMap::new();
        for s in &self.sites {
            if s.from.as_deref() == Some(id) {
                continue; // recursion is not a use from elsewhere
            }
            let how = match &s.answer {
                Answer::Defs { ids } if ids.iter().any(|d| d == id) => match (s.call, ids.len()) {
                    (false, _) => How::Mentions,
                    (true, 1) => How::Calls,
                    (true, _) => How::MayCall,
                },
                Answer::Defs { ids } if s.call && ids.iter().any(|d| decls.contains(&d.as_str())) => How::ThroughTrait,
                Answer::Unknown { .. } if s.call && s.name == target.name => How::Possibly,
                _ => continue,
            };
            found.entry((how, s.from.as_deref(), &s.path)).or_default().insert(s.line);
        }
        found
            .into_iter()
            .map(|((how, from, path), lines)| User {
                item: from.and_then(|f| self.item(f)).cloned(),
                path: path.to_owned(),
                lines: lines.into_iter().collect(),
                how,
            })
            .collect()
    }

    /// Items that can reach `id` through calls (also through a trait), up to `depth` steps,
    /// at most `limit` of them.
    pub fn reach(&self, id: &str, depth: usize, limit: usize) -> Reach {
        // Callee to callers, over call edges only.
        let mut callers: HashMap<&str, BTreeSet<&str>> = HashMap::new();
        for s in self.sites.iter().filter(|s| s.call) {
            let (Some(from), Answer::Defs { ids }) = (&s.from, &s.answer) else { continue };
            for d in ids {
                callers.entry(d).or_default().insert(from);
            }
        }
        for (decl, imp) in &self.dispatch {
            if let Some(c) = callers.get(decl.as_str()).cloned() {
                callers.entry(imp).or_default().extend(c);
            }
        }
        let mut seen: BTreeSet<&str> = BTreeSet::from([id]);
        let mut queue = VecDeque::from([(id, 0)]);
        let mut out = Reach::default();
        while let Some((cur, d)) = queue.pop_front() {
            if d == depth {
                continue;
            }
            for &c in callers.get(cur).into_iter().flatten() {
                if !seen.insert(c) {
                    continue;
                }
                if out.items.len() == limit {
                    out.truncated = true;
                    return out;
                }
                if let Some(item) = self.item(c) {
                    out.items.push((item.clone(), d + 1));
                }
                queue.push_back((c, d + 1));
            }
        }
        out
    }

    /// The site whose name covers byte `at` of `path`.
    pub fn site_at(&self, path: &str, at: usize) -> Option<&Site> {
        self.sites.iter().find(|s| s.path == path && s.at <= at && at < s.at + s.len.max(1))
    }

    /// Unresolved call sites over all sites that are calls, as a share; for saying how
    /// complete a list of callers can be.
    pub fn unresolved_calls(&self) -> (usize, usize) {
        let unknown: usize = self.unresolved.values().sum();
        let calls = self.sites.iter().filter(|s| s.call).count();
        (unknown, calls)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, path: &str, start: usize, end: usize) -> IndexItem {
        IndexItem {
            id: id.into(),
            name: id.into(),
            kind: "function".into(),
            parent: None,
            path: path.into(),
            start,
            end,
        }
    }

    fn site(from: &str, line: usize, name: &str, call: bool, answer: Answer) -> Site {
        Site {
            path: "a.rs".into(),
            line,
            at: line * 100,
            len: name.len(),
            name: name.into(),
            call,
            from: Some(from.into()),
            answer,
        }
    }

    fn defs(ids: &[&str]) -> Answer {
        Answer::Defs { ids: ids.iter().map(|s| s.to_string()).collect() }
    }

    fn index() -> CodeIndex {
        CodeIndex {
            items: vec![
                item("f", "a.rs", 1, 3),
                item("g", "a.rs", 5, 9),
                item("h", "a.rs", 11, 15),
                item("t", "a.rs", 17, 17),
                item("k", "a.rs", 19, 25),
            ],
            sites: vec![
                site("g", 6, "f", true, defs(&["f"])),
                site("g", 7, "f", true, defs(&["f"])),
                site("h", 12, "f", false, defs(&["f"])),
                site("h", 13, "f", true, Answer::Unknown { why: "unknown receiver type".into() }),
                site("k", 20, "g", true, defs(&["g"])),
                site("k", 21, "t", true, defs(&["t"])),
                site("f", 2, "f", true, defs(&["f"])),
            ],
            dispatch: vec![("t".into(), "f".into())],
            unresolved: BTreeMap::from([("unknown receiver type".into(), 1)]),
        }
    }

    #[test]
    fn users_by_how_and_item() {
        let users = index().users("f");
        let got: Vec<(How, Option<&str>, &[usize])> =
            users.iter().map(|u| (u.how, u.item.as_ref().map(|i| i.id.as_str()), u.lines.as_slice())).collect();
        assert_eq!(
            got,
            [
                (How::Calls, Some("g"), &[6, 7][..]),
                (How::ThroughTrait, Some("k"), &[21][..]),
                (How::Mentions, Some("h"), &[12][..]),
                (How::Possibly, Some("h"), &[13][..]),
            ]
        );
    }

    #[test]
    fn reach_goes_through_callers_and_traits() {
        let r = index().reach("f", 3, 10);
        let got: Vec<(&str, usize)> = r.items.iter().map(|(i, d)| (i.id.as_str(), *d)).collect();
        assert_eq!(got, [("g", 1), ("k", 1)]);
        assert!(!r.truncated);
        assert_eq!(index().reach("f", 3, 1).items.len(), 1);
        assert!(index().reach("f", 3, 1).truncated);
    }

    #[test]
    fn find_and_site_at() {
        let i = index();
        assert_eq!(i.find("a.rs", "g", Lines { start: 6, end: 6 }).map(|i| i.id.as_str()), Some("g"));
        assert_eq!(i.find("a.rs", "g", Lines { start: 11, end: 12 }), None);
        assert_eq!(i.site_at("a.rs", 600).map(|s| s.line), Some(6));
        assert_eq!(i.site_at("a.rs", 601), None);
    }
}
