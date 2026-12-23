use getset::{CopyGetters, Getters};
use typed_builder::TypedBuilder;

use crate::{
    coordination::{AgentId, Reach, WakeAttempt},
    value::EpochSeconds,
};

/// One decision of a wake: who it was for, how far it got and which try it
/// was.
#[derive(Clone, Debug, PartialEq, Eq, Getters, CopyGetters, TypedBuilder)]
pub struct WakeRecord {
    /// When the wake was tried.
    #[getset(get_copy = "pub")]
    at: EpochSeconds,
    /// The agent whose mail it was for.
    #[getset(get = "pub")]
    recipient: AgentId,
    /// How far it got.
    #[getset(get_copy = "pub")]
    reach: Reach,
    /// Which try it was.
    #[getset(get_copy = "pub")]
    attempt: WakeAttempt,
}
