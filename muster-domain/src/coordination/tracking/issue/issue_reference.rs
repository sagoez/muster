use crate::coordination::{IssueKey, TrackerIssueId};

/// What a tracker is asked for an issue by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueReference<'a> {
    /// The key it was linked with, before it was ever looked up.
    Key(&'a IssueKey),
    /// The tracker's own id, which finds it wherever it moved.
    Id(&'a TrackerIssueId),
}

impl AsRef<str> for IssueReference<'_> {
    fn as_ref(&self) -> &str {
        match self {
            Self::Key(key) => key.as_ref(),
            Self::Id(id) => id.as_ref(),
        }
    }
}
