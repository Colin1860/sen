//! The set of changed lines per file pair. This is what every change must account for.

use std::ops::Range;

use imara_diff::{Algorithm, Diff, InternedInput};

/// A region of changed lines, 0-based and half-open on both sides, as the diff reports it.
/// One side may be empty (pure insertion or removal).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    pub before: Range<usize>,
    pub after: Range<usize>,
}

/// Histogram line diff with git's indentation heuristic for slider placement.
/// A missing side counts as an empty file.
pub fn hunks(before: Option<&str>, after: Option<&str>) -> Vec<Hunk> {
    let input = InternedInput::new(before.unwrap_or(""), after.unwrap_or(""));
    let mut diff = Diff::compute(Algorithm::Histogram, &input);
    diff.postprocess_lines(&input);
    diff.hunks()
        .map(|h| Hunk {
            before: h.before.start as usize..h.before.end as usize,
            after: h.after.start as usize..h.after.end as usize,
        })
        .collect()
}

/// Number of lines as the diff counts them: a trailing newline does not start a new line.
pub fn line_count(text: &str) -> usize {
    imara_diff::sources::lines(text).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_edited_line() {
        let h = hunks(Some("a\nb\nc\n"), Some("a\nB\nc\n"));
        assert_eq!(h, vec![Hunk { before: 1..2, after: 1..2 }]);
    }

    #[test]
    fn added_file_is_all_added() {
        let h = hunks(None, Some("a\nb\n"));
        assert_eq!(h, vec![Hunk { before: 0..0, after: 0..2 }]);
    }

    #[test]
    fn missing_final_newline_is_a_change() {
        let h = hunks(Some("a\nb"), Some("a\nb\n"));
        assert_eq!(h, vec![Hunk { before: 1..2, after: 1..2 }]);
    }

    #[test]
    fn identical_has_no_hunks() {
        assert!(hunks(Some("x\n"), Some("x\n")).is_empty());
    }

    #[test]
    fn counts_lines() {
        assert_eq!(line_count(""), 0);
        assert_eq!(line_count("a"), 1);
        assert_eq!(line_count("a\n"), 1);
        assert_eq!(line_count("a\nb"), 2);
    }
}
