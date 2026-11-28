use thiserror::Error;

use crate::{
    config::{START_AFTER_MAX, error::list},
    value::{ProcessName, refused_name},
};

/// Why a stack's start order is refused.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum StartOrderError {
    /// An `after` list names one process more than once.
    #[error("'{}' is listed twice in after", refused_name(target.as_ref()))]
    Repeated {
        /// The name given again.
        target: ProcessName,
    },
    /// An `after` list names more processes than a project's others could be.
    #[error("after lists {found} processes, more than the {START_AFTER_MAX} it may name")]
    TooMany {
        /// How many it named.
        found: usize,
    },
    /// A process starts after one the project does not define.
    #[error(
        "'{name}' starts after '{}', which is not a process in this project; processes: {}",
        refused_name(target.as_ref()),
        list(valid)
    )]
    Unknown {
        /// The process waiting.
        name: ProcessName,
        /// The name it waits on.
        target: ProcessName,
        /// The names the project defines.
        valid: Vec<ProcessName>,
    },
    /// Processes start after each other in a loop, so none would ever start.
    #[error(
        "{} start after each other in a loop, so none would ever start",
        list(names)
    )]
    Cycle {
        /// The processes in the loop, each waiting on the next and the last
        /// on the first.
        names: Vec<ProcessName>,
    },
    /// A process others start after is removed while they still name it.
    #[error(
        "'{name}' is in the after of {}; take it out of there before removing it",
        list(dependents)
    )]
    Needed {
        /// The process to remove.
        name: ProcessName,
        /// The processes that start after it.
        dependents: Vec<ProcessName>,
    },
}
