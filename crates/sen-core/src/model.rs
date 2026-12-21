//! The data model shared by backends, the core and the app. See DESIGN.md, "The backend boundary".

use std::ops::RangeInclusive;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// One file before and after. `None` content means the file does not exist on that side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilePair {
    pub old_path: Option<PathBuf>,
    pub new_path: Option<PathBuf>,
    pub before: Option<String>,
    pub after: Option<String>,
}

/// A range of whole lines in one file, 1-based and inclusive. Used by backends.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Span {
    pub path: PathBuf,
    pub lines: RangeInclusive<usize>,
}

/// What a backend believes. Untrusted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    /// Many-to-many, so that extract and inline fit later.
    pub before: Vec<Span>,
    pub after: Vec<Span>,
    pub relation: Relation,
    /// The item's name, for example "area".
    pub label: String,
    /// What the item is, in the backend's words: "function", "impl", "module", ...
    #[serde(default)]
    pub kind: Option<String>,
    /// The name of the item it sits in, for example the `impl` or `mod tests`.
    #[serde(default)]
    pub parent: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Relation {
    Same,
    Moved,
    Renamed,
    Reordered,
    Edited,
    Extracted,
    Inlined,
    Added,
    Deleted,
}

/// Lines `start..=end`, 1-based.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Lines {
    pub start: usize,
    pub end: usize,
}

impl Lines {
    pub fn iter(self) -> RangeInclusive<usize> {
        self.start..=self.end
    }

    pub fn contains(self, line: usize) -> bool {
        self.start <= line && line <= self.end
    }
}

/// A group of changed lines with one verdict. Every changed line belongs to exactly one `Change`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// The item's name, for example "insert". `None` for lines outside any known item.
    pub label: Option<String>,
    /// What the item is, as the backend says: "function", "impl", "module", ...
    #[serde(default)]
    pub kind: Option<String>,
    /// The item it sits in, for example an `impl` block or `mod tests`.
    #[serde(default)]
    pub parent: Option<String>,
    /// Empty when there is nothing to show on that side (an added or deleted item).
    /// Several regions only for extract and inline, later.
    pub before: Vec<Region>,
    pub after: Vec<Region>,
    pub verdict: Verdict,
    /// Facts sen checked that do not change the verdict, to help reading it.
    #[serde(default)]
    pub hints: Vec<Hint>,
}

/// Something checked about a change, told to the reader; the verdict stays as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum Hint {
    /// Every changed line is part of a `use` item (or blank): only imports changed. The
    /// `use` items as written, before and after; ones on both sides unchanged are left out.
    ImportsOnly { removed: Vec<String>, added: Vec<String> },
    /// Code that moved and changed on the way: the lines that differ between its two copies,
    /// by file line. The rest only moved.
    EditedInMove { before: Vec<Lines>, after: Vec<Lines> },
    /// The item is test code: why, in a few words ("marked #[test]", "a test file").
    Test { why: String },
}

/// One side of a change: the whole item to show, and the changed lines in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Region {
    pub path: PathBuf,
    /// The enclosing item, or the whole file when none is known. Never less than this is shown.
    pub item: Lines,
    /// Highlighted lines, each inside `item`. Empty when only the other side changed.
    pub changed: Vec<Lines>,
}

/// What the core concluded about a change. Only checked verdicts need no reading.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum Verdict {
    /// Not explained by any check. `claimed`: the backend's unchecked guess, if any.
    Unexplained { claimed: Option<Relation> },
    /// Moved, and also edited: the edit needs reading.
    MovedEdited,
    /// Same code in another place.
    Moved { evidence: Evidence, caveats: Vec<Caveat> },
    /// Same code in another order, where order does not matter.
    Reordered { evidence: Evidence, caveats: Vec<Caveat> },
    /// Same tokens up to a one-to-one renaming of the item's name and its own locals.
    Renamed { renames: Vec<Rename>, caveats: Vec<Caveat> },
    /// Only formatting or comments differ.
    Cosmetic { evidence: Evidence, caveats: Vec<Caveat> },
}

impl Verdict {
    /// Whether the change still needs careful reading.
    pub fn needs_reading(&self) -> bool {
        matches!(self, Verdict::Unexplained { .. } | Verdict::MovedEdited)
    }

    pub fn name(&self) -> &'static str {
        match self {
            Verdict::Unexplained { .. } => "Unexplained",
            Verdict::MovedEdited => "MovedEdited",
            Verdict::Moved { .. } => "Moved",
            Verdict::Reordered { .. } => "Reordered",
            Verdict::Renamed { .. } => "Renamed",
            Verdict::Cosmetic { .. } => "Cosmetic",
        }
    }

    pub fn caveats(&self) -> &[Caveat] {
        match self {
            Verdict::Unexplained { .. } | Verdict::MovedEdited => &[],
            Verdict::Moved { caveats, .. }
            | Verdict::Reordered { caveats, .. }
            | Verdict::Renamed { caveats, .. }
            | Verdict::Cosmetic { caveats, .. } => caveats,
        }
    }

    pub(crate) fn caveats_mut(&mut self) -> Option<&mut Vec<Caveat>> {
        match self {
            Verdict::Unexplained { .. } | Verdict::MovedEdited => None,
            Verdict::Moved { caveats, .. }
            | Verdict::Reordered { caveats, .. }
            | Verdict::Renamed { caveats, .. }
            | Verdict::Cosmetic { caveats, .. } => Some(caveats),
        }
    }

    /// Order in a list: what needs reading first.
    pub(crate) fn rank(&self) -> u8 {
        match self {
            Verdict::Unexplained { .. } => 0,
            Verdict::MovedEdited => 1,
            Verdict::Moved { .. } => 2,
            Verdict::Renamed { .. } => 3,
            Verdict::Reordered { .. } => 4,
            Verdict::Cosmetic { .. } => 5,
        }
    }
}

/// How a checked verdict was proven.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Evidence {
    SameText,
    SameTokens,
    SameAst,
    SameValue,
    SameDerivation,
}

/// Something that may make the same text behave differently. Shown with the change.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Caveat {
    /// Names used in the item are imported from elsewhere, or no longer imported.
    ImportsChanged(Vec<ImportChange>),
    /// The `*` imports of the old and new file differ.
    GlobImportsChanged,
    /// The item uses `self::` or `super::` and moved to another module.
    RelativePathsMoved,
    /// The imports could not be compared, because a file did not parse.
    ImportsUnknown,
    AttributesChanged,
    VisibilityChanged,
    /// A renamed name occurs inside a macro body or attribute.
    InsideMacro,
    OrderMatters,
}

/// How the meaning of a name used in an item changed between its old and new file.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ImportChange {
    pub name: String,
    /// The imported path, or `None` when the name is not imported in that file.
    pub before: Option<String>,
    pub after: Option<String>,
}

/// One name renamed inside a change.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rename {
    pub before: String,
    pub after: String,
}

/// One item of a file, as a backend sees it: name, kind, the item it sits in, and its lines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub name: String,
    /// In the backend's words: "function", "impl", "module", ...
    pub kind: String,
    /// The enclosing items' names, `::`-separated from the outside in.
    pub parent: Option<String>,
    /// 1-based, inclusive.
    pub start: usize,
    pub end: usize,
}

/// What a backend knows about code. Nothing it says is trusted: the core checks every claim,
/// and items are only used to name and find code, never to decide a verdict.
pub trait Backend: Send + Sync {
    fn name(&self) -> &str;
    /// Sees all files at once: moves cross file boundaries.
    fn analyze(&self, files: &[FilePair]) -> eyre::Result<Vec<Claim>>;
    /// The items of one file, outermost first. Empty if the backend does not know the language.
    fn items(&self, _path: &str, _text: &str) -> Vec<Item> {
        Vec::new()
    }
    /// Items and reference sites of one whole version, for callers and go to definition.
    /// `files`: path and text of every file. `root`: a directory holding the version's build
    /// manifests (`Cargo.toml`) at their paths, nothing else. `None` if the backend cannot.
    fn index(&self, _files: &[(String, String)], _root: &std::path::Path) -> Option<crate::nav::CodeIndex> {
        None
    }
    /// Whether `index` uses this file, so that only those are read.
    fn can_index(&self, _path: &str) -> bool {
        false
    }
}
