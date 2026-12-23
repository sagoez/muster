use crate::{coordination::TrackerIssueId, value::EpochSeconds};

/// How one try to send a ledger entry ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeliveryOutcome {
    /// It is a comment on the issue the tracker knows by this id.
    Sent(TrackerIssueId),
    /// The tracker refused it for good, for the reason given.
    Refused(String),
    /// It is to be tried again.
    Again {
        /// No sooner than this.
        due: EpochSeconds,
        /// Why it did not go out.
        why: String,
    },
}
