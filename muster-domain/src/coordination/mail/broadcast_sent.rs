use getset::{CopyGetters, Getters};
use typed_builder::TypedBuilder;

use crate::coordination::BroadcastCopy;

/// What a broadcast came to: each agent's copy, and whether agents past the
/// most one broadcast reaches were left out.
#[derive(Debug, Getters, CopyGetters, TypedBuilder)]
pub struct BroadcastSent {
    /// Each agent's copy, the most recently seen agent first.
    #[getset(get = "pub")]
    copies: Vec<BroadcastCopy>,
    /// Whether more agents were seen than one broadcast reaches.
    #[getset(get_copy = "pub")]
    more: bool,
}
