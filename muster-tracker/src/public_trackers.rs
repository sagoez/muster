use muster_domain::{
    coordination::Tracker,
    port::{IssueTracker, Trackers},
};

use crate::{jira::Jira, linear::Linear};

/// Every tracker at its public address.
#[derive(Default)]
pub struct PublicTrackers {
    /// Linear.
    linear: Linear,
    /// Every Jira Cloud site.
    jira: Jira,
}

impl Trackers for PublicTrackers {
    fn at<'a>(&'a self, tracker: &'a Tracker) -> Box<dyn IssueTracker + 'a> {
        match tracker {
            Tracker::Linear => Box::new(&self.linear),
            Tracker::Jira(site) => Box::new(self.jira.at(site)),
        }
    }
}
