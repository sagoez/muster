use std::time::Duration;

use getset::CopyGetters;
use typed_builder::TypedBuilder;

use crate::backoff::Backoff;

/// How often the queue is looked at for entries to send.
const SEND_INTERVAL: Duration = Duration::from_secs(5);
/// The wait before an entry the tracker did not answer for is tried again.
const FIRST_RETRY: Duration = Duration::from_secs(30);
/// The longest such a wait grows to.
const MAX_RETRY: Duration = Duration::from_secs(60 * 60);
/// How long a tracker that takes no more requests is left alone when it does
/// not say.
const RATE_LIMIT_PAUSE: Duration = Duration::from_secs(60);

/// How long a pause waits to see whether the service is ending.
const EXIT_GRACE: Duration = Duration::from_secs(1);

/// How sending paces itself.
#[derive(Clone, Copy, Debug, CopyGetters, TypedBuilder)]
#[getset(get_copy = "pub")]
pub struct SendSchedule {
    /// How long between looks at the queue.
    interval: Duration,
    /// The wait before the first retry of an entry.
    first_retry: Duration,
    /// The longest wait between retries.
    max_retry: Duration,
    /// How long a rate limit holds when the tracker does not say.
    rate_limit_pause: Duration,
    /// How long a pause waits to see whether the service is ending.
    exit_grace: Duration,
}

impl SendSchedule {
    /// The pace the service keeps.
    pub fn service() -> Self {
        Self::builder()
            .interval(SEND_INTERVAL)
            .first_retry(FIRST_RETRY)
            .max_retry(MAX_RETRY)
            .rate_limit_pause(RATE_LIMIT_PAUSE)
            .exit_grace(EXIT_GRACE)
            .build()
    }

    /// How long a rate limit holds when the tracker asked for `asked`: no
    /// longer than the longest retry, so no answer can stop sending for good.
    pub(super) fn rate_limit_wait(self, asked: Option<Duration>) -> Duration {
        asked.unwrap_or(self.rate_limit_pause).min(self.max_retry)
    }

    /// The wait before an entry tried `tries` times before the last try is
    /// tried again: doubling, up to the longest.
    pub(super) fn retry_after(self, tries: u32) -> Duration {
        Backoff::builder()
            .wait(self.first_retry)
            .cap(self.max_retry)
            .build()
            .after(tries)
    }
}
