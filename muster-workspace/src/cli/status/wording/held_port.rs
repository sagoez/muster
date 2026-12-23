use std::fmt::{self, Display, Formatter};

use muster_domain::value::ProjectName;
use muster_protocol::service::PortBlock;

use super::supervised_holder::SupervisedHolder;
use crate::cli::rows::problem::HINT_SEPARATOR;

/// Opens the words naming a held port, before the port.
const BLOCKED_PORT: &str = "port";
/// Between that port and who holds it.
const HELD_BY: &str = "is held by";

/// Which port a start found held, and by whom.
#[derive(Clone, Copy, Debug)]
pub struct HeldPort<'a>(pub &'a PortBlock);

impl HeldPort<'_> {
    /// The held port, then what frees it for a start in `own_project` when
    /// muster runs the holder.
    pub fn with_hint(&self, own_project: &ProjectName) -> String {
        match SupervisedHolder::of_block(self.0).and_then(|holder| holder.freeing_hint(own_project))
        {
            Some(hint) => format!("{self}{HINT_SEPARATOR}{hint}"),
            None => self.to_string(),
        }
    }
}

impl Display for HeldPort<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{BLOCKED_PORT} {} {HELD_BY} {}",
            self.0.port(),
            self.0.holder()
        )
    }
}
