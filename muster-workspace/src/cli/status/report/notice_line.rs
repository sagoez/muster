use std::iter;

use muster_client::NoticeView;
use typed_builder::TypedBuilder;

use super::outcome_line::DETAIL_SEPARATOR;
use crate::cli::rows::{report::SUMMARY_SEPARATOR, row::Row, row_kind::RowKind};

/// Label of a notice about the whole service.
const SERVICE_LABEL: &str = "service";
/// Label of a notice about the whole project.
pub(super) const PROJECT_LABEL: &str = "project";
/// Words a notice's first clause may run to and still be its word column;
/// a longer one stays with the facts.
const NOTICE_WORD_MAX_WORDS: usize = 2;

/// A notice, read as a process line reads.
#[derive(Clone, Debug, TypedBuilder)]
pub(super) struct NoticeLine<'a> {
    /// The glyph kind it is marked with.
    kind: RowKind,
    /// What it concerns.
    label: String,
    /// What it says.
    message: &'a str,
    /// How long ago it was raised, when that is shown.
    #[builder(default)]
    when: Option<String>,
}

impl NoticeLine<'_> {
    /// What `notice` concerns: its process, its project, or the service.
    pub(super) fn label_of(notice: &NoticeView) -> String {
        match (notice.process(), notice.project()) {
            (Some(process), _) => process.to_string(),
            (None, Some(_)) => PROJECT_LABEL.to_string(),
            (None, None) => SERVICE_LABEL.to_string(),
        }
    }

    /// The first clause of the message as the word when it is a word or two,
    /// the rest as facts, then the time as a last fact, so `failed: exit 1`
    /// reads `failed  exit 1`. A longer first clause stays with the facts, so
    /// one sentence never pushes every row's facts to the right. A message
    /// that opens with the label does not repeat it.
    pub(super) fn row(self) -> Row {
        let message = self
            .message
            .strip_prefix(self.label.as_str())
            .and_then(|rest| rest.strip_prefix(' '))
            .unwrap_or(self.message);
        match message
            .split_once(DETAIL_SEPARATOR)
            .filter(|(word, _)| word.split_whitespace().count() <= NOTICE_WORD_MAX_WORDS)
        {
            Some((word, facts)) => {
                let facts = self.with_when(facts);
                Row::stated(self.kind, self.label, word, facts)
            },
            None => {
                let facts = self.with_when(message);
                Row::labeled(self.kind, self.label, facts)
            },
        }
    }

    /// `facts`, then when it was raised.
    fn with_when(&self, facts: &str) -> String {
        iter::once(facts)
            .chain(self.when.as_deref())
            .collect::<Vec<_>>()
            .join(SUMMARY_SEPARATOR)
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::process::ProcessState;

    use super::*;
    use crate::cli::rows::health::Health;

    /// A crash reads as failed in the table's state cells, and a notice
    /// reads as a process line does, without repeating its process's name.
    #[test]
    fn a_crash_reads_as_failed_and_notices_read_as_lines() {
        assert_eq!(Health::from(ProcessState::Crashed).to_string(), "failed");
        assert_eq!(Health::from(ProcessState::Exited).to_string(), "exited");
        let row = NoticeLine::builder()
            .kind(RowKind::Hint)
            .label("api".to_string())
            .message("failed: exit 1")
            .build()
            .row();
        assert_eq!(
            (row.word().as_deref(), row.detail().as_str()),
            (Some("failed"), "exit 1")
        );
        let repeated = NoticeLine::builder()
            .kind(RowKind::Hint)
            .label("slow".to_string())
            .message("slow did not become ready within 1s")
            .when(Some("2m ago".to_string()))
            .build()
            .row();
        assert_eq!(
            (repeated.word().as_deref(), repeated.detail().as_str()),
            (None, "did not become ready within 1s · 2m ago")
        );
        let sentence = NoticeLine::builder()
            .kind(RowKind::Fail)
            .label("nl".to_string())
            .message("could not start the process: working directory is missing")
            .build()
            .row();
        assert_eq!(
            sentence.word(),
            &None,
            "a long first clause does not become the word column"
        );
    }
}
