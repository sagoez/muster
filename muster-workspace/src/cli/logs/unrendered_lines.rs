use muster_domain::value::ProcessName;
use muster_terminal::log_renderer::dropped_lines;
use typed_builder::TypedBuilder;

use crate::cli::rows::row::Row;

/// The lines of a process's log that rendering dropped.
#[derive(Clone, Copy, Debug, TypedBuilder)]
pub struct UnrenderedLines<'a> {
    /// The process.
    process: &'a ProcessName,
    /// How many lines were dropped.
    count: usize,
}

impl UnrenderedLines<'_> {
    /// Warns on stderr of them, when there are any, such as `api: 2 line(s)
    /// of output could not be rendered and were dropped`; returns whether it
    /// warned.
    pub fn warn(self) -> bool {
        if self.count == 0 {
            return false;
        }
        Row::warning(format!("{}: {}", self.process, dropped_lines(self.count))).print_on_stderr();
        true
    }
}
