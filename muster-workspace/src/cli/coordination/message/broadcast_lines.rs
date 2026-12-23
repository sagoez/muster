use muster_domain::coordination::{AgentId, BROADCAST_MAX, BroadcastCopy, BroadcastSent};

use super::{message_words::MessageWords, reach_line::ReachLine};
use crate::cli::rows::{row::Row, row_kind::RowKind};

/// What a broadcast came to, as printed.
#[derive(Clone, Copy, Debug)]
pub(super) struct BroadcastLines<'a>(pub(super) &'a BroadcastSent);

impl BroadcastLines<'_> {
    /// A broadcast as rows: each agent's copy, the agents not tried, and whether
    /// some were left out or none was there.
    pub(super) fn rows(&self) -> Vec<Row> {
        let mut rows: Vec<Row> = self
            .0
            .copies()
            .iter()
            .map(Self::copy)
            .chain(self.0.not_tried().iter().map(Self::not_sent))
            .collect();
        if rows.is_empty() {
            rows.push(Row::unlabeled(
                RowKind::Hint,
                MessageWords::NoAgentsHere.to_string(),
            ));
        }
        if self.0.more() {
            rows.push(Row::unlabeled(
                RowKind::Hint,
                format!("{} {BROADCAST_MAX}", MessageWords::LeftOut),
            ));
        }
        rows
    }

    /// The row of one agent's copy: how far it got, or why it was refused.
    fn copy(copy: &BroadcastCopy) -> Row {
        match copy.outcome() {
            Ok(dispatched) => Row::labeled(
                ReachLine(dispatched.reach()).kind(),
                format!("{} {}", MessageWords::SentTo, copy.recipient()),
                ReachLine(dispatched.reach()).to_string(),
            ),
            Err(error) => Self::not_sent(copy.recipient()).with_note(error.to_string()),
        }
    }

    /// The row of an agent that has no copy of a broadcast.
    fn not_sent(recipient: &AgentId) -> Row {
        Row::labeled(
            RowKind::Fail,
            recipient.to_string(),
            MessageWords::NotSent.to_string(),
        )
    }
}
