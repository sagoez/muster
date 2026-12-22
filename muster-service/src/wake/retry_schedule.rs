use std::time::Duration;

use getset::CopyGetters;
use typed_builder::TypedBuilder;

/// How often a mid-turn agent's wake is tried again.
pub const WAKE_RETRY_INTERVAL: Duration = Duration::from_secs(5);
/// How long a wake is tried again before the mail is left to the agent's
/// hooks.
pub const WAKE_RETRY_WINDOW: Duration = Duration::from_secs(600);

/// How a wake retry paces itself.
#[derive(Clone, Copy, Debug, CopyGetters, TypedBuilder)]
#[getset(get_copy = "pub")]
pub struct RetrySchedule {
    /// How long between tries.
    interval: Duration,
    /// How long tries go on for one arrival.
    window: Duration,
}

impl RetrySchedule {
    /// The pace the service keeps.
    pub fn service() -> Self {
        Self::builder()
            .interval(WAKE_RETRY_INTERVAL)
            .window(WAKE_RETRY_WINDOW)
            .build()
    }
}
