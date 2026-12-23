use std::time::Duration;

use getset::Getters;
use typed_builder::TypedBuilder;

use crate::{
    coordination::AgentId,
    value::{EpochSeconds, ONE_DAY, ProjectRoot},
};

/// How recently an agent was seen for a listing to count it as around: a
/// day, so yesterday's paused session still shows.
pub const AGENT_AROUND_WINDOW: Duration = ONE_DAY;

/// An agent the mailbox has seen: one whose session started, that sent a
/// message or that had one delivered, which another can address.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct SeenAgent {
    /// The name it is addressed by.
    name: AgentId,
    /// The registered project it was last seen in, if any.
    project: Option<ProjectRoot>,
    /// When it was last seen.
    seen_at: EpochSeconds,
}
