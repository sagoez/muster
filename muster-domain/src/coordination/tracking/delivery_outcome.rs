use crate::value::EpochSeconds;

/// How one try to send a ledger entry ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeliveryOutcome {
    /// It is a comment on the issue.
    Sent,
    /// The tracker refused it for good, for the reason given.
    Refused(String),
    /// It is to be tried again, no sooner than this.
    Again(EpochSeconds),
}
