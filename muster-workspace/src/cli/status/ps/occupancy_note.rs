use std::{
    fmt::{self, Display, Formatter},
    time::Duration,
};

use muster_client::OccupancyView;
use muster_protocol::service::ProjectStatus;

use crate::cli::status::{ShortDuration, TITLE_SEPARATOR};

/// Follows the count in a project heading with one shell in it.
const ONE_SHELL: &str = "shell";
/// Follows the count in a project heading with several shells in it.
const SHELLS: &str = "shells";
/// Opens a project heading's note of a pending idle stop, before how long.
const IDLE_STOPS_IN: &str = "idle, stops in";

/// What follows a project's folder in its heading: how many shells are in
/// it, or when it stops for want of any; nothing when neither applies.
pub(super) struct OccupancyNote<'a>(pub(super) &'a ProjectStatus);

impl Display for OccupancyNote<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let occupancy = OccupancyView::from(self.0.occupancy());
        match (occupancy.shells(), occupancy.stops_in()) {
            (0, None) => Ok(()),
            (0, Some(seconds)) => write!(
                f,
                "{TITLE_SEPARATOR}{IDLE_STOPS_IN} {}",
                ShortDuration(Duration::from_secs(seconds))
            ),
            (1, _) => write!(f, "{TITLE_SEPARATOR}1 {ONE_SHELL}"),
            (shells, _) => write!(f, "{TITLE_SEPARATOR}{shells} {SHELLS}"),
        }
    }
}
