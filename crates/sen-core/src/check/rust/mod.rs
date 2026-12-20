//! The Rust check: same tokens, ignoring comments and trailing commas.
//!
//! - Comments vanish when lexing. Doc comments become `#[doc = ...]` attributes, so a changed
//!   doc comment is a change.
//! - Attributes and macro bodies are compared exactly, trailing commas included: what they
//!   mean is up to the macro.
//! - A rename passes only if it is one-to-one and touches nothing but the item's own name and
//!   names bound inside the item (patterns, parameters, generics, lifetimes, labels). This is
//!   name-level, without resolution: see `RenameScope`.

mod imports;
mod scope;
mod tokens;

use std::collections::BTreeSet;
use std::path::Path;

pub use imports::{Imports, Meaning, ModulePath, check_imports, use_items};
pub use scope::RenameScope;
pub use tokens::{Tok, Tokens, compare, tokens, trivia_lines};

use super::{Compare, ImportCheck, Language};

/// The Rust check, as a [`Language`].
pub struct Rust;

impl Language for Rust {
    fn name(&self) -> &'static str {
        "Rust"
    }

    fn is_whole_item(&self, src: &str) -> bool {
        RenameScope::of(src).is_some()
    }

    fn compare(&self, before: &str, after: &str) -> Compare {
        compare(before, after)
    }

    fn same_file_tokens(&self, before: &str, after: &str) -> bool {
        matches!((tokens(before), tokens(after)), (Some(a), Some(b)) if a.toks == b.toks)
    }

    fn trivia_lines(&self, src: &str) -> Option<BTreeSet<usize>> {
        trivia_lines(src)
    }

    fn check_imports(
        &self,
        item_before: &str,
        file_before: (&str, &Path),
        file_after: (&str, &Path),
        renames: &[(String, String)],
    ) -> Option<ImportCheck> {
        check_imports(item_before, file_before, file_after, renames)
    }

    fn import_items(&self, src: &str) -> Option<Vec<(usize, usize, String)>> {
        use_items(src)
    }
}
