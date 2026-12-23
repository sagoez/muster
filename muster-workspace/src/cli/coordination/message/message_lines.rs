use std::iter;

use muster_domain::coordination::{Audience, Message};
use muster_protocol::wire::WireForm;

use super::message_words::MessageWords;
use crate::cli::rows::{row::Row, row_kind::RowKind};

/// A kept message, as printed.
#[derive(Clone, Copy, Debug)]
pub(super) struct MessageLines<'a>(pub(super) &'a Message);

impl MessageLines<'_> {
    /// A message as rows: who sent it to whom and when, marked when it is a copy
    /// of a broadcast, then each line of its body.
    pub(super) fn rows(self) -> Vec<Row> {
        let from = self.sender();
        let sent_at = self.0.sent_at().to_wire();
        let head = Row::labeled(
            RowKind::Plain,
            format!("{from} {} {}", MessageWords::To, self.0.recipient()),
            match self.0.audience() {
                Audience::One => sent_at,
                Audience::Project => format!("{sent_at} {}", MessageWords::Broadcast),
            },
        );
        iter::once(head)
            .chain(
                self.0
                    .body()
                    .lines()
                    .map(|line| Row::unlabeled(RowKind::Plain, line.to_string())),
            )
            .collect()
    }

    /// How a sender is shown: the CLI by name, an agent by its label.
    fn sender(self) -> String {
        let author = self.0.sender();
        if author.is_human() {
            MessageWords::ViaCli.to_string()
        } else {
            author.label().to_string()
        }
    }
}
