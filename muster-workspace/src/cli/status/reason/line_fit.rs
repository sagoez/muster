//! Fitting a line a process wrote to the terminal it is shown on.

use console::Term;
use muster_domain::value::printable;
use unicode_width::UnicodeWidthChar;

/// The width a line is cut to when its stream is no terminal.
const FALLBACK_WIDTH: usize = 100;
/// Ends a line cut short to fit.
const ELLIPSIS: char = '…';
/// The tab a process's line may hold, expanded before it is cut.
const TAB: char = '\t';
/// Columns between tab stops, as a terminal sets them.
const TAB_STOP: usize = 8;

/// How many display columns a line of a process's output may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineFit(usize);

impl LineFit {
    /// The room a line drawn on `term` behind `indent` columns has: the
    /// terminal's width, or [`FALLBACK_WIDTH`] when it is no terminal, less
    /// the indent.
    pub fn on_terminal(term: &Term, indent: usize) -> Self {
        Self(
            term.size_checked()
                .map_or(FALLBACK_WIDTH, |(_, columns)| usize::from(columns))
                .saturating_sub(indent),
        )
    }

    /// Room for `width` columns.
    #[cfg(test)]
    pub fn of_width(width: usize) -> Self {
        Self(width)
    }

    /// A process's `line` fitted to one line: made printable and its tabs
    /// expanded first, so the cut counts every column the line takes and it
    /// never wraps to the start of the next.
    pub fn fitted(self, line: &str) -> String {
        self.truncated(&Self::expand_tabs(&printable(line)))
    }

    /// `text` with each tab replaced by the spaces up to the next tab stop.
    fn expand_tabs(text: &str) -> String {
        let mut column = 0;
        let mut expanded = String::new();
        for character in text.chars() {
            if character == TAB {
                let spaces = TAB_STOP - column % TAB_STOP;
                expanded.push_str(&" ".repeat(spaces));
                column += spaces;
            } else {
                column += character.width().unwrap_or(0);
                expanded.push(character);
            }
        }
        expanded
    }

    /// `text` cut to fit, ending in `…` when it was cut.
    fn truncated(self, text: &str) -> String {
        let fits = text.chars().map(|c| c.width().unwrap_or(0)).sum::<usize>() <= self.0;
        if fits {
            return text.to_string();
        }
        let ellipsis_width = ELLIPSIS.width().unwrap_or(1);
        let mut used = 0;
        let mut kept = String::new();
        for character in text.chars() {
            let char_width = character.width().unwrap_or(0);
            if used + char_width + ellipsis_width > self.0 {
                break;
            }
            used += char_width;
            kept.push(character);
        }
        kept.push(ELLIPSIS);
        kept
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tabs are expanded and controls escaped before the cut, so a fitted
    /// line never takes more columns than its width and cannot wrap.
    #[test]
    fn a_fitted_line_counts_every_column_it_takes() {
        let tabs = format!("start{}X■ db  failed", "\t".repeat(14));
        let fitted_tabs = LineFit::of_width(40).fitted(&tabs);
        assert!(!fitted_tabs.contains('\t'), "{fitted_tabs:?}");
        assert!(fitted_tabs.chars().count() <= 40, "{fitted_tabs:?}");
        let separators = format!("{}XX■ db  failed", "\u{2028}".repeat(7));
        let fitted_separators = LineFit::of_width(40).fitted(&separators);
        assert!(
            fitted_separators.chars().count() <= 40,
            "{fitted_separators:?}"
        );
        assert!(
            !fitted_separators.contains('\u{2028}'),
            "{fitted_separators:?}"
        );
    }

    /// A reason too wide for its line ends in `…`, measured by display width.
    #[test]
    fn a_wide_reason_is_cut_with_an_ellipsis() {
        assert_eq!(LineFit::of_width(10).truncated("short"), "short");
        assert_eq!(
            LineFit::of_width(10).truncated("Conflict. The name"),
            "Conflict.…"
        );
        assert_eq!(
            LineFit::of_width(7).truncated("日本語のテキスト"),
            "日本語…"
        );
    }
}
