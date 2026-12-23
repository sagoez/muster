use std::io::Write;

use getset::{CopyGetters, Getters};
use muster_domain::value::printable;
use typed_builder::TypedBuilder;
use unicode_width::UnicodeWidthStr;

use super::{columns::Columns, row_kind::RowKind};

/// Between a mark and its line.
const MARK_GAP: &str = " ";
/// Between a padded label and its detail.
pub(crate) const LABEL_GAP: &str = "  ";
/// Indent of a dimmed detail line under its mark.
pub(crate) const NOTE_INDENT: &str = "  ";

/// One line of command output: an optional labeled fact with a status kind,
/// and the dimmed detail lines under it.
#[derive(Clone, Debug, Getters, CopyGetters, TypedBuilder)]
pub struct Row {
    /// Status kind driving the mark, its colour and the stream.
    #[getset(get_copy = "pub")]
    kind: RowKind,
    /// Optional label, padded to the widest so the details line up.
    #[builder(default)]
    #[getset(get = "pub")]
    label: Option<String>,
    /// Optional word after the label saying how its subject stands, padded
    /// to the widest so the facts after it line up.
    #[builder(default)]
    #[getset(get = "pub")]
    word: Option<String>,
    /// The fact itself.
    #[getset(get = "pub")]
    detail: String,
    /// Dimmed lines under the fact, such as why it failed.
    #[builder(default)]
    #[getset(get = "pub")]
    notes: Vec<String>,
}

impl Row {
    /// An unlabeled row of the given kind, its detail made [`printable`].
    pub fn unlabeled(kind: RowKind, detail: impl Into<String>) -> Self {
        Row::builder()
            .kind(kind)
            .detail(printable(&detail.into()))
            .build()
    }

    /// A labeled row, its label and detail made [`printable`].
    pub fn labeled(kind: RowKind, label: impl Into<String>, detail: impl Into<String>) -> Self {
        Row::builder()
            .kind(kind)
            .label(Some(printable(&label.into())))
            .detail(printable(&detail.into()))
            .build()
    }

    /// A labeled row whose `word` says how its subject stands, before its
    /// `facts`, each made [`printable`].
    pub fn stated(
        kind: RowKind,
        label: impl Into<String>,
        word: impl Into<String>,
        facts: impl Into<String>,
    ) -> Self {
        Row::builder()
            .kind(kind)
            .label(Some(printable(&label.into())))
            .word(Some(printable(&word.into())))
            .detail(printable(&facts.into()))
            .build()
    }

    /// The row with `note`, made [`printable`], as a dimmed line under it.
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.notes.push(printable(&note.into()));
        self
    }

    /// A warning saying `text`, so a command whose output is data still says
    /// something the person should know.
    pub fn warning(text: impl Into<String>) -> Self {
        Self::unlabeled(RowKind::Hint, text)
    }

    /// Its label and word padded to `columns`, then its detail as it is, so a
    /// listed value keeps its own trailing blanks; just the detail without a
    /// label. With no detail, the padding is dropped.
    pub(crate) fn labeled_text(&self, columns: Columns) -> String {
        let Some(label) = self.label() else {
            return self.detail().clone();
        };
        let mut text = format!("{label}{}", Self::padding(label, columns.label()));
        if let Some(word) = self.word() {
            text.push_str(&format!(
                "{LABEL_GAP}{word}{}",
                Self::padding(word, columns.word())
            ));
        }
        if self.detail().is_empty() {
            return text.trim_end().to_string();
        }
        format!("{text}{LABEL_GAP}{}", self.detail())
    }

    /// The spaces that pad `text` to `width` display columns.
    fn padding(text: &str, width: usize) -> String {
        " ".repeat(width.saturating_sub(UnicodeWidthStr::width(text)))
    }

    /// The row as styled plain lines: its coloured mark, its label and word
    /// padded to `columns` and its detail, then each note dimmed and indented
    /// under it. An unmarked dim row is dimmed whole.
    pub fn plain_line(&self, columns: Columns) -> String {
        let text = self.labeled_text(columns);
        let mut line = match (self.kind().styled_mark(), self.kind()) {
            (Some(mark), _) => format!("{mark}{MARK_GAP}{text}"),
            (None, RowKind::Dim) => RowKind::dimmed(&text),
            (None, _) => text,
        };
        for note in self.notes() {
            line.push_str(&format!("\n{NOTE_INDENT}{}", RowKind::dimmed(note)));
        }
        line
    }

    /// Prints the row's plain lines to stderr. anstream strips styling where
    /// stderr cannot show it; a stderr that cannot be written leaves the exit
    /// code to tell.
    pub fn print_on_stderr(&self) {
        let _ = writeln!(
            anstream::stderr(),
            "{}",
            self.plain_line(Columns::default())
        );
    }
}
