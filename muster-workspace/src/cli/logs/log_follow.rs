use std::{convert::Infallible, io::Write};

use muster_client::{ClientError, LogRead, ServiceClient};
use muster_domain::{project::Project, value::ProcessName};
use muster_protocol::{holder::ProcessLog, service::ProjectStatus};
use muster_terminal::coloring::Coloring;
use typed_builder::TypedBuilder;

use super::{json_log_lines::JsonLogLines, kept_log::KeptLog, rendered_log::RenderedLog};
use crate::cli::failure::error::CliError;

/// How `muster logs --follow` follows a process's log.
#[derive(Clone, Copy, Debug, TypedBuilder)]
pub struct LogFollow<'a> {
    /// The process's project.
    project: &'a Project,
    /// Whether each line is written as one JSON line rather than rendered.
    json: bool,
    /// How a rendered line is colored.
    coloring: Coloring,
}

impl LogFollow<'_> {
    /// Copies the log of the process `pick` picks into `out`, the older
    /// generation first, then follows it across rotations and restarts until
    /// the command is interrupted, waiting for a process that is not running
    /// to write.
    ///
    /// # Errors
    /// Returns a [`CliError`] when `pick` finds no process, or the log cannot
    /// be read or written out.
    pub fn run(
        self,
        client: &ServiceClient,
        pick: impl FnOnce(&ProjectStatus) -> Result<ProcessName, CliError>,
        out: &mut dyn Write,
    ) -> Result<Infallible, CliError> {
        let name = pick(&client.for_project(self.project).status()?)?;
        let path = client.for_project(self.project).log_path(&name)?;
        let (start, bytes) = ProcessLog::at(&path)
            .stream()
            .map_err(|error| ClientError::log_read(&path, error))?;
        let kept = KeptLog::builder()
            .name(name.clone())
            .path(path.clone())
            .start(start)
            .bytes(bytes)
            .build();
        if !self.json {
            return kept.follow(&mut RenderedLog::new(out, self.coloring));
        }
        let template = LogRead::builder()
            .name(name)
            .log(Some(path))
            .end(None)
            .bytes(Vec::new())
            .build()
            .text_in(self.project);
        kept.follow(&mut JsonLogLines::new(out, template, start))
    }
}
