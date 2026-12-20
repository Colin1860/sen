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

/// A range of whole lines in one file, 1-based and inclusive.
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
    /// For example "function area".
    pub label: String,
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

/// A group of changed lines with one kind. Every changed line belongs to exactly one `Change`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// Changed lines on the before side (removed or moved away).
    pub before: Vec<Span>,
    /// Changed lines on the after side (added or moved here).
    pub after: Vec<Span>,
    pub kind: Kind,
    pub evidence: Evidence,
    pub caveats: Vec<Caveat>,
    /// The whole items to show around the changed lines. The UI never shows less than this.
    pub context: Context,
    /// A short label, for example a function name. Empty when unknown.
    pub label: String,
}

/// The enclosing item on each side: a function, type, Nix binding or YAML section,
/// or the whole file when no item is known.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Context {
    pub before: Vec<Span>,
    pub after: Vec<Span>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Kind {
    Unexplained,
    MovedEdited,
    Extracted,
    Inlined,
    Moved,
    Renamed,
    Reordered,
    Cosmetic,
}

impl Kind {
    /// Whether lines of this kind still need careful reading.
    pub fn needs_reading(self) -> bool {
        matches!(self, Kind::Unexplained | Kind::MovedEdited | Kind::Extracted | Kind::Inlined)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Evidence {
    SameText,
    SameTokens,
    SameAst,
    SameValue,
    SameDerivation,
    BackendOnly,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Caveat {
    ImportsChanged,
    AttributesChanged,
    VisibilityChanged,
    InsideMacro,
    OrderMatters,
}

/// Proposes claims about a set of file pairs. The core checks every claim.
pub trait Backend {
    fn name(&self) -> &str;
    /// Sees all files at once: moves cross file boundaries.
    fn analyze(&self, files: &[FilePair]) -> eyre::Result<Vec<Claim>>;
}
