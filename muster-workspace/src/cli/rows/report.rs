use std::io::{self, Write};

#[cfg(test)]
use anstream::adapter::strip_str;
use getset::{CopyGetters, Getters};
use muster_domain::value::printable;
use typed_builder::TypedBuilder;

use super::{columns::Columns, noun::Noun, row::Row, row_kind::RowKind};

/// Separator between the parts of a summary line, and between the facts on
/// a line.
pub(crate) const SUMMARY_SEPARATOR: &str = " · ";
/// Summary word for passing rows.
const SUMMARY_OK: &str = "ok";
/// Summary word for failing rows, the word `ps` counts failed processes by.
const SUMMARY_FAILED: &str = "failed";

/// A command's full output: a titled set of rows, an optional summary the
/// interactive layout closes with, what to run next, and whether the
/// command failed.
#[derive(Clone, Debug, Getters, CopyGetters, TypedBuilder)]
pub struct Report {
    /// Opening title, e.g. `muster doctor`.
    #[getset(get = "pub")]
    title: String,
    /// The facts, in display order.
    #[getset(get = "pub")]
    rows: Vec<Row>,
    /// Optional closing line, e.g. `1 failed · 5 ok`.
    #[builder(default)]
    #[getset(get = "pub")]
    summary: Option<String>,
    /// What to run next, such as `Run muster logs api to see why it failed.`
    #[builder(default)]
    #[getset(get = "pub")]
    next_step: Option<String>,
    /// Whether the command failed, which closes the interactive layout as a
    /// failure.
    #[builder(default)]
    #[getset(get_copy = "pub")]
    failed: bool,
}

impl Report {
    /// A report over `rows` titled `title`, made [`printable`].
    pub fn new(title: impl Into<String>, rows: Vec<Row>) -> Self {
        Report::builder()
            .title(printable(&title.into()))
            .rows(rows)
            .build()
    }

    /// Attaches the summary line.
    pub fn with_summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = Some(summary.into());
        self
    }

    /// Attaches the [`Self::tally`] of its rows as the summary, when there is
    /// one.
    pub fn with_tally(mut self) -> Self {
        self.summary = Self::tally(&self.rows).or(self.summary);
        self
    }

    /// Attaches what to run next, made [`printable`], when there is
    /// something to run.
    pub fn with_next_step(mut self, next_step: Option<String>) -> Self {
        self.next_step = next_step.map(|step| printable(&step));
        self
    }

    /// Marks whether the command `failed`.
    pub fn with_failure(mut self, failed: bool) -> Self {
        self.failed = failed;
        self
    }

    /// A summary counting the labeled `rows` by kind, failed first and zero
    /// counts left out, such as `1 failed · 2 ok`, or `None` when no row is
    /// labeled.
    pub fn tally(rows: &[Row]) -> Option<String> {
        let parts: Vec<String> = [RowKind::Fail, RowKind::Ok, RowKind::Hint]
            .into_iter()
            .filter_map(|kind| Self::counted(rows, kind))
            .collect();
        (!parts.is_empty()).then(|| parts.join(SUMMARY_SEPARATOR))
    }

    /// How many of `rows` are labeled and of `kind`, in the summary's words,
    /// or `None` when there are none or the summary leaves the kind out.
    fn counted(rows: &[Row], kind: RowKind) -> Option<String> {
        let count = rows
            .iter()
            .filter(|row| row.label().is_some() && row.kind() == kind)
            .count();
        if count == 0 {
            return None;
        }
        match kind {
            RowKind::Fail => Some(format!("{count} {SUMMARY_FAILED}")),
            RowKind::Ok => Some(format!("{count} {SUMMARY_OK}")),
            RowKind::Hint => Some(Noun::Hint.counted(count)),
            RowKind::Idle | RowKind::Plain | RowKind::Dim => None,
        }
    }

    /// Writes its rows as styled plain lines, warnings and problems to `err`
    /// and everything else to `out`, then what to run next to `out`.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of a failed write.
    pub fn write_split(&self, out: &mut dyn Write, err: &mut dyn Write) -> io::Result<()> {
        let columns = Columns::of(&self.rows);
        for row in &self.rows {
            let stream: &mut dyn Write = if row.kind().on_stderr() {
                &mut *err
            } else {
                &mut *out
            };
            Self::write_row(stream, row, columns)?;
        }
        self.write_next_step(out)
    }

    /// Writes its rows as styled plain lines, then what to run next, all of it
    /// to `out`, as data a command answers with is.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of a failed write.
    pub fn write_whole(&self, out: &mut dyn Write) -> io::Result<()> {
        let columns = Columns::of(&self.rows);
        for row in &self.rows {
            Self::write_row(out, row, columns)?;
        }
        self.write_next_step(out)
    }

    /// Writes `row`, padded to `columns`, to `stream` at once.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of a failed write.
    fn write_row(stream: &mut dyn Write, row: &Row, columns: Columns) -> io::Result<()> {
        writeln!(stream, "{}", row.plain_line(columns))?;
        stream.flush()
    }

    /// Writes what to run next, if anything, to `out`.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of a failed write.
    fn write_next_step(&self, out: &mut dyn Write) -> io::Result<()> {
        if let Some(step) = &self.next_step {
            writeln!(out, "{step}")?;
        }
        out.flush()
    }

    /// The plain layout as one unstyled text, every line in order, as a pipe
    /// joining both streams shows it; what the tests compare.
    #[cfg(test)]
    pub fn plain(&self) -> String {
        let mut text = Vec::new();
        // Writing to memory cannot fail.
        let _ = self.write_whole(&mut text);
        strip_str(&String::from_utf8_lossy(&text))
            .to_string()
            .trim_end()
            .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A report with a row of every kind.
    fn sample() -> Report {
        Report::new("muster doctor", vec![
            Row::labeled(RowKind::Ok, "config", "muster.yml is valid"),
            Row::labeled(RowKind::Hint, "completions", "not registered")
                .with_note("muster completions bash"),
        ])
        .with_next_step(Some("Run muster doctor again.".to_string()))
    }

    /// `report` written plain to two buffers, stdout then stderr, coloured or
    /// not.
    fn streams(report: &Report, colour: bool) -> (String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        report.write_split(&mut out, &mut err).unwrap();
        let shown = |bytes: Vec<u8>| {
            let text = String::from_utf8(bytes).unwrap();
            if colour {
                text
            } else {
                strip_str(&text).to_string()
            }
        };
        (shown(out), shown(err))
    }

    /// The plain layout is one line per fact, marked by kind, labels padded,
    /// notes indented under their mark and the next step last.
    #[test]
    fn plain_layout_is_one_line_per_fact() {
        assert_eq!(
            sample().plain(),
            "◇ config       muster.yml is valid\n▲ completions  not registered\n  muster \
             completions bash\nRun muster doctor again."
        );
        let bare = Report::new("muster init", vec![
            Row::unlabeled(RowKind::Ok, "created muster.yml"),
            Row::unlabeled(RowKind::Dim, "run `muster` here to start"),
        ]);
        assert_eq!(
            bare.plain(),
            "◇ created muster.yml\nrun `muster` here to start"
        );
    }

    /// `◇`, `○` and unmarked lines go to stdout; `▲` and `■` lines, with
    /// their notes, go to stderr.
    #[test]
    fn each_mark_goes_to_its_stream() {
        let report = Report::new("muster up", vec![
            Row::unlabeled(RowKind::Dim, "/p"),
            Row::labeled(RowKind::Ok, "a", "running"),
            Row::labeled(RowKind::Idle, "b", "stopped"),
            Row::labeled(RowKind::Hint, "c", "restarting"),
            Row::labeled(RowKind::Fail, "d", "failed").with_note("boom"),
        ])
        .with_next_step(Some("Run muster logs d to see why it failed.".to_string()));
        let (out, err) = streams(&report, false);
        assert_eq!(
            out,
            "/p\n◇ a  running\n○ b  stopped\nRun muster logs d to see why it failed.\n"
        );
        assert_eq!(err, "▲ c  restarting\n■ d  failed\n  boom\n");
    }

    /// Coloured, only the marks carry colour and the detail is dimmed; piped,
    /// the same words carry none.
    #[test]
    fn colour_is_for_the_marks_and_dim_detail_only() {
        let report = Report::new("muster up", vec![
            Row::labeled(RowKind::Fail, "infra", "failed  exit 1").with_note("Conflict."),
        ]);
        let (_, coloured) = streams(&report, true);
        assert_eq!(
            coloured,
            "\u{1b}[31m■\u{1b}[0m infra  failed  exit 1\n  \u{1b}[2mConflict.\u{1b}[0m\n"
        );
        let (_, piped) = streams(&report, false);
        assert_eq!(piped, "■ infra  failed  exit 1\n  Conflict.\n");
        insta::assert_snapshot!("notice_piped", piped);
        insta::assert_snapshot!("notice_coloured", format!("{coloured:?}"));
    }

    /// The tally counts labeled rows by kind, failed first and zero counts
    /// left out, and is absent without any.
    #[test]
    fn the_tally_counts_labeled_rows() {
        assert_eq!(
            sample().with_tally().summary().as_deref(),
            Some("1 ok · 1 hint")
        );
        let failing = Report::new("muster up", vec![
            Row::unlabeled(RowKind::Dim, "/p/muster.yml"),
            Row::labeled(RowKind::Fail, "a", "failed"),
            Row::labeled(RowKind::Ok, "b", "running"),
        ]);
        assert_eq!(
            failing.with_tally().summary().as_deref(),
            Some("1 failed · 1 ok")
        );
        let unlabeled = Report::new("muster init", vec![Row::unlabeled(RowKind::Ok, "created")]);
        assert_eq!(unlabeled.with_tally().summary(), &None);
    }

    /// A row or title carrying a process's escape sequence shows it as
    /// text, in either layout.
    #[test]
    fn rows_and_titles_never_carry_control_characters() {
        let report = Report::new("muster up \u{b7} \u{1b}[2J", vec![
            Row::labeled(RowKind::Fail, "a\u{1b}]0;x\u{7}", "failed\r").with_note("\u{1b}[31m"),
            Row::unlabeled(RowKind::Dim, "\u{1b}[31m"),
        ]);

        assert!(!report.title().chars().any(char::is_control));
        assert!(
            !report
                .plain()
                .replace('\n', "")
                .chars()
                .any(char::is_control)
        );
    }
}
