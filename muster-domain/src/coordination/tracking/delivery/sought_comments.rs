use getset::Getters;
use typed_builder::TypedBuilder;

use crate::{
    coordination::{CommentId, TrackerIssueId},
    value::EpochSeconds,
};

/// The comments one entry may have arrived as, its answer lost each time.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct SoughtComments {
    /// The issue they would be on.
    issue: TrackerIssueId,
    /// The ids muster gave them.
    ids: Vec<CommentId>,
    /// When the entry was recorded, before which none was sent.
    since: EpochSeconds,
}
