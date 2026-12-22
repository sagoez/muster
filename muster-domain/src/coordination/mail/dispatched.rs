use getset::{CopyGetters, Getters};
use typed_builder::TypedBuilder;

use crate::coordination::{Reach, Sent};

/// What a send came to: what it stored, and how far it got in making the
/// mail known to its recipient.
#[derive(Clone, Debug, PartialEq, Eq, Getters, CopyGetters, TypedBuilder)]
pub struct Dispatched {
    /// What the send stored.
    #[getset(get = "pub")]
    sent: Sent,
    /// How far the wake got.
    #[getset(get_copy = "pub")]
    reach: Reach,
}
