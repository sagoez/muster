use std::time::Duration;

use thiserror::Error;

use crate::coordination::TeamKey;

/// Why a tracker did not do what it was asked. None carries the token.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TrackerFailure {
    /// It did not accept the token.
    #[error("the tracker rejected the token")]
    TokenRejected,
    /// The token is not of the form it takes, so nothing was asked.
    #[error("the token is not of the form the tracker takes: {0}")]
    OddToken(String),
    /// It takes no more requests for now.
    #[error("the tracker is taking no more requests for now")]
    RateLimited {
        /// How long it asked to be left alone, when it said.
        retry_after: Option<Duration>,
    },
    /// It could not be reached, failed, or its answer was lost: the request
    /// may have been carried out.
    #[error("the tracker gave no usable answer: {0}")]
    Unanswered(String),
    /// It does not let the token do this, or the workspace has reached a
    /// limit: every entry would meet the same until the user changes it.
    #[error("the tracker does not allow it: {0}")]
    NotAllowed(String),
    /// The issue is not one of the connected team's any more.
    #[error("the issue belongs to team {0}, not the connected one")]
    OtherTeam(TeamKey),
    /// It refused the request, and would again.
    #[error("the tracker refused it: {0}")]
    Refused(String),
}
