use strum::{Display, EnumIter, EnumString};

/// How the delivery of one ledger entry to its issue stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Display, EnumString, EnumIter)]
#[strum(serialize_all = "kebab-case")]
pub enum DeliveryState {
    /// It is still to be sent, or to be tried again.
    Waiting,
    /// It is a comment on the issue.
    Sent,
    /// The tracker refused it for good.
    Refused,
}
