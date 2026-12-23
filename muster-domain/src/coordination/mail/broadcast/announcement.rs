use getset::Getters;
use typed_builder::TypedBuilder;

use crate::{
    coordination::{Author, MessageBody},
    value::ProjectRoot,
};

/// The most agents one broadcast reaches, the most recently seen first, so
/// one call stores and wakes a bounded number.
pub const BROADCAST_MAX: usize = 20;

/// A message for every agent seen lately in one project, but its sender.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct Broadcast {
    /// Who sends it: an agent, or the human through the CLI.
    sender: Author,
    /// The registered project it is sent from, if any, which need not be
    /// the one it is for.
    origin: Option<ProjectRoot>,
    /// The project whose agents it is for.
    target: ProjectRoot,
    /// What it says.
    body: MessageBody,
}
