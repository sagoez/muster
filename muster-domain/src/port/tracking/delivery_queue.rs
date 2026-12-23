use crate::{
    config::ConfigError,
    coordination::{
        CommentId, DeliveryOutcome, DueDelivery, FoundIssue, PauseReason, TrackerConnection,
        TrackerIssueId,
    },
    value::{EpochSeconds, ProjectRoot},
};

/// Driven port: the ledger entries still to be sent to their issues, which
/// only the service sends. A write about a delivery or a link that is gone
/// changes nothing.
pub trait DeliveryQueue: Send + Sync {
    /// Every project connected to a tracker and not paused.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read.
    fn sending_projects(&self) -> Result<Vec<ProjectRoot>, ConfigError>;

    /// The oldest entry of the project at `root` due at `now`, none of an
    /// issue an older entry still waits for, with the connection as it is
    /// now; none while the project is paused or connected to nothing. An entry
    /// that does not read is refused with why and passed over, so it holds
    /// nothing back.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the project is not registered, its
    /// connection does not parse, or the store cannot be used.
    fn due_delivery(
        &self,
        root: &ProjectRoot,
        now: EpochSeconds,
    ) -> Result<Option<DueDelivery>, ConfigError>;

    /// Whether `delivery` is still to be sent under the connection it was
    /// read with: its todo linked, its project sending, nothing changed.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read.
    fn is_wanted(&self, delivery: &DueDelivery) -> Result<bool, ConfigError>;

    /// Counts a try of `delivery`, before it is made, so one cut short is
    /// known to have been made; whether [`Self::is_wanted`] still holds.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be written.
    fn count_try(&self, delivery: &DueDelivery) -> Result<bool, ConfigError>;

    /// Whether `delivery`'s entry was sent to the issue the tracker knows as
    /// `issue` before, under a key it had then.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read.
    fn was_sent(&self, delivery: &DueDelivery, issue: &TrackerIssueId)
    -> Result<bool, ConfigError>;

    /// The comments `delivery`'s entry was tried as under other keys, which may
    /// have arrived though no answer said so.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read or parsed.
    fn doubted_comments(&self, delivery: &DueDelivery) -> Result<Vec<CommentId>, ConfigError>;

    /// Records how the try of `delivery` ended.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be written.
    fn settle(&self, delivery: &DueDelivery, outcome: &DeliveryOutcome) -> Result<(), ConfigError>;

    /// Keeps what looking up the issue of `delivery`'s link gave.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the project is not registered or the
    /// store cannot be written.
    fn keep_issue(&self, delivery: &DueDelivery, found: &FoundIssue) -> Result<(), ConfigError>;

    /// Pauses the project at `root` for `reason` until the user resumes it,
    /// unless `connection`, which failed, is no longer the one it has;
    /// whether it was sending until now.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the project is not registered or the
    /// store cannot be written.
    fn pause(
        &self,
        root: &ProjectRoot,
        connection: &TrackerConnection,
        reason: PauseReason,
    ) -> Result<bool, ConfigError>;
}
