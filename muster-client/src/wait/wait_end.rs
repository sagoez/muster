use std::time::Duration;

use serde::Serialize;
use strum::Display;

/// How the wait for the processes an action touched ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, Serialize)]
#[strum(serialize_all = "kebab-case")]
#[serde(rename_all = "kebab-case")]
pub enum WaitEnd {
    /// Every process settled.
    Settled,
    /// The action's own settle timeout expired first, so a process still
    /// starting or stopping failed to settle in time.
    TimedOut,
    /// The caller's shorter bound expired first, so a process still starting
    /// or stopping is on its way rather than failed.
    CutShort,
}

impl WaitEnd {
    /// How a wait that reached its deadline ended: cut short when the caller's
    /// `bound` was shorter than the action's `own` timeout, timed out otherwise.
    pub(crate) fn at_deadline(own: Duration, bound: Duration) -> Self {
        if bound < own {
            Self::CutShort
        } else {
            Self::TimedOut
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wait::settling::UNBOUNDED;

    /// A wait whose caller's bound is the shorter one was cut short; one that
    /// ran the action's own timeout timed out.
    #[test]
    fn a_wait_cut_by_a_shorter_bound_is_cut_short() {
        let own = Duration::from_secs(10);

        assert_eq!(
            WaitEnd::at_deadline(own, Duration::from_secs(5)),
            WaitEnd::CutShort
        );
        assert_eq!(WaitEnd::at_deadline(own, UNBOUNDED), WaitEnd::TimedOut);
        assert_eq!(WaitEnd::at_deadline(own, own), WaitEnd::TimedOut);
    }
}
