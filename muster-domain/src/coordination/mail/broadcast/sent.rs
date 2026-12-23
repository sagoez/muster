use getset::{CopyGetters, Getters};
use typed_builder::TypedBuilder;

use crate::coordination::{AgentId, BroadcastCopy};

/// What a broadcast came to: each agent's copy, the agents never tried, and
/// whether agents past the most one broadcast reaches were left out.
#[derive(Debug, Getters, CopyGetters, TypedBuilder)]
pub struct BroadcastSent {
    /// Each agent's copy, the most recently seen agent first.
    #[getset(get = "pub")]
    copies: Vec<BroadcastCopy>,
    /// The agents no copy was tried for, as the store failed before them.
    #[getset(get = "pub")]
    not_tried: Vec<AgentId>,
    /// Whether more agents were seen than one broadcast reaches.
    #[getset(get_copy = "pub")]
    more: bool,
}

impl BroadcastSent {
    /// Whether any agent's copy was stored.
    #[must_use]
    pub fn stored_any(&self) -> bool {
        self.copies.iter().any(|copy| copy.outcome().is_ok())
    }
}
