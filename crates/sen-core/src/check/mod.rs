//! Checks per language. A check proves that two pieces of code mean the same, or says it
//! cannot; accounting only trusts what a check proved.

use std::collections::BTreeSet;
use std::path::Path;

use crate::model::ImportChange;

pub mod rust;

/// What sen can check in one language. Every method may answer "cannot tell" (`None`,
/// `false`, [`Compare::Different`]); then nothing is taken on trust and the lines need reading.
pub trait Language: Sync {
    fn name(&self) -> &'static str;

    /// Whether `src` is one whole item (function, type, impl, ...). Only whole items are
    /// compared: a moved closing brace can change what a block holds.
    fn is_whole_item(&self, src: &str) -> bool;

    /// Compares two versions of one item.
    fn compare(&self, before: &str, after: &str) -> Compare;

    /// Whether two whole files differ only in whitespace and comments.
    fn same_file_tokens(&self, before: &str, after: &str) -> bool;

    /// Lines (1-based) that hold only whitespace or plain comments, outside any literal.
    fn trivia_lines(&self, _src: &str) -> Option<BTreeSet<usize>> {
        None
    }

    /// For an item moved or renamed from one file to another: which of the names it uses
    /// now mean something else.
    fn check_imports(
        &self,
        _item_before: &str,
        _file_before: (&str, &Path),
        _file_after: (&str, &Path),
        _renames: &[(String, String)],
    ) -> Option<ImportCheck> {
        None
    }

    /// The import statements of a file: first and last line, and their text on one line.
    fn import_items(&self, _src: &str) -> Option<Vec<(usize, usize, String)>> {
        None
    }
}

/// The language of a file, if sen has checks for it.
pub fn language_of(path: &Path) -> Option<&'static dyn Language> {
    match path.extension()?.to_str()? {
        "rs" => Some(&rust::Rust),
        _ => None,
    }
}

/// The language both paths are in, if it is the same one.
pub fn common_language(a: &Path, b: &Path) -> Option<&'static dyn Language> {
    let (la, lb) = (language_of(a)?, language_of(b)?);
    (la.name() == lb.name()).then_some(la)
}

/// Result of comparing two pieces of code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Compare {
    SameTokens,
    /// Same tokens up to these renames (old, new). `in_macro`: a renamed name occurs in a
    /// macro body or attribute, where hygiene and macro rules may treat it differently.
    Renamed {
        renames: Vec<(String, String)>,
        in_macro: bool,
    },
    Different,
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
