use getset::Getters;
use typed_builder::TypedBuilder;

use crate::coordination::Notice;

/// What a todo write came to, with the notices it stored for the agents
/// waiting on todos it made claimable or deleted.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct Written<T> {
    /// What the write itself came to.
    outcome: T,
    /// The notices stored with it, each for one waiting agent.
    notices: Vec<Notice>,
}

impl<T> Written<T> {
    /// `outcome` with no notices.
    #[must_use]
    pub fn quiet(outcome: T) -> Self {
        Self {
            outcome,
            notices: Vec::new(),
        }
    }
}
