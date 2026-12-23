use getset::{CopyGetters, Getters};
use typed_builder::TypedBuilder;

use crate::value::{Pid, ProcessName};

/// A run that has not passed its log readiness check, kept until it does so
/// a later service that takes it over does not call it ready.
#[derive(Debug, Clone, PartialEq, Eq, Getters, CopyGetters, TypedBuilder)]
pub struct UnreadyRun {
    /// The process.
    #[getset(get = "pub")]
    process: ProcessName,
    /// The child of that run, which tells it from the process's other runs.
    #[getset(get_copy = "pub")]
    child_pid: Pid,
}
