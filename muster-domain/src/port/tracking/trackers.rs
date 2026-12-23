use crate::{coordination::Tracker, port::IssueTracker};

/// Driven port: every tracker a project may be connected to.
pub trait Trackers: Send + Sync {
    /// What asks `tracker`.
    fn at<'a>(&'a self, tracker: &'a Tracker) -> Box<dyn IssueTracker + 'a>;
}
