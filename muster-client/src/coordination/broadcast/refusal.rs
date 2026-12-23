use getset::Getters;
use serde::Serialize;
use typed_builder::TypedBuilder;

/// An agent whose copy of a broadcast was not stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct BroadcastRefusal {
    /// The agent it was for.
    to: String,
    /// Why: its inbox is full, or the store failed.
    error: String,
}
