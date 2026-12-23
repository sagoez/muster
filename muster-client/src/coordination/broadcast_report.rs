use getset::{CopyGetters, Getters};
use muster_domain::coordination::BroadcastSent;
use serde::Serialize;
use typed_builder::TypedBuilder;

use crate::{BroadcastRefusal, MessageSent};

/// What a broadcast answers, as `message_broadcast` and `muster message
/// broadcast --json` show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Getters, CopyGetters, TypedBuilder)]
pub struct BroadcastReport {
    /// Each agent sent a copy and how far it got, the most recently seen
    /// first.
    #[getset(get = "pub")]
    sent: Vec<MessageSent>,
    /// The agents whose copy was refused.
    #[getset(get = "pub")]
    refused: Vec<BroadcastRefusal>,
    /// Whether more agents were seen than one broadcast reaches.
    #[getset(get_copy = "pub")]
    more: bool,
}

impl From<&BroadcastSent> for BroadcastReport {
    fn from(broadcast: &BroadcastSent) -> Self {
        Self::builder()
            .sent(
                broadcast
                    .copies()
                    .iter()
                    .filter_map(|copy| {
                        let dispatched = copy.outcome().as_ref().ok()?;
                        Some(MessageSent::of(copy.recipient(), dispatched))
                    })
                    .collect(),
            )
            .refused(
                broadcast
                    .copies()
                    .iter()
                    .filter_map(|copy| {
                        let error = copy.outcome().as_ref().err()?;
                        Some(
                            BroadcastRefusal::builder()
                                .to(copy.recipient().to_string())
                                .error(error.to_string())
                                .build(),
                        )
                    })
                    .collect(),
            )
            .more(broadcast.more())
            .build()
    }
}
