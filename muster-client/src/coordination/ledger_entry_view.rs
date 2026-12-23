use getset::Getters;
use muster_domain::{coordination::LedgerEntry, value::EpochSeconds};
use muster_os::sanitize::printable_lines;
use serde::Serialize;
use typed_builder::TypedBuilder;

/// One kept ledger entry as `ledger_read` shows it.
#[derive(Debug, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct LedgerEntryView {
    /// Where it stands among every entry written.
    id: String,
    /// The agent that wrote it.
    agent: String,
    /// The todo, the thread, it belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    todo: Option<String>,
    /// What it records: intent, status, decision or handover.
    kind: String,
    /// What it says, every control and format character but a line break
    /// or tab escaped, so a bidi override or a zero-width character shows.
    detail: String,
    /// When it was written, as RFC 3339 UTC.
    #[serde(with = "muster_protocol::wire::form")]
    at: EpochSeconds,
}

impl From<&LedgerEntry> for LedgerEntryView {
    fn from(entry: &LedgerEntry) -> Self {
        Self {
            id: entry.position().to_string(),
            agent: entry.agent().to_string(),
            todo: entry.todo().as_ref().map(ToString::to_string),
            kind: entry.kind().to_string(),
            detail: printable_lines(entry.detail()),
            at: *entry.at(),
        }
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::{
        coordination::{AgentId, EntryPosition, LedgerDetail, LedgerKind},
        value::ProjectRoot,
    };

    use super::*;

    /// A shown detail has a bidi override and a zero-width space escaped,
    /// keeping its line breaks.
    #[test]
    fn a_shown_detail_has_hidden_characters_escaped() {
        let entry = LedgerEntry::builder()
            .position(EntryPosition::try_new(1).unwrap())
            .at(EpochSeconds::new(0))
            .agent(AgentId::parse("alice").unwrap())
            .project(ProjectRoot::try_new("/work/shop".into()).unwrap())
            .todo(None)
            .kind(LedgerKind::Status)
            .detail(LedgerDetail::try_new("ok\nrun\u{202e}gpj.exe\u{200b}").unwrap())
            .build();

        let view = LedgerEntryView::from(&entry);

        assert_eq!(view.detail(), "ok\nrun\\u{202e}gpj.exe\\u{200b}");
    }
}
