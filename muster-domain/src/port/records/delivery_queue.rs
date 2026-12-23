use crate::{
    config::ConfigError,
    coordination::{
        ConnectedProject, DeliveryOutcome, DueDelivery, IssueLink, PauseReason, TrackedIssue,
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
    /// Returns a [`ConfigError`] if the store cannot be read or parsed.
    fn sending_projects(&self) -> Result<Vec<ConnectedProject>, ConfigError>;

    /// The oldest entry of the project at `root` due at `now`, none of an
    /// issue an older entry still waits for.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the project is not registered, or the
    /// store cannot be read or parsed.
    fn due_delivery(
        &self,
        root: &ProjectRoot,
        now: EpochSeconds,
    ) -> Result<Option<DueDelivery>, ConfigError>;

    /// Counts a try of `delivery`, before it is made, so one cut short is
    /// known to have been made; whether it is still to be sent.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be written.
    fn count_try(&self, delivery: &DueDelivery) -> Result<bool, ConfigError>;

    /// Records how the try of `delivery` ended.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be written.
    fn settle(&self, delivery: &DueDelivery, outcome: &DeliveryOutcome) -> Result<(), ConfigError>;

    /// Keeps the id and URL of `issue`, which `link` of the project at
    /// `root` names.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the project is not registered or the
    /// store cannot be written.
    fn keep_issue(
        &self,
        root: &ProjectRoot,
        link: &IssueLink,
        issue: &TrackedIssue,
    ) -> Result<(), ConfigError>;

    /// Pauses the project at `root` for `reason` until the user resumes it;
    /// whether it was sending until now.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the project is not registered or the
    /// store cannot be written.
    fn pause(&self, root: &ProjectRoot, reason: PauseReason) -> Result<bool, ConfigError>;
}
