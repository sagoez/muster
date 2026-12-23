use std::fmt::{self, Display, Formatter};

use muster_domain::coordination::Reach;

use super::message_words::MessageWords;
use crate::cli::rows::row_kind::RowKind;

/// The line saying how far a send got.
#[derive(Clone, Copy, Debug)]
pub(super) struct ReachLine(pub(super) Reach);

impl ReachLine {
    /// The kind of row that says a send got that far.
    pub(super) fn kind(self) -> RowKind {
        match self.0 {
            Reach::NotifiedUser(_) | Reach::Unreachable => RowKind::Hint,
            Reach::Queued | Reach::Prompted | Reach::MidTurn => RowKind::Ok,
        }
    }
}

/// How far it got, and why the user was told instead of the agent when that
/// is so.
impl Display for ReachLine {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let reach = self.0;
        match reach.reason() {
            Some(reason) => write!(
                f,
                "{} {reach} {} {}",
                MessageWords::Reached,
                MessageWords::Because,
                reason.text()
            ),
            None => write!(f, "{} {reach}", MessageWords::Reached),
        }
    }
}
