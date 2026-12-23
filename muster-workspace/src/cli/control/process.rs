//! The process commands' terminal side: picking a process by asking, and
//! following a log until the command is interrupted.

use std::{
    convert::Infallible,
    io::{self, Write},
    path::Path,
    thread,
    time::Duration,
};

use muster_client::{ClientError, LogRead, ProcessNames, ServiceClient};
use muster_domain::{
    process::ProcessState,
    project::Project,
    value::{OutputCursor, ProcessName, ProcessRef},
};
use muster_protocol::{
    holder::read_log_stream,
    service::{ProcessStatus, ProjectStatus},
};
use muster_terminal::{coloring::Coloring, log_renderer::dropped_lines};

use crate::cli::{
    failure::error::CliError,
    logs::{
        followed_output::FollowedOutput, json_log_lines::JsonLogLines, log_follower::LogFollower,
        rendered_log::RenderedLog,
    },
    present::presenter::Presenter,
    rows::row::Row,
};

/// Pause between reads of a followed log.
const FOLLOW_POLL: Duration = Duration::from_millis(200);

/// Copies the log of the process `pick` picks into `out`, the older
/// generation first, then follows it across rotations and restarts until the
/// command is interrupted, waiting for a process that is not running to
/// write. Each log line is written rendered, colored as `coloring` asks,
/// or with `json` as one JSON line.
///
/// # Errors
/// Returns a [`CliError`] when `pick` finds no process, or the log cannot be
/// read or written out.
pub fn follow_logs(
    client: &ServiceClient,
    project: &Project,
    pick: impl FnOnce(&ProjectStatus) -> Result<ProcessName, CliError>,
    json: bool,
    coloring: Coloring,
    out: &mut dyn Write,
) -> Result<Infallible, CliError> {
    let name = pick(&client.for_project(project).status()?)?;
    let log = client.for_project(project).log_path(&name)?;
    let (start, kept) =
        read_log_stream(&log).map_err(|error| ClientError::log_read(&log, error))?;
    if !json {
        let mut rendered = RenderedLog::new(out, coloring);
        return follow(&name, &log, (start, &kept), &mut rendered);
    }
    let template = LogRead::builder()
        .name(name.clone())
        .log(Some(log.clone()))
        .end(None)
        .bytes(Vec::new())
        .build()
        .text_in(project);
    follow(
        &name,
        &log,
        (start, &kept),
        &mut JsonLogLines::new(out, template, start),
    )
}

/// Writes `kept`, the output of `name`'s log from `start` on, into `out`,
/// then follows the live log from where it ends until the command is
/// interrupted. The first time rendering drops a line, a warning goes to
/// stderr, once.
///
/// # Errors
/// Returns a [`CliError`] when the log cannot be read or written out.
fn follow(
    name: &ProcessName,
    log: &Path,
    (start, kept): (OutputCursor, &[u8]),
    out: &mut dyn FollowedOutput,
) -> Result<Infallible, CliError> {
    out.write_all(kept).map_err(CliError::Output)?;
    let mut follower = LogFollower::new(log.to_path_buf(), start.advanced(kept.len() as u64));
    let mut warned = false;
    loop {
        if !warned {
            warned = warn_unrendered(name, out.take_faults());
        }
        follower.pump(out).map_err(|source| match source.kind() {
            io::ErrorKind::BrokenPipe => CliError::Output(source),
            _ => ClientError::log(log, source).into(),
        })?;
        out.flush().map_err(CliError::Output)?;
        thread::sleep(FOLLOW_POLL);
    }
}

/// Warns on stderr that rendering dropped `count` lines of `name`'s log,
/// when it dropped any, such as `api: 2 line(s) of output could not be
/// rendered and were dropped`; returns whether it warned.
pub fn warn_unrendered(name: &ProcessName, count: usize) -> bool {
    if count == 0 {
        return false;
    }
    Row::warning(format!("{name}: {}", dropped_lines(count))).print_on_stderr();
    true
}

/// Picks, from a listing of `project`, the process `name` means, or the one
/// the person chooses among all of them through `presenter` when the name
/// was left out.
pub fn named_or_chosen<'a>(
    project: &'a Project,
    name: Option<&'a ProcessRef>,
    presenter: Presenter,
) -> impl FnOnce(&ProjectStatus) -> Result<ProcessName, CliError> + 'a {
    move |status| match name {
        Some(name) => Ok(ProcessNames::listed(project, status).resolve(name)?),
        None => {
            let candidates: Vec<&ProcessStatus> = status.processes().iter().collect();
            presenter.choose_process(&candidates, project.name())
        },
    }
}

/// The running process of `project` that `name` means, or the one the
/// person chooses among the running ones through `presenter` when the name
/// was left out.
///
/// # Errors
/// Returns [`CliError::NothingRunning`] when there is none to choose, or
/// another [`CliError`] when the service cannot be reached, the name matches
/// no single process, or no process was chosen.
pub fn running_named_or_chosen(
    client: &ServiceClient,
    project: &Project,
    name: Option<&ProcessRef>,
    presenter: Presenter,
) -> Result<ProcessName, CliError> {
    let status = client.for_project(project).status()?;
    if let Some(name) = name {
        return Ok(ProcessNames::listed(project, &status).resolve(name)?);
    }
    let running: Vec<&ProcessStatus> = status
        .processes()
        .iter()
        .filter(|process| {
            matches!(
                process.state(),
                ProcessState::Running | ProcessState::Paused
            )
        })
        .collect();
    if running.is_empty() {
        return Err(CliError::NothingRunning(project.name().clone()));
    }
    presenter.choose_process(&running, project.name())
}
